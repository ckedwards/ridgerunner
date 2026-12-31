//! A new branch's name, from the first prompt of the run that starts on it:
//! the run's own agent is asked once for one, with a small model, no tools
//! and nothing but the prompt. When it has none to give in time, the name is
//! the one the app made from the prompt's words.

use crate::{git, in_login_shell};
use std::{
    io::Read,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// How long the agent has, its shell's start included.
const LIMIT: Duration = Duration::from_secs(5);

/// How much of a prompt it gets, and how long a name it may give.
const PROMPT_MOST: usize = 2000;
const NAME_MOST: usize = 60;

const TYPES: [&str; 9] = [
    "feat", "fix", "docs", "test", "refactor", "perf", "build", "ci", "spike",
];

/// A name for a branch of the repository at `path` that no branch has: from
/// `agent`, the command of the run's agent, if it can be asked, or else
/// `fallback`.
pub fn name_branch(path: &str, agent: Option<&str>, prompt: &str, fallback: &str) -> String {
    let taken = branches(path);
    let asked = agent.and_then(|agent| match asked(agent, prompt) {
        Ok(name) => free(&name, &taken),
        Err(e) => {
            eprintln!("ridged: {agent} didn't name a branch: {e}");
            None
        }
    });
    asked
        .or_else(|| free(fallback, &taken))
        .unwrap_or_else(|| fallback.to_string())
}

/// What `agent` calls the work in `prompt`.
fn asked(agent: &str, prompt: &str) -> Result<String, String> {
    let prompt: String = (prompt.chars().filter(|c| *c != '\0'))
        .take(PROMPT_MOST)
        .collect();
    let ask = format!(
        "Name a git branch for the task below. Do not do the task. Answer with the name only: \
         type/two-to-four-words, lowercase, hyphens. Type is one of {}.\n\nTask: {prompt}",
        TYPES.join(", ")
    );
    let words = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let said = match agent {
        // The user's own settings, as they may say how it's reached, but none
        // of their hooks, which would take this for a session.
        "claude" => run(in_login_shell(
            "claude",
            &words(&[
                "-p",
                &ask,
                "--model",
                "haiku",
                "--effort",
                "low",
                "--tools",
                "",
                "--setting-sources",
                "user",
                "--settings",
                r#"{"disableAllHooks":true}"#,
                "--strict-mcp-config",
                "--no-session-persistence",
                "--system-prompt",
                "You name git branches. You never do the task you are given.",
            ]),
        )),
        // It saves every session, so it gets a home of its own, gone after.
        // Which models there are is up to the user's plan: it picks.
        "copilot" => {
            let home = Home::new()?;
            let mut command = in_login_shell(
                "copilot",
                &words(&[
                    "-p",
                    &ask,
                    "--silent",
                    "--model",
                    "auto",
                    "--available-tools",
                    "",
                    "--no-custom-instructions",
                    "--disable-builtin-mcps",
                    "--no-ask-user",
                ]),
            );
            command
                .env("COPILOT_HOME", &home.0)
                .env("COPILOT_AUTO_UPDATE", "false")
                .env("COPILOT_AUTO_TIER", "efficiency");
            run(command)
        }
        _ => return Err("it can't be asked".into()),
    }?;
    name_in(&said).ok_or_else(|| "its answer isn't a name".into())
}

/// A folder of its own for one question, removed with what's in it.
struct Home(std::path::PathBuf);

impl Home {
    fn new() -> Result<Self, String> {
        use std::os::unix::fs::DirBuilderExt;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let own = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ridgerunner-naming-{}-{own}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        (std::fs::DirBuilder::new().mode(0o700).create(&dir))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What `command` prints, if it ends well within [`LIMIT`]; it's killed, with
/// what it started, if it doesn't.
fn run(mut command: Command) -> Result<String, String> {
    let mut child = command
        // It isn't the agent of the session this may have been started from.
        .env_remove("RIDGE_SESSION")
        .env_remove("RIDGED")
        .env_remove("CLAUDECODE")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("can't start it: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let read = std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = stdout.read_to_end(&mut said);
        String::from_utf8_lossy(&said).into_owned()
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < LIMIT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                // SAFETY: the group is the child's own, which isn't reaped
                // yet, so its id is no one else's.
                unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                let _ = child.wait();
                return Err(format!("it took over {} s", LIMIT.as_secs()));
            }
        }
    };
    match status.success() {
        true => read.join().map_err(|_| "its output wasn't read".into()),
        false => Err(format!("it ended with {status}")),
    }
}

/// The name in what the agent said: its last line that is one, as a login
/// may print before it.
fn name_in(said: &str) -> Option<String> {
    (said.lines().rev())
        .map(|line| line.trim().trim_matches(['`', '"', '\'', '*']))
        .find(|line| is_name(line))
        .map(String::from)
}

fn is_name(name: &str) -> bool {
    let Some((kind, rest)) = name.split_once('/') else {
        return false;
    };
    TYPES.contains(&kind)
        && name.len() <= NAME_MOST
        && !rest.is_empty()
        && !rest.starts_with('-')
        && !rest.ends_with('-')
        && (rest.chars()).all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The branches here, and the remote's.
fn branches(path: &str) -> Vec<String> {
    let format = "--format=%(refname)";
    let refs = ["for-each-ref", format, "refs/heads", "refs/remotes/origin"];
    let refs = git(path, &refs).unwrap_or_default();
    (refs.lines())
        .filter_map(|r| {
            r.strip_prefix("refs/heads/")
                .or_else(|| r.strip_prefix("refs/remotes/origin/"))
        })
        .map(String::from)
        .collect()
}

/// `name`, or with a number after it when it's taken; none when no number
/// helps. Git keeps a branch as a file, so `fix` and `fix/total` can't both
/// be.
fn free(name: &str, taken: &[String]) -> Option<String> {
    let clash = |name: &str| {
        let inside = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|r| r.starts_with('/'));
        (taken.iter()).any(|t| t == name || inside(t, name) || inside(name, t))
    };
    if name.is_empty() {
        return None;
    }
    std::iter::once(name.to_string())
        .chain((2..100).map(|n| format!("{name}-{n}")))
        .find(|name| !clash(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Repo;

    #[test]
    fn only_a_name_is_taken_from_the_answer() {
        let name = |said: &str| name_in(said);
        assert_eq!(
            name("fix/readme-typo\n").as_deref(),
            Some("fix/readme-typo")
        );
        assert_eq!(
            name("Welcome!\n\n`feat/sort-runs`\n\n").as_deref(),
            Some("feat/sort-runs")
        );
        for said in [
            "",
            "I can't do that.",
            "readme-typo",
            "chore/tidy",
            "fix/",
            "fix/-rf",
            "fix/a b",
            "fix/$(id)",
            "fix/a/../b",
        ] {
            assert_eq!(name(said), None, "{said}");
        }
        assert_eq!(name(&format!("fix/{}", "a".repeat(NAME_MOST))), None);
    }

    #[test]
    fn a_name_taken_gets_a_number() {
        let taken = ["fix/total", "fix/total-2", "docs"].map(String::from);
        assert_eq!(free("fix/cart", &taken).as_deref(), Some("fix/cart"));
        assert_eq!(free("fix/total", &taken).as_deref(), Some("fix/total-3"));
        // One that would be a folder where a branch is, or the reverse.
        assert_eq!(free("docs/api", &taken), None);
        assert_eq!(free("fix", &taken).as_deref(), Some("fix-2"));
        assert_eq!(free("", &taken), None);
    }

    #[test]
    fn without_an_agent_to_ask_it_is_the_prompts_words() {
        let repo = Repo::new("naming");
        let name = |agent| name_branch(repo.path(), agent, "Fix it", "fix-it");
        assert_eq!(name(None), "fix-it");
        assert_eq!(name(Some("waxwing")), "fix-it");
        repo.git(&["branch", "fix-it"]);
        assert_eq!(name(None), "fix-it-2");
    }

    #[test]
    fn a_question_that_fails_or_hangs_ends() {
        let sh = |line: &str| {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", line]);
            run(command)
        };
        assert_eq!(sh("echo fix/it").as_deref(), Ok("fix/it\n"));
        assert!(sh("echo fix/it; exit 1").is_err());
        let started = Instant::now();
        // What it started ends too, or its output would be waited for.
        assert!(sh("sleep 30 & wait").unwrap_err().contains("took over"));
        assert!(started.elapsed() < LIMIT * 2);
    }
}
