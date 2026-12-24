//! The agent's view of its run: the tools `run`, `runs`, `viewing`,
//! `terminal` and `page`, answered from what the window draws. They only read: the agent
//! clicks and types in its own page (`agent_browser`), and in a page the
//! user hands it (`handed_page`).

use super::*;
use futures::future::{Either, select};
use proto::ToolContent;
use serde_json::Value;
use std::time::Duration;

/// The lines `terminal` reads when not asked for a number, and the most it
/// reads.
const TERMINAL_LINES: usize = 200;
const TERMINAL_MOST: usize = 10_000;
/// How long `page` waits for a page to answer.
const PAGE_WAIT: Duration = Duration::from_secs(15);
/// What `page` evaluates in the page: its URL, title and visible text.
pub(super) const PAGE_SCRIPT: &str =
    "JSON.stringify([location.href, document.title, document.body ? document.body.innerText : ''])";

impl Root {
    /// Runs an agent's tool and answers it: the run's tools here, the
    /// browser's in `agent_browser`, `start_run` in `start_run`, and `runs`
    /// and `close_run` in `close_run`.
    pub(super) fn tool_call(
        &mut self,
        host: Entity<Host>,
        call: &ToolCall,
        cx: &mut Context<Self>,
    ) {
        match call.tool.as_str() {
            "start_run" => return self.start_run_for_agent(host, call, cx),
            "close_run" => return self.close_run_for_agent(host, call, cx),
            _ => {}
        }
        if !matches!(
            call.tool.as_str(),
            "run" | "runs" | "viewing" | "terminal" | "page"
        ) {
            return self.browser_call(host, call, cx);
        }
        let Some((w, r)) = self.run_of(&call.session) else {
            let error = "This agent's run isn't open in Ridgerunner.".to_string();
            return host.read(cx).answer_tool(call.call, Err(error));
        };
        let arguments: Value = serde_json::from_str(&call.arguments).unwrap_or_default();
        let text = |t: String| Ok(vec![ToolContent::Text(t)]);
        let result = match call.tool.as_str() {
            "run" => text(self.describe_run(w, r, cx)),
            "runs" => text(self.describe_runs(w, r, cx)),
            "viewing" => text(self.describe_viewing(w, r, cx)),
            "terminal" => self.read_terminal(w, r, &arguments, cx).and_then(text),
            _ => return self.read_page(host, call.call, w, r, &arguments, cx),
        };
        host.read(cx).answer_tool(call.call, result);
    }

    /// The workspace and run of the agent in `session`.
    pub(super) fn run_of(&self, session: &str) -> Option<(usize, usize)> {
        self.workspaces.iter().enumerate().find_map(|(w, ws)| {
            (ws.runs.iter().position(|r| r.agent.session == session)).map(|r| (w, r))
        })
    }

    /// Whether the user can see the run, and if not, where they are.
    fn where_user_is(&self, w: usize, r: usize) -> Result<(), String> {
        if self.on_screen(w, r) {
            return match self.in_front {
                true => Ok(()),
                false => Err("Your run is shown, but Ridgerunner's window isn't in front.".into()),
            };
        }
        let away = if self.overview {
            "the overview".to_string()
        } else if self.active != w {
            match self.workspaces.get(self.active) {
                Some(ws) => format!("the workspace {}", ws.name),
                None => "another workspace".to_string(),
            }
        } else {
            match self.workspaces[w].run() {
                Some(run) => format!("another run of this workspace, in {}", run.path),
                None => "another run of this workspace".to_string(),
            }
        };
        Err(format!(
            "Your run isn't on the user's screen: they're in {away}."
        ))
    }

    fn describe_run(&self, w: usize, r: usize, cx: &App) -> String {
        let ws = &self.workspaces[w];
        let run = &ws.runs[r];
        let host = ws.host.read(cx);
        let mut out = format!(
            "Your run is in the workspace {}, on {}, and works in {}.",
            ws.name, host.target, run.path
        );
        match host.branch(&run.path) {
            Some(branch) => out.push_str(&format!("\nBranch: {branch}")),
            None => out.push_str("\nBranch: none checked out, or not known yet"),
        }
        if let Some(stack) = host.stack(&run.path) {
            let branches: Vec<String> = (stack.branches.iter().enumerate())
                .map(|(i, b)| match i == stack.at {
                    true => format!("{b} (checked out)"),
                    false => b.clone(),
                })
                .collect();
            out.push_str(&format!(
                "\nStack, from its trunk up: {} ← {}",
                stack.trunk,
                branches.join(" ← ")
            ));
            if stack.needs_rebase {
                out.push_str(&format!(
                    "\nThe branch checked out needs rebasing on {}.",
                    stack.below()
                ));
            }
        }
        match stack::shown_pull_request(ws, &run.path, cx) {
            Some(pr) => {
                let (passed, failed, pending) = pr.checks;
                let state = match (pr.state.as_str(), pr.draft) {
                    ("OPEN", true) => "open, a draft".to_string(),
                    (state, _) => state.to_lowercase(),
                };
                let review = match pr.review.as_deref() {
                    Some("APPROVED") => "approved",
                    Some("CHANGES_REQUESTED") => "changes requested",
                    Some("REVIEW_REQUIRED") => "review required",
                    Some(_) | None => "none asked for",
                };
                out.push_str(&format!(
                    "\nPull request #{} \"{}\", into {}: {state}; review: {review}; \
                     checks: {passed} passed, {failed} failed, {pending} running or waiting. {}",
                    pr.number, pr.title, pr.base, pr.url
                ));
            }
            None => out.push_str("\nPull request: none known for this branch"),
        }
        out.push('\n');
        out.push_str(&match self.where_user_is(w, r) {
            Ok(()) => "Your run is on the user's screen.".to_string(),
            Err(away) => away,
        });
        out.push_str("\nIts tabs, by the number the other tools take:");
        let shown = |i: usize| match run.showing_changes {
            true => i == 0,
            false => i == run.active_tab + 1,
        };
        let mark = |i: usize| if shown(i) { " (shown)" } else { "" };
        out.push_str(&format!("\n  0  the files tab{}", mark(0)));
        for (i, tab) in run.tabs.iter().enumerate() {
            let title = tab.title(cx);
            let what = match tab {
                Tab::Terminal(_) => format!("terminal \"{title}\""),
                Tab::File { path, .. } => format!("file {path}"),
                Tab::Scratch { .. } => format!("scratchpad \"{title}\", in no file yet"),
                Tab::Page { url, view, .. } => {
                    let url = view.as_ref().map_or(url.as_str(), |v| v.read(cx).url());
                    match view {
                        Some(v) if v.read(cx).agent_may_use() => format!(
                            "page \"{title}\", {url}, handed to you: the browser tools \
                             take its number as `tab`"
                        ),
                        Some(_) => format!("page \"{title}\", {url}"),
                        None => format!("page {url}, not loaded since a restart"),
                    }
                }
                Tab::Agent { view: Some(v), .. } => {
                    format!("your own page \"{title}\", {}", v.read(cx).url())
                }
                Tab::Agent { url, .. } => format!(
                    "your own page {url}, not loaded since a restart: the browser tools load it"
                ),
            };
            out.push_str(&format!("\n  {}  {what}{}", i + 1, mark(i + 1)));
        }
        out
    }

    fn describe_viewing(&self, w: usize, r: usize, cx: &App) -> String {
        let run = &self.workspaces[w].runs[r];
        let mut out = match self.where_user_is(w, r) {
            Ok(()) => String::new(),
            Err(away) => format!("{away} Your run, when they look again, shows:\n"),
        };
        if self.agent_open && self.agent_wide {
            out.push_str(
                "You fill the run, its tabs hidden: the user is looking at your conversation. \
                 Behind you is:\n",
            );
        }
        if run.showing_changes {
            out.push_str(&run.changes.read(cx).viewing(cx));
            return out;
        }
        let Some(tab) = run.tabs.get(run.active_tab) else {
            out.push_str("No tab.");
            return out;
        };
        let number = run.active_tab + 1;
        out.push_str(&match tab {
            Tab::Terminal(t) => {
                let view = t.view.read(cx);
                let mut s = format!("Tab {number}, the terminal \"{}\"", tab.title(cx));
                match view.selection_text() {
                    Some(selected) => s.push_str(&format!(", with this selected:\n{selected}")),
                    None => s.push_str(", with nothing selected. `terminal` reads it."),
                }
                s
            }
            Tab::File { view: Some(v), .. } => format!("Tab {number}, {}", v.read(cx).viewing(cx)),
            Tab::File { path, .. } => format!("Tab {number}, the file {path}"),
            Tab::Scratch { view: Some(v), .. } => {
                format!("Tab {number}, {}", v.read(cx).viewing(cx))
            }
            Tab::Scratch { .. } => format!("Tab {number}, a scratchpad, in no file yet"),
            Tab::Page { url, view, .. } => {
                let url = view.as_ref().map_or(url.as_str(), |v| v.read(cx).url());
                format!(
                    "Tab {number}, the page \"{}\", {url}. `page` reads it.",
                    tab.title(cx)
                )
            }
            Tab::Agent { view, url, .. } => format!(
                "Tab {number}, your own page \"{}\", {}",
                tab.title(cx),
                view.as_ref().map_or(url.as_str(), |v| v.read(cx).url())
            ),
        });
        out
    }

    fn read_terminal(
        &self,
        w: usize,
        r: usize,
        arguments: &Value,
        cx: &App,
    ) -> Result<String, String> {
        let run = &self.workspaces[w].runs[r];
        let tab = tab_number(arguments, run)?;
        let Tab::Terminal(t) = &run.tabs[tab - 1] else {
            return Err(format!("Tab {tab} isn't a terminal: `run` lists the tabs."));
        };
        let lines = (arguments["lines"].as_u64())
            .map_or(TERMINAL_LINES, |n| (n as usize).clamp(1, TERMINAL_MOST));
        let text = t.view.read(cx).text(lines);
        Ok(match text.is_empty() {
            true => format!("The terminal \"{}\" is empty.", run.tabs[tab - 1].title(cx)),
            false => format!(
                "The terminal \"{}\", its last {} lines at most:\n{text}",
                run.tabs[tab - 1].title(cx),
                lines
            ),
        })
    }

    /// Reads a page tab's text, through the page itself, and answers.
    fn read_page(
        &mut self,
        host: Entity<Host>,
        call: u64,
        w: usize,
        r: usize,
        arguments: &Value,
        cx: &mut Context<Self>,
    ) {
        let run = &self.workspaces[w].runs[r];
        let view = match tab_number(arguments, run) {
            Err(e) => Err(e),
            Ok(tab) => match &run.tabs[tab - 1] {
                Tab::Page { view: Some(v), .. } | Tab::Agent { view: Some(v), .. } => Ok(v.clone()),
                Tab::Page { url, .. } | Tab::Agent { url, .. } => Err(format!(
                    "Tab {tab} hasn't loaded since Ridgerunner restarted, \
                     and isn't loaded for you: it's {url}"
                )),
                _ => Err(format!("Tab {tab} isn't a page: `run` lists the tabs.")),
            },
        };
        let view = match view {
            Ok(view) => view,
            Err(e) => return host.read(cx).answer_tool(call, Err(e)),
        };
        let answer = view.update(cx, |page, _| page.evaluate(PAGE_SCRIPT));
        let timer = Box::pin(cx.background_executor().timer(PAGE_WAIT));
        cx.spawn(async move |_, cx| {
            let result = match select(answer, timer).await {
                Either::Left((Ok(Ok(json)), _)) => page_text(&json),
                Either::Left((Ok(Err(what)), _)) => Err(format!("The page gave {what}.")),
                Either::Left((Err(_), _)) => Err("The page's browser ended.".into()),
                Either::Right(_) => Err("The page didn't answer: it may still be loading.".into()),
            };
            let result = result.map(|t| vec![ToolContent::Text(t)]);
            host.read_with(cx, |host, _| host.answer_tool(call, result));
        })
        .detach();
    }
}

/// The tab a tool's `tab` names, by its number in `run`'s list, past the
/// files tab: from 1.
pub(super) fn tab_number(arguments: &Value, run: &Run) -> Result<usize, String> {
    let tab =
        (arguments["tab"].as_u64()).ok_or("`tab` is missing: `run` lists the tabs.")? as usize;
    match tab {
        0 => Err("Tab 0 is the files tab: `viewing` describes it.".into()),
        tab if tab > run.tabs.len() => Err(format!(
            "There's no tab {tab}: the run has {} after the files tab.",
            run.tabs.len()
        )),
        tab => Ok(tab),
    }
}

/// The URL, title and text `PAGE_SCRIPT` gave, as the agent reads them.
pub(super) fn page_text(json: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("The page's answer: {e}"))?;
    let (url, title, body) = (
        v[0].as_str().unwrap_or_default(),
        v[1].as_str().unwrap_or_default(),
        v[2].as_str().unwrap_or_default(),
    );
    let mut text: String = body.chars().take(agent_browser::READ_CHARS).collect();
    if text.len() < body.len() {
        text.push_str("\n\n[cut short]");
    }
    Ok(format!("{title}\n{url}\n\n{text}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_reads_as_its_title_url_and_text() {
        let json = r#"["https://a.test/", "A", "Hello"]"#;
        assert_eq!(page_text(json).unwrap(), "A\nhttps://a.test/\n\nHello");
        assert!(page_text("not json").is_err());
    }
}
