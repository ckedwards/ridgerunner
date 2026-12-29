//! The `waxwing` binary, driven as `ridged` and a user would drive it, against
//! a fake model provider.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use waxwing::testing::{FakeProvider, Reply};
use waxwing::wire::{
    Block, Decision, Event, HostAnswer, HostRequest, Input, Output, Review, Secret, Start, State,
    Stop,
};

const KEY: &str = "not-a-real-key-4f2a";

struct Dirs {
    _tmp: tempfile::TempDir,
    work: PathBuf,
    state: PathBuf,
    home: PathBuf,
}

fn dirs() -> Dirs {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("a.txt"), "one\ntwo\n").unwrap();
    let state = tmp.path().join("state");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    Dirs {
        work: work.canonicalize().unwrap(),
        state,
        home,
        _tmp: tmp,
    }
}

fn waxwing(d: &Dirs) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_waxwing"));
    c.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &d.home)
        .env("XDG_STATE_HOME", &d.state)
        .env("WAXWING_CONFIG", d.home.join("config.toml"))
        .kill_on_drop(true);
    c
}

struct Served {
    child: Child,
    stdin: ChildStdin,
    out: Lines<BufReader<ChildStdout>>,
}

impl Served {
    fn start(d: &Dirs) -> Served {
        let mut child = waxwing(d)
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap()).lines();
        Served { child, stdin, out }
    }

    async fn send(&mut self, input: &Input) {
        let mut line = serde_json::to_string(input).unwrap();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.unwrap();
    }

    async fn next(&mut self) -> Output {
        let line = tokio::time::timeout(Duration::from_secs(20), self.out.next_line())
            .await
            .expect("waxwing said nothing for 20 s")
            .unwrap()
            .expect("waxwing closed its output");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"))
    }

    /// Reads until `until` matches, answering the host's requests with
    /// `answer` on the way.
    async fn until(
        &mut self,
        mut answer: impl FnMut(&HostRequest) -> HostAnswer,
        until: impl Fn(&Event) -> bool,
    ) -> Vec<Output> {
        let mut seen = Vec::new();
        loop {
            let o = self.next().await;
            if let Output::Request { id, request } = &o {
                let a = answer(request);
                self.send(&Input::Answer { id: *id, answer: a }).await;
            }
            let done = matches!(&o, Output::Event { event } if until(event));
            seen.push(o);
            if done {
                return seen;
            }
        }
    }
}

fn start(d: &Dirs, fake: &FakeProvider) -> Input {
    Input::Start(Box::new(Start {
        session: "s1".into(),
        dir: d.work.clone(),
        log: None,
        key: Secret::new(KEY.into()),
        model: Some("claude-haiku-5-5".into()),
        effort: None,
        compact_at: None,
        base_url: Some(fake.url().into()),
    }))
}

fn allow(request: &HostRequest) -> HostAnswer {
    match request {
        HostRequest::Review { .. } => HostAnswer::Review {
            review: Review::Allow,
        },
        HostRequest::Run { command, .. } => HostAnswer::Ran {
            output: format!("ran {command}"),
            status: Some(0),
        },
        HostRequest::Problems { .. } => HostAnswer::Problems { text: None },
        HostRequest::Viewing => HostAnswer::Viewing { viewing: None },
    }
}

fn ask_changes(request: &HostRequest) -> HostAnswer {
    match request {
        HostRequest::Review { call } if call.changes => HostAnswer::Review {
            review: Review::Ask { prompt: None },
        },
        other => allow(other),
    }
}

fn ended(e: &Event) -> bool {
    matches!(e, Event::TurnEnded { .. })
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

#[tokio::test]
async fn serve_runs_a_turn_over_the_pipes() {
    let d = dirs();
    let fake = FakeProvider::start([
        Reply::tool(
            "t1",
            "edit",
            json!({"edits": [{"path": "a.txt", "old_string": "two", "new_string": "2"}]}),
        )
        .and_tool("t2", "shell", json!({"command": "make test"})),
        Reply::text("All done."),
    ])
    .await;
    let mut w = Served::start(&d);
    w.send(&start(&d, &fake)).await;
    let Output::Event {
        event: Event::Opened { state, model, .. },
    } = w.next().await
    else {
        panic!("not opened first")
    };
    assert_eq!(state, State::Idle);
    assert_eq!(model, "claude-haiku-5-5");

    w.send(&Input::Prompt {
        request: "r1".into(),
        text: "Fix it.".into(),
    })
    .await;
    let mut asked = Vec::new();
    let seen = w
        .until(
            |r| {
                asked.push(r.clone());
                allow(r)
            },
            ended,
        )
        .await;
    assert!(matches!(
        seen.last(),
        Some(Output::Event {
            event: Event::TurnEnded { stop: Stop::Done }
        })
    ));
    assert_eq!(read(&d.work.join("a.txt")), "one\n2\n");
    // Reviews first, both at once; then the edit, with its problems, and
    // only then the command, which waits for the edit before it.
    let kinds: Vec<&str> = asked
        .iter()
        .map(|r| match r {
            HostRequest::Review { .. } => "review",
            HostRequest::Run { .. } => "run",
            HostRequest::Problems { .. } => "problems",
            HostRequest::Viewing => "viewing",
        })
        .collect();
    assert_eq!(kinds, ["review", "review", "problems", "run"]);
    let HostRequest::Run { command, dir, call } = &asked[3] else {
        panic!()
    };
    assert_eq!((command.as_str(), call.as_str()), ("make test", "t2"));
    assert_eq!(dir, &d.work);
    let text: String = seen
        .iter()
        .filter_map(|o| match o {
            Output::Event {
                event:
                    Event::Delta {
                        delta: waxwing::wire::Delta::Text { text },
                        ..
                    },
            } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "All done.");

    // The key is in no log, and not in the process's arguments or
    // environment.
    let log = read(&d.state.join("waxwing/sessions/s1.jsonl"));
    assert!(!log.contains(KEY));
    if let Some(pid) = w.child.id() {
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let environ = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
        let has = |b: &[u8]| b.windows(KEY.len()).any(|w| w == KEY.as_bytes());
        assert!(!has(&cmdline) && !has(&environ));
    }
    drop(w.stdin);
    let status = tokio::time::timeout(Duration::from_secs(10), w.child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "waxwing leaves when its input closes");
}

#[tokio::test]
async fn a_held_approval_survives_stopping_serve() {
    let d = dirs();
    let fake = FakeProvider::start([
        Reply::tool(
            "t1",
            "edit",
            json!({"edits": [{"path": "a.txt", "old_string": "one", "new_string": "1"}]}),
        ),
        Reply::text("Edited."),
    ])
    .await;
    let mut w = Served::start(&d);
    w.send(&start(&d, &fake)).await;
    w.next().await;
    w.send(&Input::Prompt {
        request: "r1".into(),
        text: "Edit.".into(),
    })
    .await;
    let seen = w.until(ask_changes, ended).await;
    assert!(matches!(
        seen.last(),
        Some(Output::Event {
            event: Event::TurnEnded {
                stop: Stop::Waiting
            }
        })
    ));
    // Stopped hard, with the question open.
    w.child.kill().await.unwrap();
    assert_eq!(read(&d.work.join("a.txt")), "one\ntwo\n");

    let mut w = Served::start(&d);
    w.send(&start(&d, &fake)).await;
    let Output::Event {
        event: Event::Opened { state, entries, .. },
    } = w.next().await
    else {
        panic!()
    };
    assert_eq!(state, State::Waiting);
    assert!(
        entries
            .iter()
            .flat_map(|e| &e.blocks)
            .any(|b| matches!(b, Block::Approval { call, .. } if call == "t1"))
    );
    w.send(&Input::Approve {
        call: "t1".into(),
        decision: Decision::Allow,
    })
    .await;
    let seen = w.until(allow, ended).await;
    assert!(matches!(
        seen.last(),
        Some(Output::Event {
            event: Event::TurnEnded { stop: Stop::Done }
        })
    ));
    assert_eq!(read(&d.work.join("a.txt")), "1\ntwo\n");
}

#[tokio::test]
async fn a_cancel_during_a_held_approval_writes_nothing_over_the_pipes() {
    let d = dirs();
    let fake = FakeProvider::start([Reply::tool(
        "t1",
        "edit",
        json!({"edits": [{"path": "a.txt", "old_string": "one", "new_string": "1"}]}),
    )])
    .await;
    let mut w = Served::start(&d);
    w.send(&start(&d, &fake)).await;
    w.next().await;
    w.send(&Input::Prompt {
        request: "r1".into(),
        text: "Edit.".into(),
    })
    .await;
    w.until(ask_changes, ended).await;
    w.send(&Input::Cancel).await;
    let seen = w.until(allow, ended).await;
    assert!(matches!(
        seen.last(),
        Some(Output::Event {
            event: Event::TurnEnded {
                stop: Stop::Cancelled
            }
        })
    ));
    assert_eq!(read(&d.work.join("a.txt")), "one\ntwo\n");
}

#[tokio::test]
async fn a_cancelled_command_is_withdrawn() {
    let d = dirs();
    let fake =
        FakeProvider::start([Reply::tool("t1", "shell", json!({"command": "sleep 100"}))]).await;
    let mut w = Served::start(&d);
    w.send(&start(&d, &fake)).await;
    w.next().await;
    w.send(&Input::Prompt {
        request: "r1".into(),
        text: "Wait.".into(),
    })
    .await;
    // Answer the review, then hold the command.
    let run_id = loop {
        match w.next().await {
            Output::Request {
                id,
                request: HostRequest::Run { .. },
            } => break id,
            Output::Request { id, request } => {
                w.send(&Input::Answer {
                    id,
                    answer: allow(&request),
                })
                .await
            }
            _ => {}
        }
    };
    w.send(&Input::Cancel).await;
    let mut withdrawn = false;
    loop {
        match w.next().await {
            Output::Withdraw { id } => withdrawn |= id == run_id,
            Output::Event {
                event: Event::TurnEnded { stop },
            } => {
                assert_eq!(stop, Stop::Cancelled);
                break;
            }
            _ => {}
        }
    }
    assert!(withdrawn);
}

#[tokio::test]
async fn a_first_line_that_isnt_start_is_refused() {
    let d = dirs();
    let mut w = Served::start(&d);
    w.send(&Input::Cancel).await;
    let Output::Event {
        event: Event::Error { message },
    } = w.next().await
    else {
        panic!()
    };
    assert!(message.contains("start"), "{message}");
    let status = w.child.wait().await.unwrap();
    assert!(!status.success());
}

#[tokio::test]
async fn run_keeps_the_key_out_of_commands() {
    let d = dirs();
    let fake = FakeProvider::start([
        Reply::tool("t1", "shell", json!({"command": "env"})),
        Reply::text("Seen."),
    ])
    .await;
    std::fs::write(
        d.home.join("config.toml"),
        format!(
            "model = \"claude-haiku-5-5\"\nbase_url = \"{}\"\n",
            fake.url()
        ),
    )
    .unwrap();
    let out = waxwing(&d)
        .env("ANTHROPIC_API_KEY", KEY)
        .args(["run", "--json", "--session", "r1", "--dir"])
        .arg(&d.work)
        .arg("Show the environment.")
        .output()
        .await
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let events: Vec<Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let result = events
        .iter()
        .flat_map(|e| {
            e["event"]["entry"]["blocks"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .find(|b| b["type"] == "tool_result" && b["id"] == "t1")
        .expect("the command's result");
    let text = result["text"].as_str().unwrap();
    assert!(text.contains("PATH="), "it ran env: {text}");
    assert!(
        !text.contains(KEY) && !text.contains("ANTHROPIC_API_KEY"),
        "{text}"
    );
    assert_eq!(fake.requests().len(), 2);
}

#[tokio::test]
async fn run_says_plainly_when_no_key_is_set_up() {
    let d = dirs();
    let out = waxwing(&d)
        .args(["run", "--dir"])
        .arg(&d.work)
        .arg("Hello")
        .output()
        .await
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("ANTHROPIC_API_KEY isn't set"), "{err}");
    assert!(err.contains("config.toml"), "{err}");
}
