//! `waxwing ask`, as a user and as `ridged` runs it, against a fake model
//! provider. Each run's folders are checked afterward: a question keeps
//! nothing, so no file is in them, and the key and the prompt are in none of
//! the output.

use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use waxwing::testing::{FakeProvider, Reply};

const KEY: &str = "not-a-real-key-ask-cli";
const PROMPT: &str = "name a branch for the typo in the readme";

struct Dirs {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    state: PathBuf,
}

fn dirs() -> Dirs {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    Dirs {
        state: root.join("state"),
        home,
        root,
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

/// Every file under `dir`.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else {
            out.push(path);
        }
    }
    out
}

fn question(base: &str) -> String {
    json!({
        "system": "You name git branches.",
        "prompt": PROMPT,
        "model": "claude-haiku-5-5",
        "effort": "low",
        "key": KEY,
        "base_url": base,
    })
    .to_string()
}

/// `waxwing ask --pipe` with `question` on its stdin, run to its end.
async fn pipe(d: &Dirs, limit: &str, question: &str) -> std::process::Output {
    let mut child = waxwing(d)
        .args(["ask", "--pipe", "--limit", limit])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(format!("{question}\n").as_bytes())
        .await
        .unwrap();
    drop(stdin);
    child.wait_with_output().await.unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn assert_secret_free(out: &std::process::Output) {
    for stream in [&out.stdout, &out.stderr] {
        let t = text(stream);
        assert!(!t.contains(KEY) && !t.contains(PROMPT), "{t}");
    }
}

fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(-1)
}

#[tokio::test]
async fn pipe_answers_the_question_and_keeps_nothing() {
    let fake = FakeProvider::start([Reply::text("fix/readme-typo")]).await;
    let d = dirs();
    let before = files_under(&d.root);

    let out = pipe(&d, "10", &question(fake.url())).await;
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "fix/readme-typo");
    assert_secret_free(&out);

    let body = fake.requests().remove(0);
    assert!(body.get("tools").is_none(), "{body}");
    assert_eq!(body["max_tokens"], 4096);
    assert!(body["messages"].to_string().contains(PROMPT));

    assert!(!d.state.exists(), "the state folder was made");
    assert_eq!(files_under(&d.root), before);
}

#[tokio::test]
async fn a_command_line_question_takes_its_key_from_the_config_file() {
    let fake = FakeProvider::start([Reply::text("feat/sort-runs")]).await;
    let d = dirs();
    std::fs::write(
        d.home.join("config.toml"),
        format!(
            "base_url = \"{}\"\n\n[key]\nenv = \"WAXWING_ASK_TEST_KEY\"\n",
            fake.url()
        ),
    )
    .unwrap();
    let before = files_under(&d.root);

    let out = waxwing(&d)
        .env("WAXWING_ASK_TEST_KEY", KEY)
        .args(["ask", PROMPT])
        .output()
        .await
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "feat/sort-runs");
    assert_secret_free(&out);

    // Haiku at low effort unless the command line says otherwise.
    let body = fake.requests().remove(0);
    assert_eq!(body["model"], "claude-haiku-5-5");
    assert_eq!(body["output_config"]["effort"], "low");
    assert_eq!(files_under(&d.root), before);
}

#[tokio::test]
async fn a_failed_question_exits_with_its_error_and_no_key() {
    let body = format!("{{\"error\":{{\"message\":\"invalid x-api-key {KEY}\"}}}}");
    let fake = FakeProvider::start([Reply::failure(401, &body)]).await;
    let d = dirs();

    let out = pipe(&d, "10", &question(fake.url())).await;
    assert_eq!(exit_code(out.status), 1);
    assert!(out.stdout.is_empty());
    assert!(!out.stderr.is_empty());
    assert_secret_free(&out);
}

#[tokio::test]
async fn a_late_answer_ends_at_the_limit() {
    let fake = FakeProvider::start([Reply::text("late").after(Duration::from_secs(30))]).await;
    let d = dirs();

    let started = Instant::now();
    let out = pipe(&d, "1", &question(fake.url())).await;
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(exit_code(out.status), 1);
    assert!(
        text(&out.stderr).contains("didn't answer within"),
        "{}",
        text(&out.stderr)
    );
    assert_secret_free(&out);
}
