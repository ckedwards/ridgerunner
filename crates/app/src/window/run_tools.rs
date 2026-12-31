//! The agent's view of its run: the tools `run`, `runs`, `viewing`,
//! `terminal` and `page`, answered from what the window draws, which only
//! read; and `show`, which opens a file or a page for them. The agent clicks and
//! types in pages of its own, and in one the user hands it, through the
//! browser tools (`agent_browser`, `page_tools`).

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
            "run" | "runs" | "viewing" | "terminal" | "page" | "show"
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
            "show" => return self.show_for_agent(host, call.call, w, r, &arguments, cx),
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
        match ws.pull_request(&run.path, cx) {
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
                     checks: {passed} passed, {failed} failed, {pending} running or waiting, \
                     {} cancelled. {}",
                    pr.number, pr.title, pr.base, pr.cancelled, pr.url
                ));
            }
            None => out.push_str("\nPull request: none known for this branch"),
        }
        out.push('\n');
        out.push_str(&match self.where_user_is(w, r) {
            Ok(()) => "Your run is on the user's screen.".to_string(),
            Err(away) => away,
        });
        let views: Vec<&str> = (ws.views(run, cx).iter()).map(|v| v.name()).collect();
        out.push_str(&format!(
            "\nIts views: {}. It shows {}.",
            views.join(", "),
            run.view.name()
        ));
        out.push_str(match run.tabs.is_empty() {
            true => "\nNo tabs on its Bench.",
            false => "\nThe tabs on its Bench, by the number the other tools take:",
        });
        let mark = |i: usize| match (run.view, i == run.active_tab) {
            (View::Bench, true) => " (shown)",
            _ => "",
        };
        for (i, tab) in run.tabs.iter().enumerate() {
            let title = tab.title(cx);
            let what = match tab {
                Tab::Terminal(_) => format!("terminal \"{title}\""),
                Tab::File { path, .. } => format!("file {path}"),
                Tab::Scratch { .. } => format!("scratchpad \"{title}\", in no file yet"),
                Tab::Page { .. } => page_says(tab, cx),
            };
            let number = run.tabs.number(i);
            out.push_str(&format!("\n  {number}  {what}{}", mark(i)));
        }
        if let Some(pull) = &run.pull {
            let number = pull.number;
            out.push_str(&format!(
                "\nThe page in its Pull request view, by its number:\n  {number}  {}",
                page_says(&pull.tab, cx)
            ));
        }
        let mut hidden = (self.agent_browser.hidden_of(&run.agent.session)).peekable();
        if hidden.peek().is_some() {
            out.push_str("\nYour hidden pages, with no tab, by their numbers:");
        }
        for (number, tab) in hidden {
            out.push_str(&format!("\n  {number}  {}", page_says(tab, cx)));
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
                "You fill the run, its view hidden: the user is looking at your conversation. \
                 Behind you is:\n",
            );
        }
        if let Some(side) = run.view.side() {
            out.push_str(&run.changes.read(cx).viewing(side, cx));
            return out;
        }
        let ws = &self.workspaces[w];
        let shown = match (run.view, &run.pull) {
            (View::Runs, _) => {
                out.push_str("Its Runs view: the workspace's runs, as `runs` lists them.");
                return out;
            }
            (View::PullRequest, Some(p)) if ws.shows_pull_page(run, cx) => {
                out.push_str("Its Pull request view: ");
                Some((p.number, &p.tab))
            }
            (View::PullRequest, _) => {
                out.push_str("Its Pull request view, with no pull request.");
                return out;
            }
            _ => (run.tabs.get(run.active_tab)).map(|t| (run.tabs.number(run.active_tab), t)),
        };
        let Some((number, tab)) = shown else {
            out.push_str("Its Bench, with no tab.");
            return out;
        };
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
        let (number, tab) = tab_named(arguments, run)?;
        let Tab::Terminal(t) = tab else {
            return Err(format!(
                "Tab {number} isn't a terminal: `run` lists the tabs."
            ));
        };
        let lines = (arguments["lines"].as_u64())
            .map_or(TERMINAL_LINES, |n| (n as usize).clamp(1, TERMINAL_MOST));
        let text = t.view.read(cx).text(lines);
        Ok(match text.is_empty() {
            true => format!("The terminal \"{}\" is empty.", tab.title(cx)),
            false => format!(
                "The terminal \"{}\", its last {} lines at most:\n{text}",
                tab.title(cx),
                lines
            ),
        })
    }

    /// Shows the user a file or a web page in a tab of the agent's run, as
    /// Ctrl+click on its path or address in a terminal does, and answers with
    /// where it opened and as what. A file the app can't show isn't opened:
    /// the agent hears why, where a tab would tell only the user.
    fn show_for_agent(
        &mut self,
        host: Entity<Host>,
        call: u64,
        w: usize,
        r: usize,
        arguments: &Value,
        cx: &mut Context<Self>,
    ) {
        let ws = &self.workspaces[w];
        let place = terminal_link::RunPaths {
            folder: Some(ws.runs[r].path.clone()),
            ..run_paths(ws, &ws.runs[r], cx)
        };
        let shown = match to_show(arguments, &place) {
            Ok(shown) => shown,
            Err(e) => return host.read(cx).answer_tool(call, Err(e)),
        };
        let (ws, run, files) = (ws.id, ws.runs[r].id, ws.host.clone());
        let (this, handle) = (cx.entity().downgrade(), self.handle);
        let failing = host.clone();
        let answer = move |result: Result<String, String>, cx: &App| {
            let result = result.map(|t| vec![ToolContent::Text(t)]);
            host.read(cx).answer_tool(call, result)
        };
        // Opening needs the window, which this isn't called with.
        let show = move |opening: terminal_link::Opening, named: String, cx: &mut App| {
            cx.defer(move |cx| {
                let opened = handle.update(cx, |_, window, cx| {
                    this.update(cx, |root, cx| {
                        root.open_quietly(ws, run, opening, &named, window, cx)
                    })
                });
                let result = match opened {
                    Ok(Ok(result)) => result,
                    _ => Err("Ridgerunner's window closed.".into()),
                };
                answer(result, cx)
            })
        };
        let (path, line, column) = match shown {
            ToShow::Page(url) => {
                return show(terminal_link::Opening::Page(url.clone()), url, cx);
            }
            ToShow::File { path, line, column } => (path, line, column),
        };
        let looked_for = path.clone();
        let failed = move |error: String, cx: &App| failing.read(cx).answer_tool(call, Err(error));
        // Each answer comes within an update of the run's host: what's next
        // waits for it to be over.
        let asked = files.clone();
        let then = move |found: Option<String>, cx: &mut App| {
            let Some(found) = found else {
                let error = format!("There's no file at {looked_for}: it's missing or a folder.");
                return failed(error, cx);
            };
            let opening = place.opening(&found, line, column);
            // A page is the browser's to read, not `ridged`'s.
            if matches!(opening, terminal_link::Opening::Page(_)) {
                return show(opening, found, cx);
            }
            let (path, text) = (found.clone(), crate::file::has_text(&found));
            let open = move |can: Result<(), String>, cx: &mut App| match can {
                Ok(()) => show(opening, found, cx),
                Err(why) => failed(
                    format!("Not opened: {found} is there, but Ridgerunner can't show it: {why}."),
                    cx,
                ),
            };
            cx.defer(move |cx| asked.update(cx, |h, _| h.can_show(path, text, open)));
        };
        files.update(cx, |h, _| h.find_file(path, then));
    }

    /// Opens a file or a page for the agent of `run`, and says where. The run shows
    /// it, but the user's screen stays on the run it's on, and the keys stay
    /// where they are: what the user is typing never goes into the file.
    fn open_quietly(
        &mut self,
        ws: u64,
        run: u32,
        opening: terminal_link::Opening,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let found = self.workspaces.iter().enumerate().find_map(|(w, x)| {
            let r = x.runs.iter().position(|r| r.id == run)?;
            (x.id == ws).then_some((w, r))
        });
        let (w, r) = found.ok_or("Your run closed before it opened.")?;
        let shown = self.workspaces[w].active_run;
        let (refocus, focus_made) = (self.refocus, self.focus_made);
        let focused = window.focused(cx);
        // Keys that went to the tab the file takes the place of go nowhere
        // until the user picks where.
        let replaced = self.on_screen(w, r)
            && (self.active_focus(cx)).is_some_and(|f| f.contains_focused(window, cx));

        let in_worktree = match &opening {
            terminal_link::Opening::RunFile { file, .. } => Some(file.clone()),
            _ => None,
        };
        let tabs = self.workspaces[w].runs[r].tabs.len();
        let sent = |run: &Run| run.pull.as_ref().map(|p| p.sent);
        let pull = sent(&self.workspaces[w].runs[r]);
        self.open_reference(ws, run, opening, false, window, cx);
        // One the user had open is as they left it.
        let run_ = &mut self.workspaces[w].runs[r];
        if run_.tabs.len() > tabs {
            let index = run_.active_tab;
            if let Tab::Page { by_agent, .. } = &mut run_.tabs[index] {
                *by_agent = true;
            }
        }

        // Nor is the pull request view's page the agent's to read where the
        // agent sent it.
        if sent(run_) != pull
            && let Some(p) = &mut run_.pull
            && let Tab::Page { by_agent, .. } = &mut p.tab
        {
            *by_agent = true;
        }

        self.workspaces[w].active_run = shown;
        self.refocus = refocus;
        self.focus_made = focus_made;
        match focused.filter(|_| !replaced) {
            Some(focused) => window.focus(&focused, cx),
            None => window.focus(&self.focus, cx),
        }
        // Saved by `open_reference` with this run as the one shown.
        self.save(cx);

        let run = &self.workspaces[w].runs[r];
        let tab = match run.view {
            View::Runs | View::Files | View::Changes => run.view.name().to_string(),
            View::PullRequest => "the Pull request view".to_string(),
            View::Bench => format!("tab {}", run.tabs.number(run.active_tab)),
        };
        // As it is now: one open already may be on its source.
        let on_bench = run.active().filter(|_| run.view == View::Bench);
        let shown_as = match (&in_worktree, on_bench) {
            (Some(file), _) => run.changes.read(cx).shown_as(file, cx).says(),
            (None, Some(Tab::File { view: Some(v), .. })) => v.read(cx).shown_as().says(),
            (None, _) => "as a web page",
        };
        let mut out = format!("Opened {path} in {tab} of your run, {shown_as}.");
        let withheld = match (run.view, &run.pull) {
            (View::PullRequest, Some(p)) => p.tab.withheld(cx),
            _ => on_bench.is_some_and(|t| t.withheld(cx)),
        };
        if withheld {
            out.push_str(
                " It has the user's sign-ins, so you can't read it unless they turn on \"Let the \
                 agent use this page\".",
            );
        }
        if let Err(away) = self.where_user_is(w, r) {
            out.push_str(&format!(" {away}"));
        }
        if self.on_screen(w, r) && self.agent_open && self.agent_wide {
            out.push_str(
                " You fill the run, its view hidden: the user sees it once they narrow you.",
            );
        }
        Ok(out)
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
        let hidden = self.hidden_view(&run.agent.session, arguments);
        let view = match tab_named(arguments, run) {
            _ if hidden.is_some() => hidden.ok_or_else(String::new),
            Err(e) => Err(e),
            Ok((number, tab)) => match tab {
                _ if tab.withheld(cx) => Err(format!(
                    "You opened tab {number} for the user, with their sign-ins, so you can't \
                     read it unless they turn on \"Let the agent use this page\" on its bar. \
                     `open` loads an address for you to work in, without them."
                )),
                Tab::Page { view: Some(v), .. } => Ok(v.clone()),
                Tab::Page { url, .. } => Err(format!(
                    "Tab {number} isn't loaded, and isn't loaded for you: it's {url}"
                )),
                _ => Err(format!("Tab {number} isn't a page: `run` lists the tabs.")),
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

/// What `show` is asked for.
#[derive(Debug, PartialEq)]
enum ToShow {
    /// A file, to look for on the run's host, and the line and column to
    /// show it at.
    File {
        path: String,
        line: Option<u32>,
        column: Option<u32>,
    },
    /// A web page's full address, as Ladybird writes it.
    Page(String),
}

fn to_show(arguments: &Value, place: &terminal_link::RunPaths) -> Result<ToShow, String> {
    let given = |name: &str| (arguments[name].as_str().map(str::trim)).filter(|p| !p.is_empty());
    let path = match (given("path"), given("url")) {
        (Some(path), None) => path,
        (None, Some(url)) => {
            return match url::Url::parse(url) {
                Ok(at) if matches!(at.scheme(), "http" | "https") => Ok(ToShow::Page(at.into())),
                _ => Err(format!(
                    "{url} isn't a web page's full address, such as https://example.com/. For a \
                     file, give its `path`."
                )),
            };
        }
        _ => return Err("Give one of `path`, a file's, or `url`, a web page's.".into()),
    };
    let number = |name: &str| arguments[name].as_u64().and_then(|n| u32::try_from(n).ok());
    let found = match path.contains("://") {
        true => term::links::Found::Url(path.into()),
        false => term::links::Found::Path {
            path: path.into(),
            line: number("line"),
            column: number("column"),
        },
    };
    match place.wanted(&term::Link { found, pwd: None }) {
        Some(terminal_link::Wanted::File { path, line, column }) => {
            Ok(ToShow::File { path, line, column })
        }
        Some(terminal_link::Wanted::Page(_)) | None => Err(format!(
            "{path} is an address, not a file's path: give it as `url`."
        )),
    }
}

/// The tab a tool's `tab` names, with its number, as `run` lists them.
pub(super) fn tab_named<'a>(arguments: &Value, run: &'a Run) -> Result<(u32, &'a Tab), String> {
    let number = (arguments["tab"].as_u64()).ok_or("`tab` is missing: `run` lists the tabs.")?;
    let found = (u32::try_from(number).ok()).and_then(|n| Some((n, run.numbered(n)?)));
    match found {
        Some(found) => Ok(found),
        None => Err(format!(
            "The run has no tab {number}, or it was closed: `run` lists the tabs."
        )),
    }
}

/// A page as `run` lists it: its title and address, and whether the agent
/// may use it.
fn page_says(tab: &Tab, cx: &App) -> String {
    let url = tab.url(cx).unwrap_or_default();
    let mut says = format!("page \"{}\", {url}", tab.title(cx));
    if tab.view_id().is_none() {
        says.push_str(", not loaded");
    }
    says.push_str(match (tab.agents().is_some(), tab.agent_may_use(cx)) {
        (true, true) => ", in your own profile, for you to use",
        (true, false) => ", in your own profile, which the user took back from you",
        (false, true) => ", the user's, handed to you",
        (false, false) if tab.withheld(cx) => {
            ", the user's, which you showed them and can't read unless they hand it to you"
        }
        (false, false) => "",
    });
    says
}

/// The URL, title and text `PAGE_SCRIPT` gave, as the agent reads them.
pub(super) fn page_text(json: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("The page's answer: {e}"))?;
    let (url, title, body) = (
        v[0].as_str().unwrap_or_default(),
        v[1].as_str().unwrap_or_default(),
        v[2].as_str().unwrap_or_default(),
    );
    let mut text: String = body.chars().take(page_tools::READ_CHARS).collect();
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

    #[test]
    fn show_takes_a_file_from_the_worktree_or_a_pages_address() {
        let place = |container: bool| terminal_link::RunPaths {
            path: "/home/me/wt/feat".into(),
            // A run's terminals can start below its worktree's root.
            cwd: match container {
                true => "/workspaces/feat".into(),
                false => "/home/me/wt/feat/web".into(),
            },
            container,
            folder: Some("/home/me/wt/feat".into()),
            local: true,
        };
        let named = |arguments: &str, container: bool| {
            to_show(&serde_json::from_str(arguments).unwrap(), &place(container))
        };
        let at = |path: &str, line, column| {
            let path = path.to_string();
            Ok(ToShow::File { path, line, column })
        };
        for container in [false, true] {
            assert_eq!(
                named(
                    r#"{"path": "src/a.rs", "line": 12, "column": 5}"#,
                    container
                ),
                at("/home/me/wt/feat/src/a.rs", Some(12), Some(5))
            );
            assert_eq!(
                named(r#"{"path": "/tmp/../srv/x.md"}"#, container),
                at("/srv/x.md", None, None)
            );
            // The host's to expand.
            assert_eq!(
                named(r#"{"path": "~/notes/plan.md"}"#, container),
                at("~/notes/plan.md", None, None)
            );
        }
        // As the container has it.
        assert_eq!(
            named(r#"{"path": "/workspaces/feat/src/a.rs"}"#, true),
            at("/home/me/wt/feat/src/a.rs", None, None)
        );
        assert_eq!(
            named(r#"{"path": "file:///srv/my%20plan.md"}"#, false),
            at("/srv/my plan.md", None, None)
        );
        let web = named(r#"{"path": "https://a.test/x"}"#, false).unwrap_err();
        assert!(web.contains("`url`"), "{web}");
        assert!(named(r#"{"path": " "}"#, false).is_err());
        assert!(named("{}", false).is_err());
        assert!(named(r#"{"path": "a.rs", "url": "https://a.test/"}"#, false).is_err());

        // As Ladybird writes it, so a tab that has it open is found.
        let page = named(r#"{"url": "http://localhost:3000"}"#, false);
        assert_eq!(page, Ok(ToShow::Page("http://localhost:3000/".into())));
        for url in ["a.test", "file:///srv/a.html", "javascript:alert(1)"] {
            let refused = named(&format!(r#"{{"url": "{url}"}}"#), false);
            assert!(refused.is_err(), "{url}");
        }
    }
}
