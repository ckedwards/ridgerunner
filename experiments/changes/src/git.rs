//! The git side of the changes view: what `ridged` would run on the trail's
//! host. Each mode is one `git diff --name-status` against its own base,
//! with the untracked files added, as the design counts them as added.
//!
//! | Mode        | git                                   |
//! |-------------|---------------------------------------|
//! | Unstaged    | `git diff` (the index)                |
//! | Uncommitted | `git diff HEAD`                       |
//! | Branch      | `git diff <merge-base of HEAD, base>` |

use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Unstaged,
    Uncommitted,
    Branch,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Unstaged, Mode::Uncommitted, Mode::Branch];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Unstaged => "Unstaged",
            Mode::Uncommitted => "Uncommitted",
            Mode::Branch => "Branch",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    /// Renamed from the path given.
    Renamed(String),
}

impl Change {
    pub fn letter(&self) -> &'static str {
        match self {
            Change::Added => "A",
            Change::Modified => "M",
            Change::Deleted => "D",
            Change::Renamed(_) => "R",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Changed {
    pub path: String,
    pub change: Change,
}

/// What a mode compares against: nothing for Unstaged (the index), else a
/// commit.
#[derive(Clone, Debug)]
pub struct Changes {
    pub mode: Mode,
    pub base: Option<String>,
    pub files: Vec<Changed>,
    /// The untracked files among them, which the tree needs too.
    pub untracked: Vec<String>,
    /// Every tracked file, if asked for.
    pub tracked: Option<Vec<String>>,
    pub timings: Vec<(&'static str, Duration)>,
}

pub struct Repo {
    pub path: PathBuf,
}

type Result<T> = std::result::Result<T, String>;

impl Repo {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        // Absolute, as git runs with `-C` and untracked files are named by
        // their path for `git diff --no-index`.
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        Self { path }
    }

    fn git(&self) -> Command {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&self.path)
            .args(["-c", "core.quotePath=false"])
            .stdin(Stdio::null());
        command
    }

    /// Runs git, returning stdout; `ok` lists the exit codes that aren't
    /// failures (`git diff --no-index` exits 1 when files differ).
    fn run(&self, args: &[&str], ok: &[i32]) -> Result<Vec<u8>> {
        let output = self
            .git()
            .args(args)
            .output()
            .map_err(|e| format!("git: {e}"))?;
        match output.status.code() {
            Some(code) if code == 0 || ok.contains(&code) => Ok(output.stdout),
            _ => Err(format!(
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            )),
        }
    }

    /// The branch a trail is compared with: the remote's default branch, as
    /// `origin/HEAD` names it, else a local `main` or `master`.
    pub fn base_branch(&self) -> Option<String> {
        if let Ok(out) = self.run(
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
            &[],
        ) {
            let name = String::from_utf8_lossy(&out).trim().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
        ["main", "master"]
            .into_iter()
            .find(|b| {
                self.run(
                    &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")],
                    &[],
                )
                .is_ok()
            })
            .map(String::from)
    }

    /// Every file git tracks, for the whole tree.
    pub fn tracked(&self) -> Result<Vec<String>> {
        Ok(split_z(&self.run(&["ls-files", "-z"], &[])?))
    }

    pub fn untracked(&self) -> Result<Vec<String>> {
        Ok(split_z(&self.run(
            &["ls-files", "-z", "--others", "--exclude-standard"],
            &[],
        )?))
    }

    pub fn merge_base(&self, base_branch: &str) -> Result<String> {
        let out = self.run(&["merge-base", "HEAD", base_branch], &[])?;
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }

    /// A mode's changes. The diff, after the merge-base in Branch mode, runs
    /// alongside the listing of untracked files, and with `tracked`, of every
    /// tracked file, for the tree.
    pub fn changes(&self, mode: Mode, base_branch: &str, tracked: bool) -> Result<Changes> {
        fn timed<T>(
            name: &'static str,
            f: impl FnOnce() -> Result<T>,
        ) -> (Result<T>, (&'static str, Duration)) {
            let started = Instant::now();
            let out = f();
            (out, (name, started.elapsed()))
        }
        let (diffed, untracked, listed) = std::thread::scope(|scope| {
            let untracked = scope.spawn(|| {
                timed("untracked", || {
                    self.run(&["ls-files", "-z", "--others", "--exclude-standard"], &[])
                })
            });
            let listed = tracked.then(|| scope.spawn(|| timed("ls-files", || self.tracked())));
            let diffed = (|| {
                let mut timings = Vec::new();
                let base = match mode {
                    Mode::Unstaged => None,
                    Mode::Uncommitted => Some("HEAD".to_string()),
                    Mode::Branch => {
                        let (out, t) = timed("merge-base", || {
                            self.run(&["merge-base", "HEAD", base_branch], &[])
                        });
                        timings.push(t);
                        Some(String::from_utf8_lossy(&out?).trim().to_string())
                    }
                };
                let mut args = vec!["diff", "--name-status", "-z", "-M", "--no-ext-diff"];
                if let Some(base) = &base {
                    args.push(base);
                }
                let (out, t) = timed("diff", || self.run(&args, &[]));
                timings.push(t);
                Ok::<_, String>((base, parse_name_status(&out?), timings))
            })();
            (
                diffed,
                untracked.join().unwrap(),
                listed.map(|l| l.join().unwrap()),
            )
        });
        let (base, mut files, mut timings) = diffed?;
        let (untracked, t) = untracked;
        timings.push(t);
        let untracked = split_z(&untracked?);
        let tracked = match listed {
            Some((list, t)) => {
                timings.push(t);
                Some(list?)
            }
            None => None,
        };
        files.extend(untracked.iter().map(|path| Changed {
            path: path.clone(),
            change: Change::Added,
        }));
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Changes {
            mode,
            base,
            files,
            untracked,
            tracked,
            timings,
        })
    }

    /// One file's diff in a mode, as unified diff lines.
    pub fn file_diff(
        &self,
        changes: &Changes,
        file: &Changed,
        untracked: bool,
    ) -> Result<Vec<Line>> {
        let out = if untracked {
            let path = self.path.join(&file.path);
            self.run(
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-color",
                    "--no-index",
                    "--",
                    "/dev/null",
                    &path.to_string_lossy(),
                ],
                &[1],
            )?
        } else {
            let mut args = vec!["diff", "--no-ext-diff", "--no-color", "-M"];
            if let Some(base) = &changes.base {
                args.push(base);
            }
            args.push("--");
            if let Change::Renamed(from) = &file.change {
                args.push(from);
            }
            args.push(&file.path);
            self.run(&args, &[])?
        };
        Ok(parse_unified(&out))
    }
}

fn split_z(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// `git diff --name-status -z`: a status, then one path, or two for a
/// rename or copy.
fn parse_name_status(bytes: &[u8]) -> Vec<Changed> {
    let mut fields = split_z(bytes).into_iter();
    let mut files = Vec::new();
    while let Some(status) = fields.next() {
        let change = match status.as_bytes().first() {
            Some(b'A') => Change::Added,
            Some(b'D') => Change::Deleted,
            Some(b'R') => {
                let from = fields.next().unwrap_or_default();
                Change::Renamed(from)
            }
            // A copy: the new path is what's added.
            Some(b'C') => {
                fields.next();
                Change::Added
            }
            _ => Change::Modified,
        };
        if let Some(path) = fields.next() {
            files.push(Changed { path, change });
        }
    }
    files
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Header,
    Hunk,
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

fn parse_unified(bytes: &[u8]) -> Vec<Line> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = Vec::new();
    let (mut old, mut new) = (0u32, 0u32);
    let mut in_hunk = false;
    for raw in text.lines() {
        if raw.starts_with("@@") {
            in_hunk = true;
            // @@ -a,b +c,d @@
            let mut parts = raw.split_whitespace().skip(1);
            let start = |s: Option<&str>| {
                s.and_then(|s| s[1..].split(',').next()?.parse::<u32>().ok())
                    .unwrap_or(0)
            };
            old = start(parts.next());
            new = start(parts.next());
            lines.push(Line {
                kind: LineKind::Hunk,
                old: None,
                new: None,
                text: raw.to_string(),
            });
            continue;
        }
        if !in_hunk || raw.starts_with("diff --git") {
            in_hunk = false;
            lines.push(Line {
                kind: LineKind::Header,
                old: None,
                new: None,
                text: raw.to_string(),
            });
            continue;
        }
        let (kind, o, n) = match raw.as_bytes().first() {
            Some(b'+') => (LineKind::Added, None, Some(new)),
            Some(b'-') => (LineKind::Removed, Some(old), None),
            Some(b'\\') => (LineKind::Header, None, None),
            _ => (LineKind::Context, Some(old), Some(new)),
        };
        if o.is_some() {
            old += 1;
        }
        if n.is_some() {
            new += 1;
        }
        lines.push(Line {
            kind,
            old: o,
            new: n,
            text: raw.get(1..).unwrap_or("").to_string(),
        });
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_status() {
        let files = parse_name_status(b"M\0a.rs\0R087\0old.rs\0new.rs\0D\0gone\0A\0added\0");
        assert_eq!(files.len(), 4);
        assert_eq!(files[1].path, "new.rs");
        assert_eq!(files[1].change, Change::Renamed("old.rs".into()));
        assert_eq!(files[2].change, Change::Deleted);
    }

    #[test]
    fn unified() {
        let lines = parse_unified(
            b"diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3,2 +3,3 @@ fn\n a\n-b\n+c\n+d\n",
        );
        let body: Vec<_> = lines
            .iter()
            .filter(|l| l.kind != LineKind::Header)
            .collect();
        assert_eq!(body[0].kind, LineKind::Hunk);
        assert_eq!((body[1].old, body[1].new), (Some(3), Some(3)));
        assert_eq!((body[2].kind, body[2].old), (LineKind::Removed, Some(4)));
        assert_eq!((body[4].kind, body[4].new), (LineKind::Added, Some(5)));
    }
}
