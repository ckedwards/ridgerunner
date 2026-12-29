//! What an agent's own record of its conversation says of its turn, for
//! what its hooks leave out: Copilot runs none when the user stops a turn or
//! allows a permission, and Claude Code's `Interrupt` doesn't come for every
//! stop. Claude Code's record is the conversation's transcript, Copilot's its
//! session's `events.jsonl`, both a line of JSON for each thing that happened.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// What happened in a turn, that a hook may not have said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// The user stopped it.
    Stopped,
    /// The user answered every permission prompt, and it goes on.
    Answered,
}

/// How much of a record's end is read: a stop is written last, with a few
/// short lines after it, and a record grows to megabytes.
const END: u64 = 64 * 1024;

/// Where Copilot keeps the session `id`, in its config folder: its hooks'
/// input doesn't say, but they run with its environment.
pub fn copilot(id: &str) -> Option<PathBuf> {
    let home = std::env::var_os("COPILOT_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".copilot")))?;
    Some(home.join("session-state").join(id).join("events.jsonl"))
}

/// How long the record is now; nothing written yet is 0.
pub fn length(record: &Path) -> u64 {
    std::fs::metadata(record).map_or(0, |m| m.len())
}

/// What the record at `record` says happened since it was `mark` long, as it
/// was when a hook last reported: an earlier turn's stop says nothing of this
/// one.
pub fn said_since(record: &Path, mark: u64) -> Option<Said> {
    let mut file = std::fs::File::open(record).ok()?;
    let length = file.metadata().ok()?.len();
    if length <= mark {
        return None;
    }
    let start = length.saturating_sub(END);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut end = Vec::new();
    file.take(END).read_to_end(&mut end).ok()?;
    said(&end, start, mark)
}

/// [`said_since`], of the record's `end`, which begins at byte `start`.
fn said(end: &[u8], start: u64, mark: u64) -> Option<Said> {
    let mut said = None;
    // Copilot's permission prompts still open, as several can be at once.
    let mut open = HashSet::new();
    let mut at = start;
    for line in end.split_inclusive(|b| *b == b'\n') {
        let new = at >= mark;
        at += line.len() as u64;
        // A line cut short, at either end, isn't JSON.
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let request = || v["data"]["requestId"].as_str().map(str::to_string);
        let now = match v["type"].as_str() {
            // A subagent's turn isn't the agent's.
            Some("user" | "assistant") if v["isSidechain"] == true => continue,
            Some("user") if interrupted(&v["message"]["content"]) => Some(Said::Stopped),
            Some("abort") => Some(Said::Stopped),
            // The turn went on, or another began.
            Some("user" | "assistant" | "user.message") => None,
            Some("permission.requested") => {
                open.extend(request());
                None
            }
            Some("permission.completed") => {
                if let Some(id) = request() {
                    open.remove(&id);
                }
                // Cancelled by the stop written just before it.
                if v["data"]["result"]["kind"] == "cancelled" {
                    continue;
                }
                Some(Said::Answered)
            }
            _ => continue,
        };
        if new {
            said = now;
        }
    }
    said.filter(|said| *said == Said::Stopped || open.is_empty())
}

/// Whether a user's message in Claude Code's transcript is the one it writes
/// itself for a stopped turn: "[Request interrupted by user]", or "… by user
/// for tool use]".
fn interrupted(content: &Value) -> bool {
    let is = |text: &Value| {
        (text.as_str()).is_some_and(|t| t.starts_with("[Request interrupted by user"))
    };
    is(content) || (content.as_array()).is_some_and(|parts| parts.iter().any(|p| is(&p["text"])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOPPED: &str = r#"{"type":"user","isSidechain":false,"message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}"#;
    const PROMPT: &str =
        r#"{"type":"user","isSidechain":false,"message":{"role":"user","content":"Go on"}}"#;
    const ASKED: &str = r#"{"type":"assistant","isSidechain":false,"message":{"content":[{"type":"tool_use","name":"AskUserQuestion"}]}}"#;
    const ABORT: &str = r#"{"type":"abort","data":{"reason":"user_initiated"}}"#;

    fn lines(lines: &[&str]) -> String {
        lines.iter().map(|l| format!("{l}\n")).collect()
    }

    fn requested(id: &str) -> String {
        format!(r#"{{"type":"permission.requested","data":{{"requestId":"{id}"}}}}"#)
    }

    fn completed(id: &str, kind: &str) -> String {
        format!(
            r#"{{"type":"permission.completed","data":{{"requestId":"{id}","result":{{"kind":"{kind}"}}}}}}"#
        )
    }

    #[test]
    fn claude_codes_transcript_says_a_turn_was_stopped() {
        let before = lines(&[PROMPT, ASKED]);
        let mark = before.len() as u64;
        // With what it writes after a stop.
        let trailer = r#"{"type":"last-prompt","lastPrompt":"Go on"}"#;
        let stopped = before.clone() + &lines(&[STOPPED, trailer]);
        assert_eq!(said(stopped.as_bytes(), 0, mark), Some(Said::Stopped));
        assert_eq!(said(before.as_bytes(), 0, mark), None);
        // One before the last report, or a turn since.
        assert_eq!(said(stopped.as_bytes(), 0, stopped.len() as u64), None);
        let again = stopped + &lines(&[PROMPT]);
        assert_eq!(said(again.as_bytes(), 0, mark), None);
        // A subagent's, and one quoted by a tool's result.
        let theirs = STOPPED.replace("false", "true");
        assert_eq!(said(lines(&[&theirs]).as_bytes(), 0, 0), None);
        let quoted = r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"[Request interrupted by user]"}]}}"#;
        assert_eq!(said(lines(&[quoted]).as_bytes(), 0, 0), None);
    }

    #[test]
    fn copilots_events_say_a_turn_was_stopped_or_goes_on() {
        let before = lines(&[&requested("a")]);
        let mark = before.len() as u64;
        let since = |after: &[&str]| said((before.clone() + &lines(after)).as_bytes(), 0, mark);
        assert_eq!(since(&[]), None);
        // Esc at the prompt cancels it, after the stop.
        let cancelled = completed("a", "cancelled");
        assert_eq!(since(&[ABORT, &cancelled]), Some(Said::Stopped));
        // Allowed, or denied with what to do instead: it goes on.
        let allowed = completed("a", "approved");
        assert_eq!(since(&[&allowed]), Some(Said::Answered));
        let denied = completed("a", "denied-interactively-by-user");
        assert_eq!(since(&[&denied]), Some(Said::Answered));
        // Then stopped, as with Ctrl+C.
        assert_eq!(since(&[&allowed, ABORT]), Some(Said::Stopped));
        // Another prompt is still open.
        assert_eq!(since(&[&requested("b"), &allowed]), None);
        let both = [&requested("b"), &allowed, &completed("b", "approved")];
        assert_eq!(since(&both.map(String::as_str)), Some(Said::Answered));
    }

    #[test]
    fn only_a_records_end_is_read() {
        let path = std::env::temp_dir().join(format!("ridged-test-record-{}", std::process::id()));
        assert_eq!((length(&path), said_since(&path, 0)), (0, None));
        let long = format!(
            r#"{{"type":"other","data":"{}"}}"#,
            "é".repeat(END as usize)
        );
        std::fs::write(&path, lines(&[STOPPED, &long])).unwrap();
        let mark = length(&path);
        assert_eq!(said_since(&path, mark), None);
        std::fs::write(&path, lines(&[STOPPED, &long, STOPPED])).unwrap();
        assert_eq!(said_since(&path, mark), Some(Said::Stopped));
        std::fs::remove_file(&path).unwrap();
    }
}
