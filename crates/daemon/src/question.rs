//! A question for Waxwing's model, with no session: `ridged` runs
//! `waxwing ask --pipe`, writes the question on its pipe with the key in it,
//! and returns the reply's text. Nothing is kept, on this host or in a file.
//!
//! - **The key** goes on the pipe and nowhere else: not in the arguments or
//!   the environment, a file or a log, and the pipe's copy is wiped once
//!   written. The prompt isn't logged either.
//! - **Late is an error.** The process is killed when its limit is up, with
//!   what it started, and the caller gets the error in time.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use waxwing_wire::{Question, wipe};

/// How long past its limit the program has to answer before it's killed. The
/// program ends its own request at the limit; this is for one that hangs.
const GRACE: Duration = Duration::from_secs(2);

/// The most of what the program says on stderr that's kept, for why it failed.
const STDERR_KEPT: usize = 8 * 1024;

/// The reply's text, from `waxwing` at `program` asked `question` within
/// `limit`; or the error, which never holds the key or the prompt.
// Nothing calls it yet: the Lookout's new-run naming (pull request #36) is
// its first caller, and lands after this.
#[allow(dead_code)]
pub fn ask(program: &Path, question: &Question, limit: Duration) -> Result<String, String> {
    let mut child = Command::new(program)
        .args([
            "ask",
            "--pipe",
            "--limit",
            &limit.as_secs().max(1).to_string(),
        ])
        .current_dir("/")
        .env_remove("RIDGE_SESSION")
        .env_remove("RIDGED")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("can't start {}: {e}", program.display()))?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");

    // The question goes in a thread of its own, as a write can block on a
    // program that has stopped reading; the line is wiped once written.
    let question = serde_json::to_string(question).map_err(|_| "the question didn't encode")?;
    let writer = std::thread::spawn(move || {
        let mut line = question;
        line.push('\n');
        let written = stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush());
        wipe(&mut line);
        // Dropped: its input closes, which is the end of the question.
        written.is_ok()
    });
    let said = std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = stdout.read_to_end(&mut said);
        said
    });
    let error = std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut buffer) {
            if n == 0 {
                break;
            }
            kept.extend_from_slice(&buffer[..n]);
            let excess = kept.len().saturating_sub(STDERR_KEPT);
            kept.drain(..excess);
        }
        String::from_utf8_lossy(&kept).trim().to_string()
    });

    let deadline = Instant::now() + limit + GRACE;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => break None,
        }
    };
    let Some(status) = status else {
        // SAFETY: the group is the child's own, not yet reaped, so its id is
        // still no one else's.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
        let _ = child.wait();
        let _ = (writer.join(), said.join(), error.join());
        return Err(format!("it didn't answer within {limit:?}"));
    };
    let _ = writer.join();
    let said = said.join().unwrap_or_default();
    let error = error.join().unwrap_or_default();
    if !status.success() {
        return Err(if error.is_empty() {
            format!("waxwing ended: {status}")
        } else {
            error
        });
    }
    String::from_utf8(said).map_err(|_| "its reply wasn't text".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use waxwing_wire::{Effort, Secret};

    const KEY: &str = "sk-not-a-real-key-question";
    const PROMPT: &str = "name a branch for the readme typo";

    fn question() -> Question {
        Question {
            system: "You name branches.".into(),
            prompt: PROMPT.into(),
            model: "claude-haiku-5-5".into(),
            effort: Effort::Low,
            key: Secret::new(KEY.into()),
            base_url: None,
        }
    }

    /// A stand-in for `waxwing ask --pipe`: a shell script in a folder of its
    /// own, which runs `body`.
    fn program(name: &str, body: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ridged-question-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("waxwing");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn the_reply_is_the_text_the_program_says() {
        let p = program("reply", "cat > /dev/null\nprintf 'fix/readme-typo'");
        let text = ask(&p, &question(), Duration::from_secs(10));
        assert_eq!(text.as_deref(), Ok("fix/readme-typo"));
    }

    #[test]
    fn the_key_goes_on_the_pipe_and_not_in_the_arguments() {
        let dir = std::env::temp_dir().join(format!("ridged-question-args-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let body = format!(
            "echo \"$*\" > '{d}/args'\ncat > '{d}/stdin'\nprintf ok",
            d = dir.display()
        );
        let p = program("args", &body);
        assert_eq!(
            ask(&p, &question(), Duration::from_secs(10)).as_deref(),
            Ok("ok")
        );
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(!args.contains(KEY) && !args.contains(PROMPT), "{args}");
        let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
        assert!(stdin.contains(KEY) && stdin.contains(PROMPT), "{stdin}");
    }

    #[test]
    fn a_late_answer_is_killed_and_reported_in_time() {
        let p = program("late", "cat > /dev/null\nsleep 30");
        let started = Instant::now();
        let error = ask(&p, &question(), Duration::from_secs(1)).unwrap_err();
        assert!(error.contains("didn't answer"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!error.contains(KEY) && !error.contains(PROMPT));
    }

    #[test]
    fn a_failure_says_why_without_the_key() {
        let p = program("fail", "cat > /dev/null\necho 'no key' >&2\nexit 1");
        assert_eq!(
            ask(&p, &question(), Duration::from_secs(10)),
            Err("no key".into())
        );
    }
}
