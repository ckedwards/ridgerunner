//! The app's tools, as an MCP server over stdio: what `ridged mcp` would
//! serve to an open harness whose own file and shell tools are switched off,
//! so the agent works through the app.
//!
//! ```text
//! native-agent-spike tools --root <dir> [--review approve|reject]
//!     [--diagnostics "<command with {file}>"] [--log <file>]
//! ```
//!
//! - `edit_file` and `write_file` compute the diff and put it up for review
//!   before writing: here a line in `--log` and the `--review` answer; in the
//!   app, the diff view and its buttons. Once written, the file's diagnostics
//!   go back with the result: here from `--diagnostics`, a stand-in for the
//!   language server `ridged` would keep for the worktree.
//! - `shell` runs a command in the worktree: in the app, in a terminal the
//!   user can see.
//! - `todo_write` replaces the plan, which the app would draw as a checklist.
//! - Results carry `_meta.tool_locations`, which goose turns into the ACP tool
//!   call's `locations`.

use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Server {
    root: PathBuf,
    approve: bool,
    diagnostics: Option<String>,
    log: Option<std::fs::File>,
}

pub fn main(args: Vec<String>) {
    let mut s = Server {
        root: std::env::current_dir().unwrap(),
        approve: true,
        diagnostics: None,
        log: None,
    };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let v = it.next().unwrap_or_default();
        match a.as_str() {
            "--root" => s.root = PathBuf::from(v),
            "--review" => s.approve = v != "reject",
            "--diagnostics" => s.diagnostics = Some(v),
            "--log" => {
                s.log = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(v)
                    .ok()
            }
            _ => {}
        }
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = msg.get("id").cloned() else {
            continue; // a notification
        };
        let method = msg["method"].as_str().unwrap_or_default();
        let result = match method {
            "initialize" => json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "ridgerunner", "version": "0.0.0"},
                "instructions": "These are your only tools for files and commands. Edits are reviewed by the user before they are written, and come back with the file's diagnostics. Keep the plan current with todo_write."
            }),
            "tools/list" => json!({"tools": tool_list()}),
            "tools/call" => s.call(&msg["params"]),
            "ping" => json!({}),
            _ => {
                let err = json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": format!("no method {method}")}});
                let _ = writeln!(out, "{err}");
                let _ = out.flush();
                continue;
            }
        };
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
    }
}

fn tool_list() -> Value {
    json!([
        {
            "name": "read_file",
            "description": "Read a text file of the worktree, with line numbers.",
            "inputSchema": {"type": "object", "required": ["path"], "properties": {
                "path": {"type": "string", "description": "Path relative to the worktree, or absolute"},
                "offset": {"type": "integer", "description": "First line, from 1"},
                "limit": {"type": "integer", "description": "How many lines"}
            }},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "edit_file",
            "description": "Replace one exact, unique occurrence of old_string with new_string in a file. The user reviews the diff before it is written; the result gives the file's diagnostics after the edit.",
            "inputSchema": {"type": "object", "required": ["path", "old_string", "new_string"], "properties": {
                "path": {"type": "string"},
                "old_string": {"type": "string", "description": "Text to replace, matching exactly once"},
                "new_string": {"type": "string"}
            }}
        },
        {
            "name": "write_file",
            "description": "Create a file, or replace a whole file. Reviewed by the user like edit_file.",
            "inputSchema": {"type": "object", "required": ["path", "content"], "properties": {
                "path": {"type": "string"}, "content": {"type": "string"}
            }}
        },
        {
            "name": "shell",
            "description": "Run a shell command in the worktree, in a terminal the user can see. Returns its output and exit status.",
            "inputSchema": {"type": "object", "required": ["command"], "properties": {
                "command": {"type": "string"}
            }}
        },
        {
            "name": "todo_write",
            "description": "Replace the plan: the whole list of steps, each pending, in_progress or completed.",
            "inputSchema": {"type": "object", "required": ["items"], "properties": {
                "items": {"type": "array", "items": {"type": "object", "required": ["content", "status"], "properties": {
                    "content": {"type": "string"},
                    "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]}
                }}}
            }},
            "annotations": {"readOnlyHint": true}
        }
    ])
}

impl Server {
    fn path(&self, p: &str) -> PathBuf {
        let p = Path::new(p);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.root.join(p)
        }
    }

    fn log(&mut self, v: Value) {
        if let Some(f) = self.log.as_mut() {
            let _ = writeln!(f, "{v}");
        }
    }

    fn call(&mut self, params: &Value) -> Value {
        let a = &params["arguments"];
        let s = |k: &str| a[k].as_str().unwrap_or_default().to_string();
        match params["name"].as_str().unwrap_or_default() {
            "read_file" => {
                let path = self.path(&s("path"));
                match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        let from = a["offset"].as_u64().unwrap_or(1).max(1) as usize;
                        let limit = a["limit"].as_u64().unwrap_or(2000) as usize;
                        let body: String = text
                            .lines()
                            .enumerate()
                            .skip(from - 1)
                            .take(limit)
                            .map(|(i, l)| format!("{:>5}\t{l}\n", i + 1))
                            .collect();
                        ok(body, &path, from)
                    }
                    Err(e) => err(format!("{}: {e}", path.display())),
                }
            }
            "edit_file" => {
                let path = self.path(&s("path"));
                let Ok(old) = std::fs::read_to_string(&path) else {
                    return err(format!("{} doesn't read", path.display()));
                };
                let (from, to) = (s("old_string"), s("new_string"));
                match old.matches(&from).count() {
                    1 => self.review_and_write(&path, Some(&old), &old.replacen(&from, &to, 1)),
                    0 => err("old_string isn't in the file".into()),
                    n => err(format!(
                        "old_string is in the file {n} times: give more context"
                    )),
                }
            }
            "write_file" => {
                let path = self.path(&s("path"));
                let old = std::fs::read_to_string(&path).ok();
                self.review_and_write(&path, old.as_deref(), &s("content"))
            }
            "shell" => {
                let command = s("command");
                self.log(json!({"tool": "shell", "command": command}));
                match Command::new("sh")
                    .arg("-c")
                    .arg(&command)
                    .current_dir(&self.root)
                    .output()
                {
                    Ok(o) => {
                        let mut text = String::from_utf8_lossy(&o.stdout).to_string();
                        text.push_str(&String::from_utf8_lossy(&o.stderr));
                        if text.len() > 30_000 {
                            text.truncate(30_000);
                            text.push_str("\n[cut at 30,000 bytes]");
                        }
                        let status = o.status.code().unwrap_or(-1);
                        json!({"content": [{"type": "text",
                            "text": format!("{text}\n[exit status {status}]")}],
                            "isError": status != 0})
                    }
                    Err(e) => err(e.to_string()),
                }
            }
            "todo_write" => {
                self.log(json!({"tool": "todo_write", "items": a["items"]}));
                let n = a["items"].as_array().map_or(0, |v| v.len());
                json!({"content": [{"type": "text", "text": format!("Plan updated: {n} steps.")}],
                       "structuredContent": {"items": a["items"]}})
            }
            other => err(format!("no tool {other}")),
        }
    }

    /// Puts the change up for review, writes it if approved, and answers
    /// with the diff and the file's diagnostics.
    fn review_and_write(&mut self, path: &Path, old: Option<&str>, new: &str) -> Value {
        let name = path.strip_prefix(&self.root).unwrap_or(path).display();
        let diff = similar::TextDiff::from_lines(old.unwrap_or(""), new)
            .unified_diff()
            .context_radius(3)
            .header(&format!("a/{name}"), &format!("b/{name}"))
            .to_string();
        let first = first_changed_line(old.unwrap_or(""), new);
        let approved = self.approve;
        self.log(json!({"tool": "review", "path": path, "diff": diff, "approved": approved}));
        if !approved {
            return err(format!(
                "The user rejected this change to {name}. Ask what they want instead."
            ));
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(path, new) {
            return err(format!("{}: {e}", path.display()));
        }
        let diagnostics = self.diagnostics(path);
        self.log(json!({"tool": "diagnostics", "path": path, "text": diagnostics}));
        let text = format!(
            "Written after review.\n\n{diff}\nDiagnostics after the edit: {}",
            if diagnostics.is_empty() {
                "none".to_string()
            } else {
                diagnostics.clone()
            }
        );
        let mut r = ok(text, path, first);
        r["structuredContent"] = json!({"path": path, "diff": diff, "diagnostics": diagnostics});
        r
    }

    fn diagnostics(&self, path: &Path) -> String {
        let Some(cmd) = &self.diagnostics else {
            return String::new();
        };
        let cmd = cmd.replace("{file}", &path.display().to_string());
        match Command::new("sh")
            .arg("-c")
            .arg(&cmd)
            .current_dir(&self.root)
            .output()
        {
            Ok(o) => {
                let mut t = String::from_utf8_lossy(&o.stdout).to_string();
                t.push_str(&String::from_utf8_lossy(&o.stderr));
                t.trim().to_string()
            }
            Err(e) => format!("diagnostics didn't run: {e}"),
        }
    }
}

fn first_changed_line(old: &str, new: &str) -> usize {
    old.lines()
        .zip(new.lines())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| old.lines().count().min(new.lines().count()))
        + 1
}

fn ok(text: String, path: &Path, line: usize) -> Value {
    json!({
        "content": [{"type": "text", "text": text}],
        "_meta": {"tool_locations": [{"path": path, "line": line}]}
    })
}

fn err(text: String) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": true})
}
