//! Reaching `ridged` on a target: running a command there through `ssh` and
//! `docker exec` hops, putting the app's build of `ridged` there if it is
//! missing, and the link to it over the command's stdin and stdout.

use proto::{Event, Request, read_frame, write_frame};
use std::{
    io::{self, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// One step on the way to a target.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Hop {
    /// A host as `ssh` knows it, from `~/.ssh/config` or otherwise.
    Ssh(String),
    /// A running container, through `docker` or `podman`, as a user other
    /// than the image's if given: a devcontainer's `remoteUser`.
    Container {
        engine: String,
        name: String,
        user: Option<String>,
    },
}

/// Where a workspace lives: this machine, or the end of a chain of hops, such
/// as a container on an SSH host.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    pub hops: Vec<Hop>,
}

/// A place as typed: a folder here (`/srv/app`, `~/app`), `host:folder` over
/// SSH, or a full target and its folder (`ssh:box/docker:web:/workspace`).
/// The folder may start with `~`, the user's home on that host.
pub fn parse_place(text: &str) -> Result<(Target, String), String> {
    let text = text.trim();
    if text.starts_with('/') || text.starts_with('~') {
        return Ok((Target { hops: Vec::new() }, text.to_string()));
    }
    let at = [":/", ":~"]
        .iter()
        .filter_map(|sep| text.rfind(sep))
        .max()
        .ok_or_else(|| format!("{text:?} has no folder: type /path, ~/path or host:/path"))?;
    let (target, path) = (&text[..at], &text[at + 1..]);
    let target = match Target::parse(target) {
        Ok(target) => target,
        // `host:path`, as scp and rsync write it.
        Err(_) if !target.contains([':', '/']) && !target.is_empty() => Target {
            hops: vec![Hop::Ssh(target.into())],
        },
        Err(e) => return Err(e),
    };
    Ok((target, path.to_string()))
}

/// The text [`Target::parse`] reads back.
impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.hops.is_empty() {
            return f.write_str("local");
        }
        let hops: Vec<String> = self
            .hops
            .iter()
            .map(|hop| match hop {
                Hop::Ssh(host) => format!("ssh:{host}"),
                Hop::Container { engine, name, user } => match user {
                    Some(user) => format!("{engine}:{user}@{name}"),
                    None => format!("{engine}:{name}"),
                },
            })
            .collect();
        f.write_str(&hops.join("/"))
    }
}

impl Target {
    /// `local`, or hops joined by `/`: `ssh:devbox`, `docker:web`,
    /// `ssh:devbox/podman:web`.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text == "local" {
            return Ok(Self { hops: Vec::new() });
        }
        let hops = text
            .split('/')
            .map(|hop| match hop.split_once(':') {
                Some(("ssh", host)) if !host.is_empty() => Ok(Hop::Ssh(host.into())),
                Some((engine @ ("docker" | "podman"), name)) if !name.is_empty() => {
                    let (user, name) = match name.split_once('@') {
                        Some((user, name)) => (Some(user.to_string()), name),
                        None => (None, name),
                    };
                    Ok(Hop::Container {
                        engine: engine.into(),
                        name: name.into(),
                        user,
                    })
                }
                _ => Err(format!(
                    "{hop:?} isn't ssh:<host>, docker:[<user>@]<name> or podman:[<user>@]<name>"
                )),
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { hops })
    }

    /// The last hop's name, for a tab: the host, or the container.
    pub fn short(&self) -> &str {
        match self.hops.last() {
            None => "local",
            Some(Hop::Ssh(host)) => host,
            Some(Hop::Container { name, .. }) => name,
        }
    }

    /// A command that runs `argv` on the target.
    pub fn command(&self, argv: &[&str]) -> Command {
        let mut argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        for hop in self.hops.iter().rev() {
            argv = match hop {
                Hop::Container { engine, name, user } => {
                    let mut exec: Vec<String> = vec![engine.clone(), "exec".into(), "-i".into()];
                    if let Some(user) = user {
                        exec.extend(["-u".into(), user.clone()]);
                    }
                    exec.push(name.clone());
                    exec.extend(argv);
                    exec
                }
                // ssh hands the remote shell one string, so the command is
                // quoted for it. Keepalives notice a dead link in ~10 s
                // rather than at TCP's timeout.
                Hop::Ssh(host) => {
                    let mut ssh: Vec<String> = vec!["ssh".into(), "-T".into()];
                    if let Ok(config) = std::env::var("SPIKE_SSH_CONFIG") {
                        ssh.extend(["-F".into(), config]);
                    }
                    ssh.extend(
                        [
                            "-o",
                            "ServerAliveInterval=5",
                            "-o",
                            "ServerAliveCountMax=2",
                            "-o",
                            "BatchMode=yes",
                            "-o",
                            "ConnectTimeout=10",
                            host,
                            "--",
                        ]
                        .map(String::from),
                    );
                    ssh.push(argv.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
                    ssh
                }
            };
        }
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]);
        command
    }
}

/// Quotes a word for a POSIX shell.
fn quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./=:,@%+".contains(&b))
    {
        return word.into();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// A system `ridged` is built for, by the name its build has in an install
/// (`ridged-<name>`), its Rust target, and what `uname -sm` says there.
pub struct Platform {
    pub name: &'static str,
    pub target: &'static str,
    uname: &'static [&'static str],
}

/// The systems the app carries a `ridged` for. Linux's builds are static, so
/// one runs in any container image.
pub const PLATFORMS: &[Platform] = &[
    Platform {
        name: "linux-x86_64",
        target: "x86_64-unknown-linux-musl",
        uname: &["Linux x86_64"],
    },
    Platform {
        name: "linux-aarch64",
        target: "aarch64-unknown-linux-musl",
        uname: &["Linux aarch64", "Linux arm64"],
    },
    Platform {
        name: "macos-aarch64",
        target: "aarch64-apple-darwin",
        uname: &["Darwin arm64"],
    },
];

/// One build of `ridged`, for one platform, and the `waxwing` that goes
/// beside it there.
pub struct Build {
    pub platform: &'static Platform,
    pub bytes: Arc<Vec<u8>>,
    pub build: String,
    pub waxwing: Option<Carried>,
}

/// Another program put on a target beside `ridged`, named by a build of its
/// own: `waxwing`, which changes apart from `ridged`, so a copy left from
/// another build is never taken for this one.
pub struct Carried {
    pub bytes: Arc<Vec<u8>>,
    pub build: String,
}

/// The app's builds of `ridged`, one for each platform it has, to put on
/// targets. Each target's shell picks one by `uname -sm` as it connects.
pub struct Daemon {
    pub builds: Vec<Build>,
}

impl Daemon {
    /// The builds of `ridged` at the paths `path` gives for each platform,
    /// those that are there, each with the `waxwing` at the path `waxwing`
    /// gives, if it's there; an error if no `ridged` is.
    pub fn load(
        path: impl Fn(&Platform) -> std::path::PathBuf,
        waxwing: impl Fn(&Platform) -> std::path::PathBuf,
    ) -> io::Result<Self> {
        let read = |path: std::path::PathBuf| match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        };
        let mut builds = Vec::new();
        for platform in PLATFORMS {
            if let Some(bytes) = read(path(platform))? {
                let waxwing = read(waxwing(platform))?.map(|bytes| Carried {
                    build: proto::build_id(&bytes),
                    bytes: Arc::new(bytes),
                });
                builds.push(Build {
                    platform,
                    build: proto::build_id(&bytes),
                    bytes: Arc::new(bytes),
                    waxwing,
                });
            }
        }
        if builds.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "no build of ridged",
            ));
        }
        Ok(Self { builds })
    }

    pub fn build(&self, id: &str) -> Option<&Build> {
        self.builds.iter().find(|b| b.build == id)
    }

    /// The shell lines that pick the build for the target's system, as `$b`
    /// and its `waxwing`'s as `$w` (empty if it has none), and name their
    /// paths there, as `$f` and `$x`; exiting with [`UNSUPPORTED`], and
    /// `uname -sm` on stderr, for a system the app has no build for.
    fn path_script(&self) -> String {
        let cases: String = (self.builds.iter())
            .map(|b| {
                let patterns: Vec<String> =
                    b.platform.uname.iter().map(|u| format!("'{u}'")).collect();
                let waxwing = b.waxwing.as_ref().map_or("", |w| &w.build);
                format!(" {}) b={}; w={waxwing};;", patterns.join("|"), b.build)
            })
            .collect();
        format!(
            r#"case "$(uname -sm)" in{cases} *) uname -sm >&2; exit {UNSUPPORTED};; esac; {}; x="$d/waxwing-$w""#,
            file_script("ridged-$b")
        )
    }
}

/// The shell line that names the folder the app's programs go in on a
/// target, as `$d`, and the path there of the file `name`, as `$f`.
fn file_script(name: &str) -> String {
    format!(r#"d="${{XDG_CACHE_HOME:-${{HOME:-/tmp}}/.cache}}/ridgerunner"; f="$d/{name}""#)
}

/// The exit status meaning the app has no build for the target's system.
const UNSUPPORTED: i32 = 114;

/// The exit status meaning the target has no copy of this build.
const MISSING: i32 = 113;

/// How long connecting took.
#[derive(Debug, Default, Clone)]
pub struct Timings {
    /// Copying `ridged` to the target, if it wasn't there.
    pub deploy: Option<Duration>,
    /// From starting the command to `ridged`'s hello.
    pub hello: Duration,
}

/// What the link's reader reports.
pub enum Delivery {
    Event(Event),
    /// The link is gone, with what the command said on stderr.
    Closed(String),
}

/// A live connection to `ridged` on a target.
pub struct Link {
    child: Child,
    writer: mpsc::Sender<Request>,
    pub server_pid: u32,
    pub timings: Timings,
    /// The build of the `waxwing` beside the `ridged` reached, which its
    /// sessions run; none if this app carries none for its platform.
    pub waxwing: Option<String>,
}

impl Link {
    /// Connects, deploying `ridged` first if the target lacks this build.
    /// Events after the hello go to `deliver`, from a thread of the link's.
    pub fn connect(
        target: &Target,
        daemon: &Daemon,
        deliver: impl Fn(Delivery) + Send + 'static,
    ) -> io::Result<Self> {
        let mut timings = Timings::default();
        let started = Instant::now();
        match Self::start(target, daemon, started, &mut timings, deliver) {
            Err(Missing(build, deliver)) => {
                let copying = Instant::now();
                // Each that's missing: ridged first, then its waxwing.
                deploy(target, &format!("ridged-{}", build.build), &build.bytes)?;
                if let Some(waxwing) = &build.waxwing {
                    deploy(
                        target,
                        &format!("waxwing-{}", waxwing.build),
                        &waxwing.bytes,
                    )?;
                }
                timings.deploy = Some(copying.elapsed());
                let started = Instant::now();
                Self::start(target, daemon, started, &mut timings, deliver)
                    .map_err(|_| io::Error::other("ridged still missing after copying it"))?
            }
            Ok(result) => result,
        }
    }

    fn start<'d, D: Fn(Delivery) + Send + 'static>(
        target: &Target,
        daemon: &'d Daemon,
        started: Instant,
        timings: &mut Timings,
        deliver: D,
    ) -> Result<io::Result<Self>, Missing<'d, D>> {
        let script = format!(
            r#"{}; [ -x "$f" ] || {{ echo "ridged-$b missing" >&2; exit {MISSING}; }}; [ -z "$w" ] || [ -x "$x" ] || {{ echo "ridged-$b missing its waxwing-$w" >&2; exit {MISSING}; }}; exec "$f" connect"#,
            daemon.path_script()
        );
        let spawned = target
            .command(&["sh", "-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) => return Ok(Err(e)),
        };
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let stderr = std::thread::spawn(move || read_all(stderr));

        let hello =
            write_frame(&mut stdin, &Request::Hello).and_then(|_| read_frame::<Event>(&mut stdout));
        let (server_pid, waxwing) = match hello {
            Ok(Some(Event::Hello { build, server_pid })) if daemon.build(&build).is_some() => {
                let waxwing = (daemon.build(&build).and_then(|b| b.waxwing.as_ref()))
                    .map(|w| w.build.clone());
                (server_pid, waxwing)
            }
            Ok(Some(Event::Hello { build, .. })) => {
                let _ = child.kill();
                return Ok(Err(io::Error::other(format!(
                    "ridged on the target is build {build}, not one of this app's"
                ))));
            }
            other => {
                let status = child.wait().ok().and_then(|s| s.code());
                let said = stderr.join().unwrap_or_default();
                // ssh may say more on stderr: the build is the word the
                // script wrote
                let missing = (said.split_whitespace())
                    .filter_map(|word| word.strip_prefix("ridged-"))
                    .find_map(|id| daemon.build(id));
                match (status, missing) {
                    (Some(MISSING), Some(build)) => return Err(Missing(build, deliver)),
                    (Some(UNSUPPORTED), _) => {
                        let names: Vec<_> = daemon.builds.iter().map(|b| b.platform.name).collect();
                        return Ok(Err(io::Error::other(format!(
                            "this app has no ridged for {}; it has {}",
                            said.lines().last().unwrap_or("its system").trim(),
                            names.join(", ")
                        ))));
                    }
                    _ => {}
                }
                return Ok(Err(io::Error::other(format!(
                    "no hello from ridged ({}): {}",
                    match other {
                        Err(e) => e.to_string(),
                        _ => format!("exit {status:?}"),
                    },
                    said.trim()
                ))));
            }
        };
        timings.hello = started.elapsed();

        std::thread::Builder::new()
            .name("link-reader".into())
            .spawn(move || {
                let mut reader = io::BufReader::new(stdout);
                let why = loop {
                    match read_frame::<Event>(&mut reader) {
                        Ok(Some(event)) => deliver(Delivery::Event(event)),
                        Ok(None) => break String::new(),
                        Err(e) => break e.to_string(),
                    }
                };
                let said = stderr.join().unwrap_or_default();
                deliver(Delivery::Closed(
                    [why.as_str(), said.trim()]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(": "),
                ));
            })
            .unwrap();
        // Requests go out from a thread of their own, so a stalled link,
        // with the pipe to ssh full, never blocks whoever sends.
        let (writer, requests) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("link-writer".into())
            .spawn(move || write_all(stdin, requests))
            .unwrap();
        Ok(Ok(Self {
            child,
            writer,
            server_pid,
            timings: timings.clone(),
            waxwing,
        }))
    }

    /// A handle that sends requests, usable from any thread.
    pub fn sender(&self) -> Sender {
        Sender(self.writer.clone())
    }

    /// Ends the command that carries the link, as a dropped connection
    /// would; the server and its sessions go on.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The target lacks this build, which it picked for its system.
struct Missing<'d, D>(&'d Build, D);

/// Sends requests on a link; never blocks.
#[derive(Clone)]
pub struct Sender(mpsc::Sender<Request>);

impl Sender {
    pub fn send(&self, request: &Request) -> io::Result<()> {
        self.0
            .send(request.clone())
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))
    }
}

fn write_all(stdin: ChildStdin, requests: mpsc::Receiver<Request>) {
    let mut stdin = io::BufWriter::new(stdin);
    while let Ok(request) = requests.recv() {
        // Whatever else is queued goes in the same write.
        let mut batch = vec![request];
        batch.extend(requests.try_iter());
        for request in &batch {
            if write_frame(&mut stdin, request).is_err() {
                return;
            }
        }
    }
}

/// Copies a program to the target as `name`, such as `ridged-<build>`: to
/// a temporary name, then renamed, so a copy cut short is never run. One
/// there already is left: its name says its build.
pub fn deploy(target: &Target, name: &str, bytes: &Arc<Vec<u8>>) -> io::Result<()> {
    let script = format!(
        r#"set -e; {}; [ -x "$f" ] && exit 0; mkdir -p "$d"; t="$f.$$"; cat > "$t"; chmod 755 "$t"; mv "$t" "$f""#,
        file_script(name)
    );
    let mut child = target
        .command(&["sh", "-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let bytes = bytes.clone();
    // A copy there already exits before reading: a broken pipe is fine then.
    let writing = std::thread::spawn(move || match stdin.write_all(&bytes) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    });
    let stderr = read_all(child.stderr.take().unwrap());
    let status = child.wait()?;
    let written = writing.join().unwrap();
    if !status.success() {
        return Err(io::Error::other(format!(
            "copying {name} failed: {}",
            stderr.trim()
        )));
    }
    written
}

fn read_all(mut reader: impl Read) -> String {
    let mut text = String::new();
    let _ = reader.read_to_string(&mut text);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(target: &str, command: &[&str]) -> Vec<String> {
        let command = Target::parse(target).unwrap().command(command);
        std::iter::once(command.get_program())
            .chain(command.get_args())
            .map(|s| s.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn places_parse() {
        let (target, path) = parse_place("~/code/app").unwrap();
        assert!(target.hops.is_empty());
        assert_eq!(path, "~/code/app");
        let (target, path) = parse_place("devbox:/srv/api").unwrap();
        assert_eq!(target.to_string(), "ssh:devbox");
        assert_eq!(path, "/srv/api");
        let (target, path) = parse_place("ssh:box/docker:web:~/w").unwrap();
        assert_eq!(target.to_string(), "ssh:box/docker:web");
        assert_eq!(path, "~/w");
        assert!(parse_place("relative/path").is_err());
    }

    #[test]
    fn targets_read_back() {
        for text in ["local", "ssh:devbox", "ssh:box/docker:vscode@web"] {
            assert_eq!(Target::parse(text).unwrap().to_string(), text);
        }
    }

    #[test]
    fn hops_chain() {
        assert_eq!(argv("local", &["ls", "-l"]), ["ls", "-l"]);
        assert_eq!(
            argv("docker:web", &["sh", "-c", "echo hi"]),
            ["docker", "exec", "-i", "web", "sh", "-c", "echo hi"]
        );
        assert_eq!(
            argv("docker:vscode@web", &["true"]),
            ["docker", "exec", "-i", "-u", "vscode", "web", "true"]
        );
        let chained = argv("ssh:box/podman:web", &["sh", "-c", "echo 'hi'"]);
        assert_eq!(chained[0], "ssh");
        assert_eq!(
            chained.last().unwrap(),
            r#"podman exec -i web sh -c 'echo '\''hi'\'''"#
        );
    }

    /// A daemon with a made-up build for each platform.
    fn daemon() -> Daemon {
        let builds = PLATFORMS
            .iter()
            .map(|platform| {
                let bytes = Arc::new(platform.name.as_bytes().to_vec());
                let waxwing = Arc::new(format!("waxwing {}", platform.name).into_bytes());
                Build {
                    platform,
                    build: proto::build_id(&bytes),
                    bytes,
                    waxwing: Some(Carried {
                        build: proto::build_id(&waxwing),
                        bytes: waxwing,
                    }),
                }
            })
            .collect();
        Daemon { builds }
    }

    /// Runs `script` with a `uname` that answers `-sm` with `system`.
    fn with_uname(system: &str, script: &str) -> std::process::Output {
        // Tests run in parallel in one process, and two may ask for the same
        // system: each call gets a folder of its own, so one deleting its
        // folder can't take another's `uname` away.
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ridge-uname-{}-{call}-{}",
            std::process::id(),
            system.replace(' ', "-")
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let uname = dir.join("uname");
        std::fs::write(&uname, format!("#!/bin/sh\necho '{system}'\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&uname, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let output = Command::new("sh")
            .args(["-c", script])
            .env("PATH", path)
            .env("HOME", "/home/me")
            .env_remove("XDG_CACHE_HOME")
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        output
    }

    #[test]
    fn each_system_gets_its_build() {
        let daemon = daemon();
        let script = format!(r#"{}; echo "$f""#, daemon.path_script());
        for (system, platform) in [
            ("Linux x86_64", "linux-x86_64"),
            ("Linux aarch64", "linux-aarch64"),
            ("Linux arm64", "linux-aarch64"),
            ("Darwin arm64", "macos-aarch64"),
        ] {
            let build = daemon.builds.iter().find(|b| b.platform.name == platform);
            let output = with_uname(system, &script);
            assert!(output.status.success(), "{system}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).trim(),
                format!(
                    "/home/me/.cache/ridgerunner/ridged-{}",
                    build.unwrap().build
                ),
                "{system}"
            );
        }
    }

    #[test]
    fn each_system_gets_its_waxwing_beside_its_ridged() {
        let daemon = daemon();
        let script = format!(r#"{}; echo "$x""#, daemon.path_script());
        let output = with_uname("Linux aarch64", &script);
        let build = daemon
            .builds
            .iter()
            .find(|b| b.platform.name == "linux-aarch64");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            format!(
                "/home/me/.cache/ridgerunner/waxwing-{}",
                build.unwrap().waxwing.as_ref().unwrap().build
            ),
        );
    }

    #[test]
    fn a_system_without_a_build_says_which() {
        let mut daemon = daemon();
        daemon.builds.retain(|b| b.platform.name != "macos-aarch64");
        let output = with_uname(
            "Darwin arm64",
            &format!("{}; echo $b", daemon.path_script()),
        );
        assert_eq!(output.status.code(), Some(UNSUPPORTED));
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).trim(),
            "Darwin arm64"
        );
        assert!(output.stdout.is_empty());
    }
}
