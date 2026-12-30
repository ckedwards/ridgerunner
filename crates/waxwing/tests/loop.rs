//! The loop against a fake model provider, with no key: every test throws the
//! machine away after each step and builds a fresh one from the saved
//! session, which shows each step's progress was saved.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use waxwing::host::{Call, Command, Host, Ran, Review};
use waxwing::testing::{FakeProvider, Reply};
use waxwing::wire::{Block, Decision, Event, Secret, State, Stop};
use waxwing::{Options, Session};

#[derive(Default)]
struct TestHost {
    ask_changes: bool,
    deny: Option<&'static str>,
    hang: bool,
    runs: Mutex<Vec<String>>,
    started: tokio::sync::Notify,
}

#[async_trait]
impl Host for TestHost {
    async fn review(&self, call: &Call) -> Review {
        if self.deny == Some(call.name.as_str()) {
            Review::Deny {
                reason: "not that one".into(),
            }
        } else if self.ask_changes && call.changes {
            Review::Ask { prompt: None }
        } else {
            Review::Allow
        }
    }

    async fn run(&self, command: Command) -> Result<Ran, String> {
        self.runs.lock().unwrap().push(command.command.clone());
        if self.hang {
            self.started.notify_one();
            std::future::pending::<()>().await;
        }
        let out = tokio::process::Command::new("sh")
            .arg("-c")
            .arg(&command.command)
            .current_dir(&command.dir)
            .output()
            .await
            .map_err(|e| e.to_string())?;
        let mut output = String::from_utf8_lossy(&out.stdout).to_string();
        output.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok(Ran {
            output,
            status: out.status.code(),
        })
    }
}

struct Setup {
    _dir: tempfile::TempDir,
    work: std::path::PathBuf,
    log: std::path::PathBuf,
    fake: FakeProvider,
}

async fn setup(replies: Vec<Reply>) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("a.txt"), "one\ntwo\n").unwrap();
    let log = dir.path().join("state/s1.jsonl");
    Setup {
        fake: FakeProvider::start(replies).await,
        _dir: dir,
        work,
        log,
    }
}

fn open(
    s: &Setup,
    host: Arc<TestHost>,
    tweak: impl FnOnce(&mut Options),
) -> (Arc<Session>, UnboundedReceiver<Event>) {
    let (tx, rx) = unbounded_channel();
    let mut options = Options::new("s1", &s.work, Secret::new("not-a-real-key".into()));
    options.log = Some(s.log.clone());
    options.base_url = Some(s.fake.url().to_string());
    options.rebuild_each_step = true;
    tweak(&mut options);
    (Session::open(options, host, tx).unwrap(), rx)
}

fn drain(rx: &mut UnboundedReceiver<Event>) -> Vec<Event> {
    let mut out = Vec::new();
    while let Ok(e) = rx.try_recv() {
        out.push(e);
    }
    out
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

fn results(events: &[Event]) -> Vec<(String, bool, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Entry { entry } => Some(entry),
            _ => None,
        })
        .flat_map(|e| &e.blocks)
        .filter_map(|b| match b {
            Block::ToolResult { id, error, text } => Some((id.clone(), *error, text.clone())),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_turn_reads_edits_and_runs_in_order() {
    let s = setup(vec![
        Reply::new().and_thinking("Look first.").and_tool(
            "t1",
            "read",
            json!({"paths": ["a.txt"]}),
        ),
        // The model writes the command first and the edit second; the edit
        // still runs before the command sees the file.
        Reply::tool(
            "t2",
            "edit",
            json!({"edits": [{"path": "a.txt", "old_string": "two", "new_string": "2"}]}),
        )
        .and_tool("t3", "shell", json!({"command": "cat a.txt"})),
        Reply::text("Changed **two** to 2."),
    ])
    .await;
    let host = Arc::new(TestHost::default());
    let (session, mut rx) = open(&s, host.clone(), |_| {});
    let stop = session.prompt("r1", "Change two to 2.").await.unwrap();
    assert_eq!(stop, Stop::Done);
    assert_eq!(read(&s.work.join("a.txt")), "one\n2\n");
    let events = drain(&mut rx);
    let r = results(&events);
    assert!(
        r.iter()
            .any(|(id, e, t)| id == "t1" && !e && t.contains("two")),
        "{r:?}"
    );
    assert!(
        r.iter()
            .any(|(id, e, t)| id == "t3" && !e && t.contains("one\n2")),
        "{r:?}"
    );
    assert!(
        events.iter().any(|e| matches!(e, Event::Delta { .. })),
        "the reply streams"
    );
    assert!(events.iter().any(|e| matches!(e, Event::Usage { .. })));
    assert!(matches!(
        events.last(),
        Some(Event::TurnEnded { stop: Stop::Done })
    ));
    assert_eq!(*host.runs.lock().unwrap(), vec!["cat a.txt".to_string()]);

    // Each request's usage carries the session's cost so far.
    let costs: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Usage {
                usage,
                session_cost,
            } => Some((usage.cost.unwrap(), *session_cost)),
            _ => None,
        })
        .collect();
    assert!(costs.len() >= 2, "{costs:?}");
    let total: f64 = costs.iter().map(|(c, _)| c).sum();
    assert!(total > 0.0 && (costs.last().unwrap().1 - total).abs() < 1e-12);

    // The saved session gives the same transcript, and its cost.
    let shown = session.store().with_state(|st| st.conversation.len());
    drop(session);
    let (_again, mut rx) = open(&s, host, |_| {});
    let Some(Event::Opened {
        entries,
        state,
        cost,
        ..
    }) = drain(&mut rx).into_iter().next()
    else {
        panic!("no opened event")
    };
    assert!((cost - total).abs() < 1e-12, "{cost} {total}");
    assert_eq!(state, State::Idle);
    assert!(entries.len() >= 5 && entries.len() <= shown, "{entries:?}");
    assert!(
        matches!(&entries.last().unwrap().blocks[0], Block::Text { text } if text == "Changed **two** to 2.")
    );
}

#[tokio::test]
async fn requests_carry_waxwings_prompt_tools_and_settings() {
    let s = setup(vec![Reply::text("Hi."), Reply::text("Hi again.")]).await;
    let (session, _rx) = open(&s, Arc::new(TestHost::default()), |_| {});
    session.prompt("r1", "Hello").await.unwrap();
    let body = &s.fake.requests()[0];
    assert_eq!(body["model"], "claude-sonnet-5-6", "the default model");
    assert_eq!(body["max_tokens"], 128_000);
    assert_eq!(body["thinking"]["type"], "adaptive");
    assert_eq!(body["output_config"]["effort"], "medium");
    assert_eq!(body["system"][0]["text"], waxwing::prompt::SYSTEM);
    let tools: Vec<&str> = body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(tools, ["read", "search", "edit", "shell", "todo_write"]);

    drop(session);
    let (session, _rx) = open(&s, Arc::new(TestHost::default()), |o| {
        o.model = Some("claude-haiku-5-5".into());
        o.effort = Some(waxwing::wire::Effort::Low);
    });
    session.prompt("r2", "Hello again").await.unwrap();
    let body = &s.fake.requests()[1];
    assert_eq!(body["model"], "claude-haiku-5-5");
    assert_eq!(body["output_config"]["effort"], "low");
    assert_eq!(
        body["messages"].as_array().unwrap().len(),
        3,
        "the first turn is kept"
    );
}

#[tokio::test]
async fn a_held_approval_survives_a_restart() {
    let s = setup(vec![
        Reply::tool(
            "t1",
            "edit",
            json!({"edits": [{"path": "a.txt", "old_string": "one", "new_string": "1"}]}),
        ),
        Reply::text("Done."),
    ])
    .await;
    let host = Arc::new(TestHost {
        ask_changes: true,
        ..TestHost::default()
    });
    let (session, mut rx) = open(&s, host.clone(), |_| {});
    assert_eq!(
        session.prompt("r1", "Edit it.").await.unwrap(),
        Stop::Waiting
    );
    assert_eq!(session.state(), State::Waiting);
    assert_eq!(
        read(&s.work.join("a.txt")),
        "one\ntwo\n",
        "nothing written yet"
    );
    let events = drain(&mut rx);
    assert!(events.iter().any(|e| matches!(e, Event::Entry { entry } if entry.blocks.iter().any(|b| matches!(b, Block::Approval { call, .. } if call == "t1")))));
    drop(session);

    // waxwing stops and starts again: the question is still there.
    let (session, mut rx) = open(&s, host, |_| {});
    let Some(Event::Opened { state, entries, .. }) = drain(&mut rx).into_iter().next() else {
        panic!()
    };
    assert_eq!(state, State::Waiting);
    assert!(
        entries
            .iter()
            .flat_map(|e| &e.blocks)
            .any(|b| matches!(b, Block::Approval { .. }))
    );
    let waiting: Vec<String> = session.waiting().into_iter().map(|c| c.id).collect();
    assert_eq!(waiting, ["t1"]);
    let stop = session.approve("t1", &Decision::Allow).await.unwrap();
    assert_eq!(stop, Some(Stop::Done));
    assert_eq!(read(&s.work.join("a.txt")), "1\ntwo\n");
    assert_eq!(s.fake.left(), 0);
}

#[tokio::test]
async fn a_cancel_during_a_held_approval_writes_nothing() {
    let s = setup(vec![
        Reply::tool(
            "t1",
            "edit",
            json!({"edits": [{"path": "a.txt", "old_string": "one", "new_string": "1"}]}),
        )
        .and_tool("t2", "shell", json!({"command": "touch made-by-shell"})),
        Reply::text("Fine."),
    ])
    .await;
    let host = Arc::new(TestHost {
        ask_changes: true,
        ..TestHost::default()
    });
    let (session, mut rx) = open(&s, host.clone(), |_| {});
    assert_eq!(
        session.prompt("r1", "Edit it.").await.unwrap(),
        Stop::Waiting
    );
    session.cancel().unwrap();
    assert_eq!(session.state(), State::Idle);
    assert_eq!(read(&s.work.join("a.txt")), "one\ntwo\n");
    assert!(!s.work.join("made-by-shell").exists());
    assert!(host.runs.lock().unwrap().is_empty());
    let r = results(&drain(&mut rx));
    assert!(
        r.iter().all(|(_, e, t)| *e && t.contains("Cancelled")),
        "{r:?}"
    );
    assert_eq!(r.len(), 2);
    // The session goes on.
    let host = Arc::new(TestHost::default());
    drop(session);
    let (session, _rx) = open(&s, host, |_| {});
    assert_eq!(session.state(), State::Idle);
    assert_eq!(
        session.prompt("r2", "Never mind.").await.unwrap(),
        Stop::Done
    );
}

#[tokio::test]
async fn a_command_running_when_waxwing_stops_is_not_run_again() {
    let s = setup(vec![
        Reply::tool(
            "t1",
            "shell",
            json!({"command": "echo once >> ran.txt; sleep 100"}),
        ),
        Reply::text("It may have run; I'll check."),
    ])
    .await;
    let host = Arc::new(TestHost {
        hang: true,
        ..TestHost::default()
    });
    let (session, _rx) = open(&s, host.clone(), |_| {});
    let task = tokio::spawn({
        let session = session.clone();
        async move { session.prompt("r1", "Run it.").await }
    });
    host.started.notified().await;
    // waxwing dies in the middle of the command.
    task.abort();
    let _ = task.await;
    drop(session);

    let host2 = Arc::new(TestHost::default());
    let (session, mut rx) = open(&s, host2.clone(), |_| {});
    assert_eq!(session.state(), State::Interrupted);
    let opened = drain(&mut rx);
    let r = results(&opened);
    assert!(
        r.iter()
            .any(|(id, e, t)| id == "t1" && *e && t.contains("may have run")),
        "{r:?}"
    );
    assert_eq!(session.resume().await.unwrap(), Stop::Done);
    assert!(host2.runs.lock().unwrap().is_empty(), "not run again");
    assert_eq!(host.runs.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_denied_call_never_runs() {
    let s = setup(vec![
        Reply::tool("t1", "shell", json!({"command": "touch nope"})),
        Reply::text("Understood."),
    ])
    .await;
    let host = Arc::new(TestHost {
        deny: Some("shell"),
        ..TestHost::default()
    });
    let (session, mut rx) = open(&s, host.clone(), |_| {});
    assert_eq!(session.prompt("r1", "Make it.").await.unwrap(), Stop::Done);
    assert!(!s.work.join("nope").exists());
    assert!(host.runs.lock().unwrap().is_empty());
    let r = results(&drain(&mut rx));
    assert!(
        r.iter().any(|(_, e, t)| *e && t.contains("not that one")),
        "{r:?}"
    );
}

#[tokio::test]
async fn a_prompt_sent_twice_is_taken_once() {
    let s = setup(vec![Reply::text("Once.")]).await;
    let (session, mut rx) = open(&s, Arc::new(TestHost::default()), |_| {});
    session.prompt("r1", "Hello").await.unwrap();
    session.prompt("r1", "Hello").await.unwrap();
    assert_eq!(s.fake.requests().len(), 1);
    let accepted: Vec<bool> = drain(&mut rx)
        .into_iter()
        .filter_map(|e| match e {
            Event::Accepted { duplicate, .. } => Some(duplicate),
            _ => None,
        })
        .collect();
    assert_eq!(accepted, [false, true]);
}

#[tokio::test]
async fn a_refused_key_ends_the_turn_and_says_so() {
    let s = setup(vec![Reply::failure(
        401,
        r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
    )])
    .await;
    let (session, _rx) = open(&s, Arc::new(TestHost::default()), |_| {});
    let stop = session.prompt("r1", "Hello").await.unwrap();
    let Stop::Error { message } = stop else {
        panic!("{stop:?}")
    };
    assert!(message.contains("invalid x-api-key"), "{message}");
    assert_eq!(s.fake.requests().len(), 1, "not retried");
    assert_eq!(session.state(), State::Idle);
}

#[tokio::test]
async fn a_cancel_while_running_stops_the_command() {
    let s = setup(vec![Reply::tool(
        "t1",
        "shell",
        json!({"command": "sleep 100"}),
    )])
    .await;
    let host = Arc::new(TestHost {
        hang: true,
        ..TestHost::default()
    });
    let (session, mut rx) = open(&s, host.clone(), |_| {});
    let task = tokio::spawn({
        let session = session.clone();
        async move { session.prompt("r1", "Wait.").await }
    });
    host.started.notified().await;
    session.cancel().unwrap();
    let stop = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(stop, Stop::Cancelled);
    assert_eq!(session.state(), State::Idle);
    let events = drain(&mut rx);
    assert!(results(&events).iter().any(|(id, e, _)| id == "t1" && *e));
}

#[tokio::test]
async fn compaction_is_written_message_by_message() {
    let s = setup(vec![
        // The reply reports a context past the point, so the loop compacts
        // once the read is answered, in the middle of the turn.
        Reply::tool("t1", "read", json!({"paths": ["a.txt"]})).tokens(3000, 40),
        Reply::text("## Summary\nThe user asked to look at a.txt, which has two lines.")
            .tokens(3100, 60),
        Reply::text("a.txt has two lines.").tokens(800, 20),
    ])
    .await;
    let (session, mut rx) = open(&s, Arc::new(TestHost::default()), |o| {
        o.compact_at = Some(1000);
    });
    assert_eq!(
        session.prompt("r1", "Look at a.txt.").await.unwrap(),
        Stop::Done
    );
    let requests = s.fake.requests();
    assert_eq!(requests.len(), 3);
    let last = requests[2]["messages"].as_array().unwrap();
    let text = serde_json::to_string(last).unwrap();
    assert!(
        text.contains("The user asked to look at a.txt"),
        "the summary goes on: {text}"
    );
    assert!(!text.contains("tool_use"), "the turn before it doesn't");

    // In the log: no whole replacement, and every message kept.
    let log = read(&s.log);
    assert!(!log.contains(r#""op":"replace""#), "{log}");
    assert!(log.contains(r#""op":"visibility""#));
    let events = drain(&mut rx);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Notice { text } if text.contains("compact")))
    );
    let entries = session.store().with_state(|st| {
        st.conversation
            .messages()
            .iter()
            .filter(|m| m.is_user_visible())
            .count()
    });
    assert!(entries >= 4, "the user still sees the turn: {entries}");
    let summary = session.store().with_state(|st| {
        st.conversation
            .messages()
            .iter()
            .any(|m| m.is_compaction_summary() && m.is_agent_visible() && !m.is_user_visible())
    });
    assert!(summary);
}

#[tokio::test]
async fn the_log_is_private_and_holds_no_key() {
    let s = setup(vec![Reply::text("Hi.")]).await;
    let (session, _rx) = open(&s, Arc::new(TestHost::default()), |_| {});
    session.prompt("r1", "Hello").await.unwrap();
    let log = read(&s.log);
    assert!(!log.contains("not-a-real-key"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&s.log).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let _: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
}
