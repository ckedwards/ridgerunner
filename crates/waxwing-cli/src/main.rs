//! `waxwing`: a coding agent. The CLI, and what `ridged` drives over pipes.

mod ask;
mod local;
mod print;
mod serve;

use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use tokio::sync::mpsc::unbounded_channel;
use waxwing::wire::config::Config;
use waxwing::wire::{Decision, Effort, State, Stop};
use waxwing::{Options, Session, store};

use local::{Ask, LocalHost};

const USAGE: &str = "\
waxwing: a coding agent

Usage:
  waxwing run [options] [PROMPT]           Start a session in a worktree
  waxwing resume SESSION [options] [PROMPT]
                                           Carry a session on: a turn cut short,
                                           an approval waiting, or a new prompt
  waxwing serve                            One session over stdin and stdout, in
                                           JSON lines, as ridged runs it
  waxwing ask [options] [PROMPT]           One question, with no session and no
                                           tools: the reply's text on stdout
  waxwing ask --pipe [--limit SECS]        The same, the question as one JSON
                                           line on stdin, with its key in it

A PROMPT of - is read from stdin.

Options:
  --dir DIR             The worktree (run; the current folder by default)
  --session ID          The new session's ID (run; a new one by default)
  --model MODEL         The model's ID
  --effort LEVEL        low, medium, high, xhigh or max
  --compact-at TOKENS   The context size at which the conversation is compacted
  --ask never|changes   Whether edits and commands wait for your yes (never)
  --problems COMMAND    Run after each edit, {file} replaced by its path
  --json                Events as JSON lines, as serve writes them
  --log FILE            The session's log (by default in the state folder)
  --system TEXT         ask: the system prompt
  --limit SECS          ask: how long the question may take (60 by default)
  --pipe                ask: read the question from stdin, as ridged sends it

The key, model, effort and compaction point come from the config file
($XDG_CONFIG_HOME/waxwing/config.toml, else ~/.config/waxwing/config.toml);
the options override them. ask takes its model and effort from the options
(claude-haiku-5-5 at low effort by default), and its key and address from the
config file; --pipe takes all of them from the question.
";

#[derive(Default)]
struct Args {
    command: String,
    positional: Vec<String>,
    dir: Option<PathBuf>,
    session: Option<String>,
    model: Option<String>,
    effort: Option<Effort>,
    compact_at: Option<u64>,
    ask: Option<Ask>,
    problems: Option<String>,
    json: bool,
    log: Option<PathBuf>,
    system: Option<String>,
    limit: Option<u64>,
    pipe: bool,
}

fn args() -> Result<Args> {
    let mut a = std::env::args().skip(1);
    let mut args = Args {
        command: a.next().unwrap_or_default(),
        ..Args::default()
    };
    while let Some(k) = a.next() {
        let mut v = || a.next().ok_or_else(|| anyhow!("{k} takes a value"));
        match k.as_str() {
            "--dir" => args.dir = Some(PathBuf::from(v()?)),
            "--session" => args.session = Some(v()?),
            "--model" => args.model = Some(v()?),
            "--effort" => args.effort = Some(v()?.parse().map_err(|e: String| anyhow!(e))?),
            "--compact-at" => {
                args.compact_at = Some(v()?.parse().context("--compact-at takes a number")?)
            }
            "--ask" => {
                args.ask = Some(match v()?.as_str() {
                    "never" => Ask::Never,
                    "changes" => Ask::Changes,
                    other => bail!("--ask takes never or changes, not {other}"),
                })
            }
            "--problems" => args.problems = Some(v()?),
            "--json" => args.json = true,
            "--log" => args.log = Some(PathBuf::from(v()?)),
            "--system" => args.system = Some(v()?),
            "--limit" => {
                args.limit = Some(v()?.parse().context("--limit takes a number of seconds")?)
            }
            "--pipe" => args.pipe = true,
            "-h" | "--help" => {
                args.command = "help".into();
            }
            other if other.starts_with("--") => bail!("no option {other}"),
            other => args.positional.push(other.to_string()),
        }
    }
    Ok(args)
}

fn main() {
    let args = match args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("waxwing: {e:#}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    if args.command == "serve" {
        exit(runtime().block_on(serve::serve()));
    }
    if args.command == "ask" {
        // Its key comes from the question or the config file, as it reads
        // them itself, so it isn't prepared here.
        exit(runtime().block_on(ask::run(args)));
    }
    if !matches!(args.command.as_str(), "run" | "resume") {
        print!("{USAGE}");
        std::process::exit(if args.command == "help" { 0 } else { 2 });
    }
    // The key is read before any thread starts, and an environment variable
    // that held it is taken out of this process's environment, so no
    // command the agent runs inherits it.
    let prepared = prepare(&args);
    exit(prepared.and_then(|(config, key, hidden)| {
        runtime().block_on(interactive(args, config, key, hidden))
    }));
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the async runtime")
}

fn exit(result: Result<()>) -> ! {
    match result {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("waxwing: {e:#}");
            std::process::exit(1)
        }
    }
}

type Prepared = (Config, waxwing::wire::Secret, Vec<String>);

fn prepare(_args: &Args) -> Result<Prepared> {
    let config = Config::load().map_err(|e| anyhow!("the config file: {e}"))?;
    let source = config.key_source();
    let key = source.resolve().map_err(|e| {
        anyhow!(
            "{e}\nSay where the key comes from in {}.",
            Config::path().map_or("the config file".into(), |p| p.display().to_string())
        )
    })?;
    let hidden: Vec<String> = source.env_var().map(String::from).into_iter().collect();
    for var in &hidden {
        // SAFETY: no other thread is running yet.
        unsafe { std::env::remove_var(var) };
    }
    Ok((config, key, hidden))
}

async fn interactive(
    args: Args,
    config: Config,
    key: waxwing::wire::Secret,
    hidden: Vec<String>,
) -> Result<()> {
    let resume = args.command == "resume";
    let mut positional = args.positional.into_iter();
    let (id, dir) = if resume {
        let id = positional
            .next()
            .ok_or_else(|| anyhow!("resume takes the session's ID"))?;
        let path = match &args.log {
            Some(p) => p.clone(),
            None => store::default_path(&id)?,
        };
        let header =
            store::Store::read_header(&path).with_context(|| format!("no saved session {id}"))?;
        (id, header.dir)
    } else {
        let id = args
            .session
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string()[..12].to_string());
        let dir = match &args.dir {
            Some(d) => d.clone(),
            None => std::env::current_dir()?,
        };
        (id, dir)
    };
    let prompt = match positional.next() {
        Some(p) if p == "-" => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            Some(text)
        }
        Some(p) => Some(p),
        None => None,
    };
    if prompt.is_none() && !resume {
        bail!("run takes a prompt");
    }

    let host = Arc::new(LocalHost {
        ask: args.ask.unwrap_or(Ask::Never),
        problems: args.problems,
        hidden_env: hidden,
    });
    let mut options = Options::new(id.clone(), dir, key);
    options.log = args.log;
    options.model = args.model.or(config.model);
    options.effort = args.effort.or(config.effort);
    options.compact_at = args.compact_at.or(config.compact_at);
    options.base_url = config.base_url;
    let (events, rx) = unbounded_channel();
    let printer = print::Printer::new(args.json);
    let printing = tokio::spawn(printer.run(rx));
    let session = Session::open(options, host, events)?;

    // Ctrl+C cancels the turn, also one held at a question below; a second
    // one leaves.
    let interrupted = Arc::new(tokio::sync::Notify::new());
    {
        // Weak, so the session, and with it the events, ends when the turn does.
        let session = Arc::downgrade(&session);
        let interrupted = interrupted.clone();
        tokio::spawn(async move {
            let mut pressed = false;
            while tokio::signal::ctrl_c().await.is_ok() {
                if pressed {
                    std::process::exit(130);
                }
                pressed = true;
                if let Some(s) = session.upgrade() {
                    let _ = s.cancel();
                }
                interrupted.notify_one();
            }
        });
    }

    let request = || uuid::Uuid::new_v4().to_string();
    let mut stop = match (session.state(), prompt) {
        (State::Waiting, Some(_)) => {
            bail!("the session waits for an approval: resume it without a prompt to answer")
        }
        (State::Interrupted, None) => Some(session.resume().await?),
        (_, Some(text)) => Some(session.prompt(&request(), &text).await?),
        (State::Waiting, None) => Some(Stop::Waiting),
        (State::Idle | State::Running, None) => bail!("nothing to carry on: give a prompt"),
    };
    // An approval the turn waits on is asked here, a call at a time.
    while stop == Some(Stop::Waiting) && !args.json {
        let calls = session.waiting();
        let Some(call) = calls.first() else { break };
        let question = format!("Allow {} {}?", call.name, call.summary);
        let yes = tokio::select! {
            answer = tokio::task::spawn_blocking(move || print::ask(&question)) => answer??,
            // Cancelled, which the printer reports.
            _ = interrupted.notified() => break,
        };
        let decision = if yes {
            Decision::Allow
        } else {
            Decision::Deny { reason: None }
        };
        stop = session.approve(&call.id, &decision).await?.or(stop);
    }
    drop(session);
    let _ = printing.await;
    if !args.json {
        eprintln!("session {id}: `waxwing resume {id}` carries it on");
    }
    if std::io::stdout().is_terminal() {
        println!();
    }
    Ok(())
}
