//! The native-agent spike: an ACP client that starts a coding agent, sends it
//! a prompt, streams the reply and its tool calls, approves them, and loads
//! the session again in a new process, as the app would after a restart.
//!
//! The agent's stdio goes through a tee that timestamps and logs each raw
//! frame, as `ridged` would relay it, before the `agent-client-protocol`
//! crate parses it.
//!
//! ```text
//! native-agent probe  [opts] -- <agent command…>
//! native-agent run    [opts] --prompt <text> -- <agent command…>
//! native-agent resume [opts] --session <id> --prompt <text> -- <agent command…>
//! native-agent cancel [opts] --prompt <text> --after <ms> -- <agent command…>
//! native-agent tools  --root <dir> [--review approve|reject] [--diagnostics <cmd>] [--log <file>]
//! ```
//!
//! Options: `--cwd <dir>` (default: the current folder), `--approve
//! once|always|reject` (default once), `--log <file>` for the raw frames,
//! `--mcp <name>=<command>` to hand the agent an MCP server over stdio,
//! `--resume-with load|resume` (default: load when the agent has it), `--mode
//! <id>` to set the session's mode, such as one that asks before edits,
//! `--app-tools <command>` to make the app's tool server goose's only tools.

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, ClientCapabilities, ContentBlock, FileSystemCapabilities, Implementation,
    InitializeRequest, LoadSessionRequest, McpServer, McpServerStdio, NewSessionRequest,
    PermissionOptionKind, PromptRequest, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, ResumeSessionRequest, SelectedPermissionOutcome, SessionId,
    SessionNotification, SessionUpdate, SetSessionModeRequest, TextContent, ToolCallContent,
};
use agent_client_protocol::{Agent, ByteStreams, schema::ProtocolVersion};
use std::collections::VecDeque;
use std::io::Write as _;

mod tools;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Probe,
    Run,
    Resume,
    Cancel,
}

struct Opts {
    mode: Mode,
    cwd: PathBuf,
    prompt: Option<String>,
    session: Option<String>,
    approve: PermissionOptionKind,
    log: Option<PathBuf>,
    mcp: Vec<(String, String)>,
    resume_with: Option<String>,
    set_mode: Option<String>,
    /// The app's tool server, as goose's whole tool set for the session.
    app_tools: Option<String>,
    after_ms: u64,
    command: Vec<String>,
}

fn parse() -> Opts {
    let mut args = std::env::args().skip(1);
    let mode = match args.next().as_deref() {
        Some("probe") => Mode::Probe,
        Some("run") => Mode::Run,
        Some("resume") => Mode::Resume,
        Some("cancel") => Mode::Cancel,
        _ => usage(),
    };
    let mut o = Opts {
        mode,
        cwd: std::env::current_dir().unwrap(),
        prompt: None,
        session: None,
        approve: PermissionOptionKind::AllowOnce,
        log: None,
        mcp: Vec::new(),
        resume_with: None,
        set_mode: None,
        app_tools: None,
        after_ms: 3000,
        command: Vec::new(),
    };
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--cwd" => o.cwd = PathBuf::from(val()),
            "--prompt" => o.prompt = Some(val()),
            "--session" => o.session = Some(val()),
            "--log" => o.log = Some(PathBuf::from(val())),
            "--after" => o.after_ms = val().parse().unwrap_or_else(|_| usage()),
            "--resume-with" => o.resume_with = Some(val()),
            "--mode" => o.set_mode = Some(val()),
            "--app-tools" => o.app_tools = Some(val()),
            "--mcp" => {
                let v = val();
                let (n, c) = v.split_once('=').unwrap_or_else(|| usage());
                o.mcp.push((n.into(), c.into()));
            }
            "--approve" => {
                o.approve = match val().as_str() {
                    "once" => PermissionOptionKind::AllowOnce,
                    "always" => PermissionOptionKind::AllowAlways,
                    "reject" => PermissionOptionKind::RejectOnce,
                    _ => usage(),
                }
            }
            "--" => {
                o.command = args.collect();
                break;
            }
            _ => usage(),
        }
    }
    let needs_prompt = mode != Mode::Probe;
    if o.command.is_empty()
        || (needs_prompt && o.prompt.is_none())
        || (mode == Mode::Resume && o.session.is_none())
    {
        usage();
    }
    o
}

fn usage() -> ! {
    eprintln!(
        "usage: native-agent probe|run|resume|cancel [--cwd DIR] [--prompt TEXT] [--session ID] \
         [--approve once|always|reject] [--mode ID] [--after MS] [--resume-with load|resume] \
         [--mcp NAME=CMD] [--log FILE] -- AGENT COMMAND…"
    );
    std::process::exit(2)
}

/// What the run measured, printed at the end.
#[derive(Default)]
struct Metrics {
    spawn_to_init: Option<Duration>,
    init_to_session: Option<Duration>,
    load_replayed: usize,
    prompt_sent: Option<Instant>,
    first_update: Option<Duration>,
    first_text: Option<Duration>,
    chunk_times: Vec<Instant>,
    prompt_done: Option<Duration>,
    cancel_sent: Option<Instant>,
    cancel_to_stop: Option<Duration>,
    permission_at: Option<Instant>,
    approved_tool: Option<String>,
    approve_to_update: Option<Duration>,
    /// Raw frame read by the tee to the crate's handler running: the
    /// client's own share of the event latency.
    dispatch: Vec<Duration>,
    updates: usize,
    idle_rss_kib: u64,
    peak_rss_kib: u64,
}

struct Shared {
    start: Instant,
    metrics: Mutex<Metrics>,
    /// When each `session/update` frame came off the wire, popped in order
    /// by the handler, which the crate calls in the same order.
    arrivals: Mutex<VecDeque<Instant>>,
    log: Mutex<Option<std::fs::File>>,
}

impl Shared {
    fn at(&self) -> String {
        format!("{:>8.1}ms", self.start.elapsed().as_secs_f64() * 1000.0)
    }
    fn log(&self, dir: &str, line: &str) {
        if let Some(f) = self.log.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{} {dir} {line}", self.at());
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() == Some("tools") {
        tools::main(std::env::args().skip(2).collect());
        return Ok(());
    }
    let o = parse();
    let log = o.log.as_ref().map(|p| std::fs::File::create(p).unwrap());
    let shared = Arc::new(Shared {
        start: Instant::now(),
        metrics: Mutex::new(Metrics::default()),
        arrivals: Mutex::new(VecDeque::new()),
        log: Mutex::new(log),
    });

    eprintln!("{} spawn {:?}", shared.at(), o.command);
    let mut child = Command::new(&o.command[0])
        .args(&o.command[1..])
        .current_dir(&o.cwd)
        // Not this run's identity: Copilot's hooks live in a global file and
        // report to `ridged` whenever these are set, as the parent run's agent.
        .env_remove("RIDGE_SESSION")
        .env_remove("RIDGED")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let pid = child.id().unwrap();
    let mut child_in = child.stdin.take().unwrap();
    let child_out = child.stdout.take().unwrap();
    let child_err = child.stderr.take().unwrap();

    // The agent's stderr is for its logs: kept with the frames.
    let s = shared.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(child_err).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            s.log("!", &l);
        }
    });

    // The tee, in both directions: agent → crate, crate → agent.
    let (crate_in, mut tee_out) = tokio::io::duplex(1 << 20);
    let (mut tee_in, crate_out) = tokio::io::duplex(1 << 20);
    let s = shared.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(child_out).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            if l.contains(r#""method":"session/update""#) {
                s.arrivals.lock().unwrap().push_back(Instant::now());
            }
            s.log("<", &l);
            if tee_out.write_all(l.as_bytes()).await.is_err()
                || tee_out.write_all(b"\n").await.is_err()
            {
                break;
            }
        }
    });
    let s = shared.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(&mut tee_in).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            s.log(">", &l);
            if child_in.write_all(l.as_bytes()).await.is_err()
                || child_in.write_all(b"\n").await.is_err()
            {
                break;
            }
        }
    });

    // Memory: the agent's whole process tree, sampled every 100 ms.
    let s = shared.clone();
    tokio::spawn(async move {
        loop {
            let rss = tree_rss_kib(pid);
            {
                let mut m = s.metrics.lock().unwrap();
                m.peak_rss_kib = m.peak_rss_kib.max(rss);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });

    let transport = ByteStreams::new(crate_out.compat_write(), crate_in.compat());
    let s_note = shared.clone();
    let s_perm = shared.clone();
    let approve = o.approve;
    let o = Arc::new(o);
    let oc = o.clone();
    let s = shared.clone();

    let result = agent_client_protocol::Client
        .v1()
        .on_receive_notification(
            async move |n: SessionNotification, _cx| {
                on_update(&s_note, &n.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |req: RequestPermissionRequest, responder, _cx| {
                let s = &s_perm;
                let tool = req.tool_call.fields.title.clone().unwrap_or_default();
                let choices: Vec<String> = req
                    .options
                    .iter()
                    .map(|o| format!("{} ({:?})", o.name, o.kind))
                    .collect();
                println!("{} PERMISSION {tool:?}: {}", s.at(), choices.join(" | "));
                if let Some(content) = &req.tool_call.fields.content {
                    print_content(s, content);
                }
                let pick = req
                    .options
                    .iter()
                    .find(|o| o.kind == approve)
                    .map(|o| o.option_id.clone());
                {
                    let mut m = s.metrics.lock().unwrap();
                    m.permission_at = Some(Instant::now());
                    m.approved_tool = Some(req.tool_call.tool_call_id.0.to_string());
                }
                let outcome = match pick {
                    Some(id) => {
                        println!("{} answer: {id}", s.at());
                        RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id))
                    }
                    None => RequestPermissionOutcome::Cancelled,
                };
                responder.respond(RequestPermissionResponse::new(outcome))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, async move |cx: ConnectionTo<Agent>| {
            let o = oc;
            let caps = ClientCapabilities::new()
                .fs(FileSystemCapabilities::new())
                .terminal(false);
            let init = cx
                .send_request(
                    InitializeRequest::new(ProtocolVersion::V1)
                        .client_capabilities(caps)
                        .client_info(Implementation::new("ridgerunner-spike", "0.0.0")),
                )
                .block_task()
                .await?;
            s.metrics.lock().unwrap().spawn_to_init = Some(s.start.elapsed());
            println!(
                "{} initialize: {:?} protocol {:?}",
                s.at(),
                init.agent_info
                    .as_ref()
                    .map(|i| format!("{} {}", i.name, i.version)),
                init.protocol_version
            );
            println!(
                "{} agent capabilities: {}",
                s.at(),
                serde_json::to_string(&init.agent_capabilities).unwrap_or_default()
            );
            println!(
                "{} auth methods: {}",
                s.at(),
                serde_json::to_string(&init.auth_methods).unwrap_or_default()
            );

            let mcp: Vec<McpServer> = o
                .mcp
                .iter()
                .map(|(n, c)| {
                    let mut parts = c.split_whitespace().map(String::from);
                    let cmd = parts.next().unwrap();
                    McpServer::Stdio(McpServerStdio::new(n.clone(), cmd).args(parts.collect()))
                })
                .collect();

            let t1 = Instant::now();
            let session_id: SessionId = match o.mode {
                Mode::Resume => {
                    let id = SessionId::new(o.session.clone().unwrap());
                    let can_load = init.agent_capabilities.load_session;
                    let how = o
                        .resume_with
                        .clone()
                        .unwrap_or_else(|| if can_load { "load" } else { "resume" }.into());
                    if how == "load" {
                        cx.send_request(
                            LoadSessionRequest::new(id.clone(), o.cwd.clone())
                                .mcp_servers(mcp)
                                .meta(app_tools_meta(&o)),
                        )
                        .block_task()
                        .await?;
                    } else {
                        cx.send_request(
                            ResumeSessionRequest::new(id.clone(), o.cwd.clone()).mcp_servers(mcp),
                        )
                        .block_task()
                        .await?;
                    }
                    let mut m = s.metrics.lock().unwrap();
                    m.load_replayed = m.updates;
                    println!(
                        "{} session/{how}: {} updates replayed",
                        s.at(),
                        m.load_replayed
                    );
                    id
                }
                _ => {
                    let r = cx
                        .send_request(
                            NewSessionRequest::new(o.cwd.clone())
                                .mcp_servers(mcp)
                                .meta(app_tools_meta(&o)),
                        )
                        .block_task()
                        .await?;
                    println!("{} session/new: {}", s.at(), r.session_id.0);
                    // Model and thought level are config options in the
                    // stable schema; `session/set_model` is gone.
                    if let Some(opts) = &r.config_options {
                        let v = serde_json::to_value(opts).unwrap_or_default();
                        for o in v.as_array().into_iter().flatten() {
                            println!(
                                "{} config option {} ({}): current {}",
                                s.at(),
                                o["id"].as_str().unwrap_or("?"),
                                o["category"].as_str().unwrap_or("-"),
                                o["currentValue"]
                            );
                        }
                    }
                    if let Some(modes) = &r.modes {
                        println!(
                            "{} modes: current {}, available {:?}",
                            s.at(),
                            modes.current_mode_id.0,
                            modes
                                .available_modes
                                .iter()
                                .map(|m| m.id.0.to_string())
                                .collect::<Vec<_>>()
                        );
                    }
                    r.session_id
                }
            };
            s.metrics.lock().unwrap().init_to_session = Some(t1.elapsed());
            if let Some(mode) = &o.set_mode {
                cx.send_request(SetSessionModeRequest::new(session_id.clone(), mode.clone()))
                    .block_task()
                    .await?;
                println!("{} session/set_mode: {mode}", s.at());
            }

            // Idle memory, once the session has settled.
            tokio::time::sleep(Duration::from_millis(1500)).await;
            s.metrics.lock().unwrap().idle_rss_kib = tree_rss_kib(pid);

            if o.mode == Mode::Probe {
                return Ok(session_id);
            }

            let prompt = PromptRequest::new(
                session_id.clone(),
                vec![ContentBlock::Text(TextContent::new(
                    o.prompt.clone().unwrap(),
                ))],
            );
            s.metrics.lock().unwrap().prompt_sent = Some(Instant::now());
            println!("{} prompt sent", s.at());
            let pending = cx.send_request(prompt).block_task();
            let stop = if o.mode == Mode::Cancel {
                let cx2 = cx.clone();
                let sid = session_id.clone();
                let s2 = s.clone();
                let after = o.after_ms;
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(after)).await;
                    s2.metrics.lock().unwrap().cancel_sent = Some(Instant::now());
                    println!("{} session/cancel", s2.at());
                    let _ = cx2.send_notification(CancelNotification::new(sid));
                });
                let r = pending.await?;
                let mut m = s.metrics.lock().unwrap();
                m.cancel_to_stop = m.cancel_sent.map(|t| t.elapsed());
                r
            } else {
                pending.await?
            };
            {
                let mut m = s.metrics.lock().unwrap();
                m.prompt_done = m.prompt_sent.map(|t| t.elapsed());
            }
            println!("\n{} stop reason: {:?}", s.at(), stop.stop_reason);
            Ok(session_id)
        })
        .await;

    let session = match result {
        Ok(id) => id.0.to_string(),
        Err(e) => {
            println!("error: {e:?}");
            String::from("?")
        }
    };
    report(&shared, &session, o.mode);
    let _ = child.start_kill();
    Ok(())
}

/// goose's `_meta.enabledExtensions`: the session's whole tool set, here only
/// the app's tool server, so goose's own file and shell tools are off.
fn app_tools_meta(o: &Opts) -> Option<serde_json::Map<String, serde_json::Value>> {
    let cmd = o.app_tools.as_ref()?;
    let mut parts = cmd.split_whitespace();
    let command = parts.next()?;
    let args: Vec<&str> = parts.collect();
    let v = serde_json::json!({"enabledExtensions": [{
        "type": "mcp",
        "server": {"name": "ridgerunner", "command": command, "args": args, "env": []}
    }]});
    v.as_object().cloned()
}

fn on_update(s: &Shared, u: &SessionUpdate) {
    let now = Instant::now();
    let arrived = s.arrivals.lock().unwrap().pop_front();
    let mut m = s.metrics.lock().unwrap();
    m.updates += 1;
    if let Some(a) = arrived {
        m.dispatch.push(now.duration_since(a));
    }
    let since_prompt = m.prompt_sent.map(|t| now.duration_since(t));
    if since_prompt.is_some() && m.first_update.is_none() {
        m.first_update = since_prompt;
    }
    // Replayed history from session/load comes before the prompt: shown
    // briefly.
    let replay = m.prompt_sent.is_none();
    match u {
        SessionUpdate::AgentMessageChunk(c) => {
            if since_prompt.is_some() && m.first_text.is_none() {
                m.first_text = since_prompt;
            }
            if !replay {
                m.chunk_times.push(now);
            }
            drop(m);
            if let ContentBlock::Text(t) = &c.content {
                if replay {
                    println!("{} [replay] agent: {}", s.at(), one_line(&t.text));
                } else {
                    print!("{}", t.text);
                    let _ = std::io::stdout().flush();
                }
            }
        }
        SessionUpdate::UserMessageChunk(c) => {
            drop(m);
            if let ContentBlock::Text(t) = &c.content {
                println!("{} [replay] user: {}", s.at(), one_line(&t.text));
            }
        }
        SessionUpdate::AgentThoughtChunk(_) => {}
        SessionUpdate::ToolCall(t) => {
            drop(m);
            println!(
                "\n{} TOOL {} {:?} {:?} [{:?}] at {:?}",
                s.at(),
                t.tool_call_id.0,
                t.kind,
                t.title,
                t.status,
                t.locations
                    .iter()
                    .map(|l| format!("{}:{}", l.path.display(), l.line.unwrap_or(0)))
                    .collect::<Vec<_>>()
            );
            print_content(s, &t.content);
        }
        SessionUpdate::ToolCallUpdate(t) => {
            if m.approved_tool.as_deref() == Some(&*t.tool_call_id.0)
                && m.approve_to_update.is_none()
            {
                m.approve_to_update = m.permission_at.map(|p| now.duration_since(p));
            }
            drop(m);
            println!(
                "\n{} TOOL {} update: status {:?} title {:?}",
                s.at(),
                t.tool_call_id.0,
                t.fields.status,
                t.fields.title
            );
            if let Some(c) = &t.fields.content {
                print_content(s, c);
            }
        }
        SessionUpdate::Plan(p) => {
            drop(m);
            println!("\n{} PLAN {} entries", s.at(), p.entries.len());
            for e in &p.entries {
                println!("    [{:?}] {}", e.status, e.content);
            }
        }
        other => {
            drop(m);
            let v = serde_json::to_value(other).unwrap_or_default();
            let kind = v["sessionUpdate"].as_str().unwrap_or("?").to_string();
            println!("{} update: {kind}", s.at());
        }
    }
}

fn print_content(s: &Shared, content: &[ToolCallContent]) {
    for c in content {
        match c {
            ToolCallContent::Diff(d) => println!(
                "{}     diff {}: {} → {} lines",
                s.at(),
                d.path.display(),
                d.old_text.as_deref().map_or(0, |t| t.lines().count()),
                d.new_text.lines().count()
            ),
            ToolCallContent::Terminal(t) => println!("{}     terminal {}", s.at(), t.terminal_id.0),
            ToolCallContent::Content(c) => {
                if let ContentBlock::Text(t) = &c.content {
                    println!("{}     content: {}", s.at(), one_line(&t.text));
                }
            }
            _ => println!("{}     other content", s.at()),
        }
    }
}

fn one_line(t: &str) -> String {
    let t = t.replace('\n', " ⏎ ");
    if t.chars().count() > 120 {
        format!("{}…", t.chars().take(120).collect::<String>())
    } else {
        t
    }
}

/// Resident memory of `pid` and every process under it, in KiB.
fn tree_rss_kib(pid: u32) -> u64 {
    let mut parents: Vec<(u32, u32)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let Ok(p) = e.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if let Ok(stat) = std::fs::read_to_string(format!("/proc/{p}/stat")) {
                // The field after the command's closing parenthesis.
                if let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) {
                    let ppid = rest.split_whitespace().nth(1).and_then(|x| x.parse().ok());
                    if let Some(pp) = ppid {
                        parents.push((p, pp));
                    }
                }
            }
        }
    }
    let mut tree = vec![pid];
    let mut i = 0;
    while i < tree.len() {
        let cur = tree[i];
        tree.extend(parents.iter().filter(|(_, pp)| *pp == cur).map(|(p, _)| *p));
        i += 1;
    }
    tree.iter()
        .filter_map(|p| std::fs::read_to_string(format!("/proc/{p}/status")).ok())
        .filter_map(|st| {
            st.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .sum()
}

fn ms(d: Option<Duration>) -> String {
    d.map_or("-".into(), |d| {
        format!("{:.0} ms", d.as_secs_f64() * 1000.0)
    })
}

fn report(s: &Shared, session: &str, mode: Mode) {
    let m = s.metrics.lock().unwrap();
    let mut gaps: Vec<f64> = m
        .chunk_times
        .windows(2)
        .map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0)
        .collect();
    gaps.sort_by(f64::total_cmp);
    let mut disp: Vec<f64> = m.dispatch.iter().map(|d| d.as_secs_f64() * 1e6).collect();
    disp.sort_by(f64::total_cmp);
    let pct = |v: &[f64], p: f64| -> String {
        if v.is_empty() {
            "-".into()
        } else {
            format!("{:.1}", v[((v.len() - 1) as f64 * p) as usize])
        }
    };
    println!("\n== metrics ==");
    println!("session id:             {session}");
    println!("spawn → initialize:     {}", ms(m.spawn_to_init));
    let label = if mode == Mode::Resume {
        "session/load|resume"
    } else {
        "session/new"
    };
    println!("{label:<23} {}", ms(m.init_to_session));
    if mode == Mode::Resume {
        println!("updates replayed:       {}", m.load_replayed);
    }
    println!("idle RSS (tree):        {} MiB", m.idle_rss_kib / 1024);
    println!("peak RSS (tree):        {} MiB", m.peak_rss_kib / 1024);
    if mode != Mode::Probe {
        println!("prompt → first update:  {}", ms(m.first_update));
        println!("prompt → first text:    {}", ms(m.first_text));
        println!("prompt → stop:          {}", ms(m.prompt_done));
        println!(
            "text chunks:            {} (gap median {} ms, p90 {} ms)",
            m.chunk_times.len(),
            pct(&gaps, 0.5),
            pct(&gaps, 0.9)
        );
        println!("approve → tool update:  {}", ms(m.approve_to_update));
        if mode == Mode::Cancel {
            println!("cancel → stop:          {}", ms(m.cancel_to_stop));
        }
    }
    println!(
        "updates: {}, wire → handler: median {} µs, p99 {} µs",
        m.updates,
        pct(&disp, 0.5),
        pct(&disp, 0.99)
    );
}
