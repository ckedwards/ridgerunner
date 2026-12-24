//! Sync stack's side on the host: what it would do, from a trial merge,
//! touching nothing; the model the run's agent has, for the agent that
//! resolves a conflict; and `ridged steps`, which makes that agent's stream of
//! events the steps its output shows.

use proto::SyncState;
use serde_json::Value;
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::process::Stdio;

/// What Sync stack would do: which branches are behind the one they go
/// into, which aren't where their remote branches are, and where a trial
/// merge conflicts.
pub fn sync_state(path: &str, trunk: &str, branches: &[String]) -> Result<SyncState, String> {
    let trunk = trunk_ref(path, trunk)?;
    let mut state = SyncState {
        trunk: trunk.clone(),
        ..SyncState::default()
    };
    for (i, branch) in branches.iter().enumerate() {
        let parent = match i {
            0 => trunk.clone(),
            _ => branches[i - 1].clone(),
        };
        let held = (crate::git_command())
            .args(["-C", path, "merge-base", "--is-ancestor", &parent, branch])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("can't run git: {e}"))?;
        if !held.success() {
            state.behind.push(branch.clone());
            let files = trial_merge(path, &parent, branch);
            if !files.is_empty() {
                state.conflicts.push((branch.clone(), files));
            }
        }
        let local = crate::git(
            path,
            &[
                "rev-parse",
                "-q",
                "--verify",
                &format!("refs/heads/{branch}"),
            ],
        );
        let remote = crate::git(
            path,
            &[
                "rev-parse",
                "-q",
                "--verify",
                &format!("refs/remotes/origin/{branch}"),
            ],
        );
        if local.is_err() || local != remote {
            state.unpushed.push(branch.clone());
        }
    }
    Ok(state)
}

/// The branch the bottom one goes into, as last fetched: the trunk's remote
/// branch if there is one, else the trunk; with no trunk named, the remote's
/// default branch.
fn trunk_ref(path: &str, trunk: &str) -> Result<String, String> {
    if trunk.is_empty() {
        return crate::git(
            path,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )
        .map_err(|_| "no trunk: the remote names no default branch".to_string());
    }
    let remote = format!("refs/remotes/origin/{trunk}");
    Ok(
        match crate::git(path, &["rev-parse", "-q", "--verify", &remote]) {
            Ok(_) => format!("origin/{trunk}"),
            Err(_) => trunk.to_string(),
        },
    )
}

/// The files a merge of `branch` onto `onto` conflicts in, written nowhere.
fn trial_merge(path: &str, onto: &str, branch: &str) -> Vec<String> {
    let output = (crate::git_command())
        .args([
            "-C",
            path,
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
        ])
        .args([onto, branch])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match output {
        // 1 is a conflict: the tree, then the files.
        Ok(o) if o.status.code() == Some(1) => String::from_utf8_lossy(&o.stdout)
            .lines()
            .skip(1)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// The model an agent has in a conversation: its last reply's, from the
/// transcript Claude Code keeps or the events Copilot does, else the one its
/// settings name.
pub fn agent_model(agent: &str, conversation: &str) -> Option<String> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let dir = |var: &str, default: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(default))
    };
    match agent {
        "claude" => {
            let config = dir("CLAUDE_CONFIG_DIR", ".claude");
            let transcript = (std::fs::read_dir(config.join("projects")).ok()?)
                .flatten()
                .map(|d| d.path().join(format!("{conversation}.jsonl")))
                .find(|p| p.is_file());
            (transcript.and_then(|t| last_model(&t, claude_model)))
                .or_else(|| settings_model(&config.join("settings.json")))
        }
        "copilot" => {
            let config = dir("COPILOT_HOME", ".copilot");
            let events = config
                .join("session-state")
                .join(conversation)
                .join("events.jsonl");
            last_model(&events, copilot_model)
                .or_else(|| settings_model(&config.join("settings.json")))
        }
        _ => None,
    }
}

/// The last model `model_of` finds in a file of JSON lines, read from its
/// last few megabytes.
fn last_model(path: &std::path::Path, model_of: fn(&Value) -> Option<String>) -> Option<String> {
    const TAIL: u64 = 4 * 1024 * 1024;
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut text = Vec::new();
    file.read_to_end(&mut text).ok()?;
    let text = String::from_utf8_lossy(&text);
    (text.lines().rev())
        .filter(|l| l.contains("\"model\""))
        .find_map(|l| model_of(&serde_json::from_str(l).ok()?))
}

fn claude_model(event: &Value) -> Option<String> {
    let model = (event.get("type")?.as_str()? == "assistant")
        .then(|| event.pointer("/message/model")?.as_str())??;
    (!model.starts_with('<')).then(|| model.to_string())
}

fn copilot_model(event: &Value) -> Option<String> {
    let model = match event.get("type")?.as_str()? {
        "assistant.message" | "tool.execution_start" => event.pointer("/data/model"),
        "session.model_change" => event.pointer("/data/newModel"),
        _ => None,
    }?;
    Some(model.as_str()?.to_string())
}

fn settings_model(path: &std::path::Path) -> Option<String> {
    let settings: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    Some(settings.get("model")?.as_str()?.to_string())
}

/// `ridged steps <agent>`: the agent's events, on stdin, as the steps it
/// took, one a line, and what it said.
pub fn steps(agent: &str) {
    let cwd = std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stdout = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let mut out = stdout.lock();
        for step in step_lines(agent, &line, &cwd) {
            let _ = writeln!(out, "{step}");
        }
        let _ = out.flush();
    }
}

/// What one event says, as lines of the steps: a tool used, with what it was
/// used on, or what the agent said. A line that isn't an event is passed on.
pub fn step_lines(agent: &str, line: &str, cwd: &str) -> Vec<String> {
    let Ok(event) = serde_json::from_str::<Value>(line) else {
        return match line.trim().is_empty() {
            true => Vec::new(),
            false => vec![line.to_string()],
        };
    };
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
    let said = |text: &str| -> Vec<String> {
        let text = text.trim();
        match text.is_empty() {
            true => Vec::new(),
            false => vec![String::new(), text.to_string(), String::new()],
        }
    };
    match (agent, kind) {
        ("claude", "system") if event.get("subtype").and_then(Value::as_str) == Some("init") => {
            let model = event
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("its default model");
            vec![format!("Started, with {model}.")]
        }
        ("claude", "assistant") => {
            let Some(content) = event.pointer("/message/content").and_then(Value::as_array) else {
                return Vec::new();
            };
            content
                .iter()
                .flat_map(|part| match part.get("type").and_then(Value::as_str) {
                    Some("tool_use") => {
                        let name = part.get("name").and_then(Value::as_str).unwrap_or("a tool");
                        vec![tool_step(name, part.get("input"), cwd)]
                    }
                    Some("text") => said(part.get("text").and_then(Value::as_str).unwrap_or("")),
                    _ => Vec::new(),
                })
                .collect()
        }
        ("claude", "result") => {
            let error = event
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let subtype = event.get("subtype").and_then(Value::as_str).unwrap_or("");
            match error || subtype != "success" {
                true => vec![format!("The agent stopped: {}.", subtype.replace('_', " "))],
                false => vec!["The agent finished.".to_string()],
            }
        }
        ("copilot", "tool.execution_start") => {
            let name = event
                .pointer("/data/toolName")
                .and_then(Value::as_str)
                .unwrap_or("a tool");
            vec![tool_step(name, event.pointer("/data/arguments"), cwd)]
        }
        ("copilot", "assistant.message") => said(
            event
                .pointer("/data/content")
                .and_then(Value::as_str)
                .unwrap_or(""),
        ),
        ("copilot", "session.error") => {
            let message = event
                .pointer("/data/message")
                .and_then(Value::as_str)
                .unwrap_or("");
            vec![format!("The agent stopped: {message}")]
        }
        _ => Vec::new(),
    }
}

/// A tool's use as a step: a command as it was run, a file by its path
/// from the worktree.
fn tool_step(name: &str, input: Option<&Value>, cwd: &str) -> String {
    let field = |key: &str| input.and_then(|i| i.get(key)).and_then(Value::as_str);
    let short = |path: &str| {
        path.strip_prefix(cwd)
            .map(|p| p.trim_start_matches('/').to_string())
            .unwrap_or_else(|| path.to_string())
    };
    if let Some(command) = field("command") {
        let first = command.lines().next().unwrap_or("");
        return format!("  $ {first}");
    }
    let path = field("file_path").or_else(|| field("path"));
    let verb = match name.to_lowercase().as_str() {
        "read" | "view" => "Read",
        "edit" | "multiedit" | "str_replace" | "str_replace_editor" | "apply_patch" => "Edited",
        "write" | "create" => "Wrote",
        "grep" | "glob" | "search" => "Searched",
        _ => name,
    };
    match (path, field("pattern")) {
        (Some(path), _) => format!("  {verb} {}", short(path)),
        (None, Some(pattern)) => format!("  {verb} for {pattern}"),
        (None, None) => format!("  {verb}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claudes_events_are_its_steps_and_what_it_said() {
        let cwd = "/srv/shop";
        let lines = [
            r#"{"type":"system","subtype":"init","model":"claude-opus-5-5"}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","content":[{"type":"tool_use","name":"Read","input":{"file_path":"/srv/shop/src/cart.rs"}}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"git add src/cart.rs\ngit status"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Kept both totals."}]}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"Kept both totals."}"#,
        ];
        let steps: Vec<String> = lines
            .iter()
            .flat_map(|l| step_lines("claude", l, cwd))
            .collect();
        assert_eq!(
            steps,
            [
                "Started, with claude-opus-5-5.",
                "  Read src/cart.rs",
                "  $ git add src/cart.rs",
                "",
                "Kept both totals.",
                "",
                "The agent finished."
            ]
        );
    }

    #[test]
    fn a_claude_that_ran_out_of_turns_says_it_stopped() {
        let line = r#"{"type":"result","subtype":"error_max_turns","is_error":true}"#;
        assert_eq!(
            step_lines("claude", line, ""),
            ["The agent stopped: error max turns."]
        );
    }

    #[test]
    fn copilots_events_are_its_steps_and_what_it_said() {
        let lines = [
            r#"{"type":"tool.execution_start","data":{"toolName":"view","arguments":{"path":"/w/src/a.ts"},"model":"gpt-6-luna"}}"#,
            r#"{"type":"tool.execution_start","data":{"toolName":"bash","arguments":{"command":"git rebase --continue"}}}"#,
            r#"{"type":"assistant.message","data":{"content":"Resolved a.ts.","model":"gpt-6-luna"}}"#,
            r#"{"type":"session.usage_record","data":{}}"#,
        ];
        let steps: Vec<String> = lines
            .iter()
            .flat_map(|l| step_lines("copilot", l, "/w"))
            .collect();
        assert_eq!(
            steps,
            [
                "  Read src/a.ts",
                "  $ git rebase --continue",
                "",
                "Resolved a.ts.",
                ""
            ]
        );
    }

    #[test]
    fn a_line_that_isnt_an_event_is_passed_on() {
        assert_eq!(
            step_lines("claude", "Error: not signed in", ""),
            ["Error: not signed in"]
        );
        assert!(step_lines("claude", "", "").is_empty());
    }

    fn git(dir: &std::path::Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            ok.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&ok.stderr)
        );
    }

    #[test]
    fn a_branch_behind_is_found_with_where_it_would_conflict() {
        let dir = std::env::temp_dir().join(format!("ridged-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |text: &str| std::fs::write(dir.join("cart.rs"), text).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        write("total = 1\n");
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "first"]);
        git(&dir, &["checkout", "-qb", "receipt"]);
        write("total = 2\n");
        git(&dir, &["commit", "-qam", "receipt"]);
        git(&dir, &["checkout", "-qb", "email"]);
        std::fs::write(dir.join("email.rs"), "x").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "email"]);
        let path = dir.to_str().unwrap();
        let branches = ["receipt".to_string(), "email".to_string()];
        let state = sync_state(path, "main", &branches).unwrap();
        assert!(state.behind.is_empty(), "{state:?}");
        assert_eq!(state.unpushed, branches, "no remote branches");
        assert_eq!(state.trunk, "main", "no remote: the trunk itself");
        git(&dir, &["checkout", "-q", "main"]);
        write("total = 3\n");
        git(&dir, &["commit", "-qam", "main moved"]);
        let state = sync_state(path, "main", &branches).unwrap();
        assert_eq!(state.behind, ["receipt"]);
        assert_eq!(
            state.conflicts,
            [("receipt".to_string(), vec!["cart.rs".to_string()])]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_model_is_the_last_replys() {
        let dir = std::env::temp_dir().join(format!("ridged-model-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let transcript = dir.join("t.jsonl");
        std::fs::write(
            &transcript,
            [
                r#"{"type":"assistant","message":{"model":"claude-sonnet-5-5"}}"#,
                r#"{"type":"user","message":{"content":"hi"}}"#,
                r#"{"type":"assistant","message":{"model":"claude-opus-5-5"}}"#,
                r#"{"type":"assistant","message":{"model":"<synthetic>"}}"#,
            ]
            .join("\n"),
        )
        .unwrap();
        assert_eq!(
            last_model(&transcript, claude_model).as_deref(),
            Some("claude-opus-5-5")
        );
        let events = dir.join("e.jsonl");
        std::fs::write(
            &events,
            r#"{"type":"assistant.message","data":{"model":"gpt-6-luna","content":""}}"#,
        )
        .unwrap();
        assert_eq!(
            last_model(&events, copilot_model).as_deref(),
            Some("gpt-6-luna")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
