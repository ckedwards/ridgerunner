//! `ridged mcp`: the agent's tools, as an MCP server over stdio: browser
//! pages of its own, a view of its run, showing the user a file or a page, and starting and
//! closing runs.
//!
//! The agent starts it in its session. Each tool call goes to the server,
//! which hands it to the app attached to the session; the app drives a page
//! in Ladybird, in a tab of the run or hidden, or reads the run as it draws it,
//! and its answer comes back the same way. So the tools work wherever the
//! agent runs, on this machine, over SSH or in a container, while the
//! browser and the run stay with the app.

use proto::{Event, Request, ToolContent, read_frame, write_frame};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// How long a tool waits for the app before giving up.
const ANSWER_WAIT: Duration = Duration::from_secs(120);
/// How long `start_run` and `close_run` wait: a devcontainer's first build
/// takes minutes, and removing a container can take a while.
const RUNS_WAIT: Duration = Duration::from_secs(15 * 60);

/// What the agent is told when it starts: what the tools are for, when to
/// look at the run, and when work goes in a run of its own ([`RUNS`], or
/// [`LOOKOUT`] in the workspace's lookout).
fn instructions(lookout: bool) -> String {
    let work = if lookout { LOOKOUT } else { RUNS };
    format!("{LOOKING}\n\n{work}\n\n{REST}")
}

/// What the tools are for, and when to look at the run.
const LOOKING: &str = "You run inside Ridgerunner, beside the user's run: \
the worktree you work in, with its tabs of files, terminals and browser pages. \
These tools let you see that run as the user does, and open browser pages of your own to work in. \
When the user says \"this\", \"here\", \"that error\" or the like without saying what, \
they most likely mean what's on their screen: look with `viewing` first, \
then `terminal` or `page` for the tab it names. \
`run` gives the run's branch, stack, pull request and tabs. \
Look only when it helps with what the user asked. \
When they ask to open or see something (\"open that file\", \"show me the plan\", \"open the docs page\"), \
or you've made something for them to look at, `show` opens the file or web page for them, in a tab of theirs. \
`open` is for you: it opens a page you work in, to test or read it.";

/// The lookout's agent's part: what it does there, and what it doesn't.
/// It may still be refused, or let through once the user has unlocked it,
/// so it says who decides.
const LOOKOUT: &str = "You run in the workspace's lookout: the repository's main checkout, on its default branch. \
You read, diagnose, answer, and start runs: `start_run` makes a worktree on a branch of its own \
with an agent in it, and that agent makes the change. \
This checkout's own files aren't edited here, nothing is committed here, and it stays on its branch, \
unless the user unlocks it: only they can, and only then do you work in it. \
The rest is yours to use: run commands, go into other folders, \
clone a repository somewhere temporary and try things there. \
For any change to this repository the user asks for, read enough to write the new run's prompt well, \
then call `start_run`; \"here\", \"now\" or \"fix this\" say what and how soon, not where. \
Each line of work, what would make its own branch and pull request, gets a run of its own, \
so the user can try, review and land each one apart; the next pull request of a stack belongs to the run that has the stack.";

/// When work goes in a run of its own, for the agent of any other run.
const RUNS: &str = "Each line of work gets a run of its own, so the user can try, review and land each one apart. \
Work that would make its own branch and pull request is a new line of work: a follow-up, \
a bug beside the one you're fixing, a fix a pasted report proposes, a change asked for after the current one. \
Read and diagnose it in your run, to write the new run's prompt well; then `start_run` is your first change for it, \
and the new run makes the edits. \
Words such as \"here\", \"now\", \"in this repo\" or \"fix this\" say what to work on and how soon, \
never which run: only work that continues your run's own branch stays in it. \
A stack is the exception: one run holds the whole stack, its worktree walking the stack's branches. \
The next pull request in your stack stays in your run, on a branch made from your current one. \
If `gh stack` is installed, add the branch to the stack when you create it, before committing or pushing \
(`gh stack add`, or `gh stack init` with both branches if there's no stack yet); \
if not, make it with git and give its pull request your current branch as its base. \
After rebasing a stack, run the project's checks on its top branch before you push: \
a rebase without conflicts can still break the build. \
`gh stack push` and `gh stack submit` overwrite the remote's branches: fetch first, \
and bring in commits someone added there, not old versions of your own. \
`submit` can title new pull requests after their branches, and turns off auto-merge: \
fix the titles, and put auto-merge back only where it was on, or tell the user. \
Work that doesn't depend on your branch or stack gets `start_run`, \
even when another agent's message asks for it in your run. \
When the user may truly mean your run, ask. \
Reach other worktrees with `git -C <path>` and absolute paths, even for one command: \
a `cd` can move your run there, as Claude Code's `CwdChanged` hook does.";

/// Closing runs, and the browser.
const REST: &str = "`runs` lists your workspace's runs; once a run's work is merged and the user agrees it's done, \
`close_run` closes it, and can remove its worktree and delete its branch. \
The browser tools work in the pages you open with `open`, in a profile of your own with none of the user's sign-ins, \
and in a page of the user's they handed to you (`run` marks both): there you act with their sign-ins, so do only what they asked. \
Name the page by its number, and close the pages you opened with `close_tab` once you're done with them, \
unless the user would want to look.";

/// The tools, as MCP lists them.
fn tools() -> Value {
    let selector = json!({
        "type": "string",
        "description": "A CSS selector for the element, such as `#submit` or `form input[name=q]`."
    });
    let tab = json!({
        "type": "integer",
        "description": "The tab's number, as `run` lists the run's tabs. It stays the tab's own as others close and move."
    });
    let page = json!({
        "type": "integer",
        "description": "The page, by the number `open` gave it, or that `run` lists: one you opened, or one of the user's that they handed to you."
    });
    json!([
        {
            "name": "run",
            "description": "Describes your run in Ridgerunner: its folder, branch, place in its stack, pull request with its review and checks, and its tabs, each with a number that stays its own, with the one the user has shown and whether the run is on their screen.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "viewing",
            "description": "What the user is looking at in your run: a file, or its diff and what against, with the lines on screen and the selection and its text; or a terminal's title and selection; or a browser page's title and URL. Look here first when the user says \"this\" or \"here\" without saying what.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "terminal",
            "description": "Reads a terminal tab of your run, such as a shell running a dev server or tests: its screen and scrollback as plain text, the last 200 lines unless `lines` asks for more.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tab": tab,
                    "lines": {"type": "integer", "description": "How many of its last lines to read: 200 if not given."}
                },
                "required": ["tab"]
            }
        },
        {
            "name": "page",
            "description": "Reads a browser tab of your run, such as its pull request on GitHub: its URL, title and visible text. The user's pages are signed in as them: a web page you opened for them with `show` can't be read until they hand it to you, and the browser tools work only in your own pages, and in one they handed to you.",
            "inputSchema": {
                "type": "object",
                "properties": {"tab": tab},
                "required": ["tab"]
            }
        },
        {
            "name": "show",
            "description": "Shows the user a file or a web page in your run: use it when they ask to open or see something, such as \"open that file here\", \"show me the plan\" or \"open the pull request\", and for what you made for them to look at. Give `path` or `url`. A file of your run's worktree opens in the run's Files, any other on the same machine in a tab of its own on the run's Bench: text in an editor, markdown rendered, images as pictures, PDFs as documents, and an HTML page outside the worktree in a page tab. A web page opens in a page tab with the user's sign-ins, and a pull request of the run's stack in the run's Pull request view, with them too; it's theirs, so you can't read it or act in it unless they hand it to you. The run shows it, without taking the user's screen from another run or their keys from what they're typing in. The answer says what a file is shown as: a type with no view of its own, such as a 3D model's source, shows as its text. A file that can't be shown, such as a binary one, isn't opened, and the answer says why: tell the user, or offer something it could be turned into. It doesn't give you the file's text. For a page to work in yourself, `open`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "The file's path: from your run's worktree, such as `src/main.rs`, a full one, or one from `~`, such as `~/notes/plan.md`."},
                    "url": {"type": "string", "description": "A web page's full address, such as `https://example.com/docs`, in place of `path`."},
                    "line": {"type": "integer", "description": "The line to show a file at, from 1. Rendered markdown, pictures, PDFs and pages open without it."},
                    "column": {"type": "integer", "description": "With `line`: the column, from 1."}
                }
            }
        },
        {
            "name": "runs",
            "description": "Lists the runs of your workspace in Ridgerunner, yours among them: each one's folder, its name in the run strip (the branch it started on, kept as its branch changes, or a name the user gave it), its branch now, whether it's a worktree or the workspace's checkout, what its agent is doing, and its pull request when known; and whether the user's settings let you start and close runs.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "start_run",
            "description": "Starts another run in your workspace, for a line of work of its own, with its own agent, which begins with `prompt`. Ridgerunner opens that prompt with a line of its own, naming your run as the one that started it, not the user, and giving `why`, so the new agent and the user reading its terminal know where the run came from. It works in a new worktree on a new branch (`branch`, from `from`), in a new worktree on a branch that exists (`existing_branch`, a local branch or a remote's such as `origin/fix`, which gets a local branch tracking it), or in a worktree that exists and no run has open (`worktree`): give one of the three. A branch that exists and is in a stack on GitHub brings the whole stack, which the new run can move along: for a stacked pull request, give its branch as `existing_branch` (`gh pr view <number> --json headRefName` names it). The run appears in the workspace's run strip without taking the user's screen. The new agent has none of your conversation, so the prompt has to stand alone: what to do, where, and what you found; who started the run is Ridgerunner's line, not yours to write. Answers once the run has started, with its branch and folder. The run is named after the branch it starts on, and keeps that name as its branch changes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "branch": {"type": "string", "description": "A new branch's name, such as `fix/parser-crash`."},
                    "from": {"type": "string", "description": "With `branch`: the branch to start it from, your run's branch if not given. The default branch is the remote's copy, fetched as the run starts."},
                    "existing_branch": {"type": "string", "description": "A branch that exists and is in no worktree: a local one, or a remote's as fetched, such as `origin/fix`."},
                    "worktree": {"type": "string", "description": "The full path of a worktree of your workspace's repository that no run has open, as `git worktree list` gives it."},
                    "prompt": {"type": "string", "description": "The new run's agent's first message, after Ridgerunner's line saying who started the run and why."},
                    "why": {"type": "string", "description": "One sentence on what you were doing and why this work goes in a run of its own, such as what the user asked for or what you found."}
                },
                "required": ["prompt", "why"]
            }
        },
        {
            "name": "close_run",
            "description": "Closes a run of your workspace, yours if `run` isn't given: its agent and terminals end, and its container if no other run shares it. With `remove_worktree`, its worktree's folder is removed too; with `delete_branch` as well, its local branch is deleted after, and so is every other branch of its stack that's merged, or has no commits of its own, and is checked out nowhere else; one of those that isn't merged is kept, and the answer says so. Use it once the run's work is merged and the user has agreed it's done. Unless `force`, nothing is closed when the worktree has uncommitted changes, the user has unsaved edits in the run, or the run's own branch isn't merged (into the trunk, or by a merged pull request) and has commits of its own: the answer says which, to ask the user about. `force` never deletes the stack's other branches unless they're merged. A deleted branch's last commit is in the answer, to make it again. Closing your own run ends your session: the answer comes first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "run": {"type": "string", "description": "The run's folder, name or branch, as `runs` lists them: your own run if not given."},
                    "remove_worktree": {"type": "boolean", "description": "Remove the run's worktree, its folder. Not for a run in the workspace's checkout."},
                    "delete_branch": {"type": "boolean", "description": "Delete the run's local branch once its worktree is removed, and its stack's other branches that are merged: needs `remove_worktree`."},
                    "force": {"type": "boolean", "description": "Go ahead though uncommitted changes, unsaved edits or an unmerged branch would be lost. Only when the user said so."}
                }
            }
        },
        {
            "name": "open",
            "description": "Opens a page for you to work in, such as one you're building or testing (`show` is for a page the user wants to see), waits for it to load, and gives its number, which the other browser tools take. It's a new tab of your run, at the end of the row, which the user can see and select but isn't shown to them; or with `hidden`, a page with no tab. One of yours at that address already is loaded again instead. With `tab`, the address loads in that page. The browser runs on the user's machine with the app, not where you run. Your pages share a profile of their own, with none of the user's sign-ins: what you sign in to there lasts until your last page closes. They start muted. A page is told it's hidden once you've made no call in it for 30 seconds while its tab isn't shown, as a background tab is: `visibilityState` is \"hidden\", timers slow and animation frames stop. Your next call in it wakes it first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": {"type": "string", "description": "The page's full address, such as `http://localhost:3000/` or `file:///srv/page.html`."},
                    "hidden": {"type": "boolean", "description": "Open it with no tab, for what the user has no need to see, such as a screenshot to check your own work. It's laid out at 1280 × 800 until `size` changes that, and closes once you've left it for 30 minutes."},
                    "tab": page
                },
                "required": ["url"]
            }
        },
        {
            "name": "close_tab",
            "description": "Closes a page you opened with `open`, its tab or hidden. Never one of the user's. With your last page, your sign-ins and storage go, so the next starts afresh.",
            "inputSchema": {
                "type": "object",
                "properties": {"tab": page},
                "required": ["tab"]
            }
        },
        {
            "name": "read",
            "description": "Reads a page you may use: its URL, title and visible text, or the text of one element.",
            "inputSchema": {
                "type": "object",
                "properties": {"tab": page, "selector": selector},
                "required": ["tab"]
            }
        },
        {
            "name": "screenshot",
            "description": "Takes a screenshot of a page you may use, as the user would see it.",
            "inputSchema": {
                "type": "object",
                "properties": {"tab": page},
                "required": ["tab"]
            }
        },
        {
            "name": "click",
            "description": "Clicks an element of a page you may use, scrolled into view, at its middle. An element that isn't visible, or that another covers, isn't clicked, and the answer says what covers it. To choose from a list (`<select>`), click its option. The answer says where the page is after, and any page it opened, by its number.",
            "inputSchema": {
                "type": "object",
                "properties": {"tab": page, "selector": selector},
                "required": ["tab", "selector"]
            }
        },
        {
            "name": "type",
            "description": "Types text into an element of a page you may use, such as a field, after clicking it; with `submit`, presses Enter after.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tab": page,
                    "selector": selector,
                    "text": {"type": "string"},
                    "submit": {"type": "boolean"}
                },
                "required": ["tab", "selector", "text"]
            }
        },
        {
            "name": "size",
            "description": "Sets the size of a page you may use, as the size button on the page's bar does: lays the page out at `width` × `height` CSS pixels, such as 390 × 844 for a phone, 820 × 1180 for a tablet, 1280 × 800 for a laptop or 1920 × 1080 for a desktop, drawn smaller in its tab when it doesn't fit; or with `fit`, back to fitting its tab. Only the size changes: the user agent and touch input stay a desktop browser's. The user sees the size on the page's bar, and can change it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tab": page,
                    "width": {"type": "integer", "description": "In CSS pixels, from 200 to 4096."},
                    "height": {"type": "integer", "description": "In CSS pixels, from 200 to 4096."},
                    "fit": {"type": "boolean", "description": "Fit the tab again, in place of a size."}
                },
                "required": ["tab"]
            }
        },
        {
            "name": "console",
            "description": "Reads what a page you may use logged to its console, and its errors, since the last time you read it: while it loaded, too, and in one handed to you, before it was, as far back as the browser keeps it.",
            "inputSchema": {
                "type": "object",
                "properties": {"tab": page},
                "required": ["tab"]
            }
        }
    ])
}

pub fn serve(build: &str) {
    let session = std::env::var("RIDGE_SESSION").ok();
    let uid = unsafe { libc::getuid() };
    let socket = PathBuf::from(format!("/tmp/ridgerunner-{uid}/ridged-{build}.sock"));
    let stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = message.get("id").cloned() else {
            continue; // A notification: nothing to answer.
        };
        let reply = match answer(&message, session.as_deref(), &socket) {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, text)) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}})
            }
        };
        if writeln!(stdout, "{reply}")
            .and_then(|_| stdout.flush())
            .is_err()
        {
            break;
        }
    }
}

fn answer(
    message: &Value,
    session: Option<&str>,
    socket: &std::path::Path,
) -> Result<Value, (i64, String)> {
    let params = &message["params"];
    match message["method"].as_str().unwrap_or_default() {
        "initialize" => Ok(json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "ridgerunner", "version": env!("CARGO_PKG_VERSION")},
            "instructions": instructions(
                session.is_some_and(|s| crate::lookout_of(socket, s).is_some())
            )
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let tool = params["name"].as_str().unwrap_or_default().to_string();
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match call(session, socket, tool, arguments.to_string()) {
                Ok(content) => {
                    json!({"content": content.iter().map(content_json).collect::<Vec<_>>()})
                }
                Err(text) => json!({"content": [{"type": "text", "text": text}], "isError": true}),
            })
        }
        method => Err((-32601, format!("no method {method}"))),
    }
}

fn content_json(content: &ToolContent) -> Value {
    match content {
        ToolContent::Text(text) => json!({"type": "text", "text": text}),
        ToolContent::Png(data) => json!({"type": "image", "data": data, "mimeType": "image/png"}),
    }
}

/// Asks the app, through the server, to run `tool`.
fn call(
    session: Option<&str>,
    socket: &std::path::Path,
    tool: String,
    arguments: String,
) -> Result<Vec<ToolContent>, String> {
    let session = session.ok_or("RIDGE_SESSION isn't set: start the agent from Ridgerunner")?;
    let mut stream = UnixStream::connect(socket)
        .map_err(|e| format!("Ridgerunner's server isn't running here: {e}"))?;
    let wait = match tool.as_str() {
        "start_run" | "close_run" => RUNS_WAIT,
        _ => ANSWER_WAIT,
    };
    let _ = stream.set_read_timeout(Some(wait));
    let request = Request::ToolCall {
        session: session.to_string(),
        tool,
        arguments,
    };
    write_frame(&mut stream, &request).map_err(|e| e.to_string())?;
    loop {
        match read_frame::<Event>(&mut stream) {
            Ok(Some(Event::ToolAnswer { result })) => return result,
            Ok(Some(_)) => continue,
            Ok(None) => return Err("Ridgerunner's server closed the connection".into()),
            Err(e) => return Err(format!("No answer from Ridgerunner: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_the_handshake_and_lists_its_tools() {
        let socket = std::path::Path::new("/nonexistent");
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {}}});
        let result = answer(&init, None, socket).unwrap();
        assert_eq!(result["protocolVersion"], "2025-06-18");
        assert!(result["capabilities"]["tools"].is_object());

        let list = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
        let names: Vec<_> = answer(&list, None, socket).unwrap()["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "run",
                "viewing",
                "terminal",
                "page",
                "show",
                "runs",
                "start_run",
                "close_run",
                "open",
                "close_tab",
                "read",
                "screenshot",
                "click",
                "type",
                "size",
                "console"
            ]
        );

        // Outside a session, a call says so rather than failing the agent.
        let call = json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "read", "arguments": {}}});
        let result = answer(&call, None, socket).unwrap();
        assert_eq!(result["isError"], true);
        assert!(answer(&json!({"id": 4, "method": "nope"}), None, socket).is_err());
    }

    #[test]
    fn its_instructions_say_when_to_start_a_run() {
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {}}});
        let result = answer(&init, None, std::path::Path::new("/nonexistent")).unwrap();
        let instructions = result["instructions"].as_str().unwrap();
        for part in [
            "Each line of work gets a run of its own",
            "its own branch and pull request",
            "`start_run` is your first change",
            "never which run",
            "A stack is the exception",
            "add the branch to the stack when you create it, before committing or pushing",
            "`gh stack add`, or `gh stack init` with both branches",
            "if not, make it with git",
            "run the project's checks on its top branch before you push",
            "bring in commits someone added there, not old versions of your own",
            "put auto-merge back only where it was on",
            "doesn't depend on your branch or stack gets `start_run`",
            "even when another agent's message asks",
            "`git -C <path>`",
        ] {
            assert!(instructions.contains(part), "no {part:?} in {instructions}");
        }
    }

    #[test]
    fn a_lookouts_agent_is_told_what_it_does_there() {
        let (lookout, run) = (instructions(true), instructions(false));
        for part in [
            "the workspace's lookout",
            "nothing is committed here",
            "unless the user unlocks it",
            "clone a repository somewhere temporary",
            "then call `start_run`",
        ] {
            assert!(lookout.contains(part), "no {part:?} in {lookout}");
            assert!(!run.contains(part), "{part:?} in {run}");
        }
        // The tools are the same.
        for part in ["look with `viewing` first", "`close_run` closes it"] {
            assert!(lookout.contains(part) && run.contains(part), "{part:?}");
        }
    }
}
