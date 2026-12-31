//! What an agent is doing, in a line, from its hook's input: for the lookout's
//! list of runs. What the user asked, then each tool as it's used or a question
//! as it's asked, and what it said at the end.

use proto::plain_line;
use serde_json::Value;

/// The line `input` gives, a hook's input in Claude Code's names or
/// Copilot's; none when it says nothing new, as after a tool.
pub fn line(input: &str) -> Option<String> {
    let v: Value = serde_json::from_str(input).ok()?;
    let text = |keys: &[&str]| {
        (keys.iter()).find_map(|k| v[*k].as_str().map(String::from).filter(|s| !s.is_empty()))
    };
    // After a tool, its input is there too, and was told before it.
    if v.get("tool_response").is_some() || v.get("toolResult").is_some() {
        return None;
    }
    if let Some(tool) = text(&["tool_name", "toolName"]) {
        let args = match (v.get("tool_input")).or_else(|| v.get("toolArgs")) {
            Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
            Some(args) => args.clone(),
            None => Value::Null,
        };
        let cwd = v["cwd"].as_str().unwrap_or_default();
        return Some(of_tool(&tool, &args, cwd));
    }
    // Not a notification's `message`, as "Claude needs your permission": the
    // state says so, and the line before it says for what.
    plain_line(&text(&["last_assistant_message", "prompt"])?)
}

/// A tool in a few words: what it says it's for, or its name and what it's on.
fn of_tool(tool: &str, args: &Value, cwd: &str) -> String {
    let arg = |keys: &[&str]| {
        (keys.iter())
            .find_map(|k| args[*k].as_str())
            .and_then(plain_line)
    };
    let asked = args["questions"][0]["question"].as_str();
    if let Some(question) = asked.and_then(plain_line).or_else(|| arg(&["question"])) {
        return format!("Asks: {question}");
    }
    if let Some(what) = arg(&["description"]) {
        return what;
    }
    // An MCP tool's, without its server's.
    let name = tool.rsplit("__").next().unwrap_or(tool);
    if let Some(path) = arg(&["file_path", "notebook_path", "path"]) {
        let path = (path.strip_prefix(cwd))
            .and_then(|p| p.strip_prefix('/'))
            .unwrap_or(&path);
        return format!("{name} {path}");
    }
    match arg(&["command", "pattern", "query", "url"]) {
        Some(on) => format!("{name} {on}"),
        None => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::line as says;

    #[test]
    fn a_tool_is_said_by_what_its_on() {
        let edit = r#"{"cwd":"/w/shop","tool_name":"Edit","tool_input":{"file_path":"/w/shop/src/cart.rs","old_string":"a"}}"#;
        assert_eq!(says(edit).as_deref(), Some("Edit src/cart.rs"));
        let other =
            r#"{"cwd":"/w/shop","tool_name":"Read","tool_input":{"file_path":"/w/shopping/a"}}"#;
        assert_eq!(says(other).as_deref(), Some("Read /w/shopping/a"));
        let bash = r#"{"tool_name":"Bash","tool_input":{"command":"cargo test","description":"Run the tests"}}"#;
        assert_eq!(says(bash).as_deref(), Some("Run the tests"));
        let plain = r#"{"tool_name":"Bash","tool_input":{"command":"cargo test\ncargo clippy"}}"#;
        assert_eq!(says(plain).as_deref(), Some("Bash cargo test"));
        let mcp = r#"{"tool_name":"mcp__ridgerunner__runs","tool_input":{}}"#;
        assert_eq!(says(mcp).as_deref(), Some("runs"));
        // Copilot's arguments are JSON in a string.
        let copilot = r#"{"cwd":"/w","toolName":"view","toolArgs":"{\"path\":\"/w/a.rs\"}"}"#;
        assert_eq!(says(copilot).as_deref(), Some("view a.rs"));
        let ask = r#"{"tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Round each line?"}]}}"#;
        assert_eq!(says(ask).as_deref(), Some("Asks: Round each line?"));
    }

    #[test]
    fn after_a_tool_the_line_stays() {
        let after = r#"{"tool_name":"Edit","tool_input":{"file_path":"/a"},"tool_response":{}}"#;
        assert_eq!(says(after), None);
        assert_eq!(says(r#"{"session_id":"c"}"#), None);
        assert_eq!(says("not json"), None);
        let batch = r#"{"hook_event_name":"PostToolBatch","tool_calls":[{"tool_name":"Read"}]}"#;
        assert_eq!(says(batch), None);
        let waits =
            r#"{"notification_type":"permission_prompt","message":"Claude needs your permission"}"#;
        assert_eq!(says(waits), None);
    }

    #[test]
    fn what_was_asked_and_said_is_one_plain_line() {
        let prompt = r#"{"prompt":"\n\nFix the   total\n\nIt wraps."}"#;
        assert_eq!(says(prompt).as_deref(), Some("Fix the total"));
        let done = r##"{"last_assistant_message":"---\n## **Fixed** `total`.\nMore."}"##;
        assert_eq!(says(done).as_deref(), Some("Fixed total."));
        let long = format!(r#"{{"prompt":"{}"}}"#, "é".repeat(300));
        let said = says(&long).unwrap();
        assert!(said.ends_with('…') && said.chars().count() == proto::LINE_MOST + 1);
    }
}
