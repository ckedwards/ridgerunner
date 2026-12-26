//! The agents' browser tools: each call from `ridged mcp` runs here, in a page
//! of the agent's own, shown in a tab of its run and driven through
//! Ladybird's WebDriver (`browser::webdriver`).
//!
//! The first call starts a WebDriver for the run, and its session: WebDriver
//! holds one session at a time, so each run has its own. WebDriver starts the
//! session's host through the shim, which connects to the app; the app makes
//! its one view, which WebDriver takes as its window, and shows it in an
//! agent tab. Closing that tab ends the session and its WebDriver.

use super::*;
use browser::webdriver::{Session, WebDriver};
use futures::{StreamExt, channel::mpsc};
use gpui::Task;
use proto::ToolContent;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The most page text a read gives back.
pub(super) const READ_CHARS: usize = 40_000;

/// How long a page the agent uses stays awake after its last call: told it's
/// on screen while its tab isn't, so an agent working in it sees a page as a
/// browser on screen would show it, its animation frames and timers at full
/// rate, rather than a hidden one woken for each call.
const AWAKE_AFTER: Duration = Duration::from_secs(30);

/// The agent's use of a page: its calls not answered yet, and when the last
/// was.
#[derive(Default, Clone, Copy)]
pub(super) struct Use {
    calls: usize,
    last: Option<Instant>,
}

impl Use {
    /// A call is under way, or was answered less than `AWAKE_AFTER` ago.
    pub(super) fn in_use(&self) -> bool {
        self.calls > 0 || self.last.is_some_and(|t| t.elapsed() < AWAKE_AFTER)
    }

    pub(super) fn started(&mut self) {
        self.calls += 1;
    }

    pub(super) fn answered(&mut self) {
        self.calls = self.calls.saturating_sub(1);
        self.last = Some(Instant::now());
    }
}

#[derive(Default)]
pub(super) struct AgentBrowser {
    /// Each agent's page, by its session.
    runs: HashMap<String, AgentPage>,
    /// The agent's use of each page handed to it, by the page.
    pub(super) handed: HashMap<gpui::EntityId, Use>,
}

impl AgentBrowser {
    /// The pages the agents are using, their own and those handed to them.
    /// They're told they're on screen meanwhile, as WebDriver needs for the
    /// agent's own: a hidden page's screenshot never comes back, nor its
    /// first load. A handed page's screenshot is its newest frame, which a
    /// hidden page doesn't draw.
    pub(super) fn awake(&self) -> HashSet<gpui::EntityId> {
        let own = (self.runs.values())
            .filter(|p| p.used.in_use())
            .filter_map(|p| Some(p.page.as_ref()?.entity_id()));
        let handed = (self.handed.iter())
            .filter(|(_, used)| used.in_use())
            .map(|(id, _)| *id);
        own.chain(handed).collect()
    }
}

#[derive(Default)]
struct AgentPage {
    /// The run's WebDriver, which ends with it.
    driver: Option<Arc<WebDriver>>,
    session: Option<Arc<Session>>,
    starting: bool,
    /// Calls that came while the session was starting.
    waiting: Vec<(Entity<Host>, u64, String, String)>,
    /// Where the page was before a restart, to open once the session is made.
    restore: Option<String>,
    /// The agent's calls through WebDriver.
    used: Use,
    page: Option<gpui::WeakEntity<PageView>>,
    _engine: Option<Entity<browser::Engine>>,
    _titles: Option<gpui::Subscription>,
    _accepting: Option<Task<()>>,
}

impl Root {
    /// Runs an agent's browser tool and answers it.
    pub(super) fn browser_call(
        &mut self,
        host: Entity<Host>,
        call: &ToolCall,
        cx: &mut Context<Self>,
    ) {
        let ToolCall {
            session,
            call,
            tool,
            arguments,
        } = call;
        // A page of the user's that they handed over, named by its tab.
        let parsed: Value = serde_json::from_str(arguments).unwrap_or_default();
        let target = match self.browser_target(session, &parsed, cx) {
            Err(e) => return host.read(cx).answer_tool(*call, Err(e)),
            Ok(target) => target,
        };
        // A page's size is the app's to set, in either page, not WebDriver's.
        // Its own page before it's made waits for it, as the other tools do.
        if tool == "size" {
            let page = match &target {
                handed_page::Target::Handed(page) => Some(page.clone()),
                handed_page::Target::Own => {
                    (self.agent_browser.runs.get(session)).and_then(|p| p.page.as_ref()?.upgrade())
                }
            };
            if let Some(page) = page {
                return handed_page::size_call(host, *call, &parsed, page, cx);
            }
        }
        if let handed_page::Target::Handed(page) = target {
            return self.handed_call(host, *call, tool, arguments, page, cx);
        }
        let known =
            (self.workspaces.iter()).any(|ws| ws.runs.iter().any(|r| r.agent.session == *session));
        if !known {
            let error = "This agent's run isn't open in Ridgerunner.".to_string();
            return host.read(cx).answer_tool(*call, Err(error));
        }
        let page = self.agent_browser.runs.entry(session.clone()).or_default();
        let alive = page.page.as_ref().and_then(|p| p.upgrade());
        // Its page is woken for the call, and kept awake a while after.
        if tool != "size" {
            page.used.started();
        }
        match (&page.session, alive) {
            (Some(s), Some(view)) => {
                let s = s.clone();
                view.update(cx, |v, _| v.set_visible(true));
                run_tool(host, *call, session, tool.clone(), arguments.clone(), s, cx)
            }
            _ => {
                page.waiting
                    .push((host, *call, tool.clone(), arguments.clone()));
                if !page.starting {
                    page.starting = true;
                    self.start_session(session.clone(), cx);
                }
            }
        }
    }

    /// A WebDriver and its session for the agent in `session`, then its
    /// waiting calls.
    fn start_session(&mut self, session: String, cx: &mut Context<Self>) {
        // A tab restored after a restart opens where it was.
        let restore = (self.workspaces.iter())
            .flat_map(|ws| ws.runs.iter())
            .filter(|r| r.agent.session == session)
            .flat_map(|r| r.tabs.iter())
            .find_map(|t| match t {
                Tab::Agent {
                    view: None, url, ..
                } if url != "about:blank" => Some(url.clone()),
                _ => None,
            });
        self.agent_browser
            .runs
            .entry(session.clone())
            .or_default()
            .restore = restore;
        let driver = match self.driver(&session, cx) {
            Ok(driver) => driver,
            Err(e) => return self.session_failed(&session, e, cx),
        };
        let made = cx
            .background_executor()
            .spawn(async move { driver.session() });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |root, cx| match made {
                Ok(s) => root.session_made(session, Arc::new(s), cx),
                Err(e) => root.session_failed(&session, e, cx),
            });
        })
        .detach();
    }

    fn session_made(&mut self, session: String, made: Arc<Session>, cx: &mut Context<Self>) {
        let Some(page) = self.agent_browser.runs.get_mut(&session) else {
            return;
        };
        page.starting = false;
        page.session = Some(made.clone());
        let Some(url) = page.restore.take() else {
            return self.run_waiting(&session, made, cx);
        };
        // Where it was before a restart, then what the agent asked meanwhile.
        page.used.started();
        let opening = made.clone();
        let opened = cx
            .background_executor()
            .spawn(async move { opening.open(&url) });
        cx.spawn(async move |this, cx| {
            let _ = opened.await;
            let _ = this.update(cx, |root, cx| {
                root.call_answered(&session, cx);
                root.run_waiting(&session, made, cx)
            });
        })
        .detach();
    }

    /// The calls that waited for the session: through WebDriver, but `size`,
    /// which is the page's.
    fn run_waiting(&mut self, session: &str, made: Arc<Session>, cx: &mut Context<Self>) {
        let Some(page) = self.agent_browser.runs.get_mut(session) else {
            return;
        };
        let view = page.page.as_ref().and_then(|p| p.upgrade());
        if let Some(view) = &view {
            view.update(cx, |v, _| v.set_visible(true));
        }
        for (host, call, tool, arguments) in std::mem::take(&mut page.waiting) {
            match (tool.as_str(), &view) {
                ("size", Some(view)) => {
                    let parsed = serde_json::from_str(&arguments).unwrap_or_default();
                    handed_page::size_call(host, call, &parsed, view.clone(), cx);
                }
                ("size", None) => host
                    .read(cx)
                    .answer_tool(call, Err("Your browser page didn't open.".into())),
                _ => run_tool(host, call, session, tool, arguments, made.clone(), cx),
            }
        }
    }

    /// A call through WebDriver was answered.
    fn call_answered(&mut self, session: &str, cx: &mut Context<Self>) {
        if let Some(page) = self.agent_browser.runs.get_mut(session) {
            page.used.answered();
            self.sleep_later(cx);
        }
    }

    /// Once the agent has left a page alone for `AWAKE_AFTER`, it's told
    /// it's hidden, if its tab is.
    pub(super) fn sleep_later(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AWAKE_AFTER).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// The agent's page restored after a restart, shown: its session starts,
    /// and it opens where it was.
    pub(super) fn load_agent_page(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.workspace().and_then(|ws| ws.run()) else {
            return;
        };
        if run.showing_changes || !matches!(run.active(), Some(Tab::Agent { view: None, .. })) {
            return;
        }
        let session = run.agent.session.clone();
        let page = self.agent_browser.runs.entry(session.clone()).or_default();
        if page.session.is_none() && !page.starting {
            page.starting = true;
            self.start_session(session, cx);
        }
    }

    /// The session wasn't made: its WebDriver ends, so the next call starts
    /// afresh rather than finding a session it has no id for.
    fn session_failed(&mut self, session: &str, error: String, cx: &mut Context<Self>) {
        let Some(page) = self.agent_browser.runs.remove(session) else {
            return;
        };
        if let Some(driver) = page.driver {
            cx.background_executor()
                .spawn(async move { drop(driver) })
                .detach();
        }
        for (host, call, ..) in page.waiting {
            let error = format!("The browser didn't start: {error}");
            host.read(cx).answer_tool(call, Err(error));
        }
    }

    /// The run's WebDriver, started, with the host its session starts made
    /// into the run's page.
    fn driver(&mut self, session: &str, cx: &mut Context<Self>) -> Result<Arc<WebDriver>, String> {
        let (tx, mut rx) = mpsc::unbounded::<UnixStream>();
        let driver = Arc::new(WebDriver::start(move |stream| {
            let _ = tx.unbounded_send(stream);
        })?);
        let handle = self.handle;
        let run = session.to_string();
        let accepting = cx.spawn(async move |this, cx| {
            while let Some(stream) = rx.next().await {
                let _ = cx.update_window(handle, |_, window, cx| {
                    let _ = this.update(cx, |root, cx| root.agent_host(stream, &run, window, cx));
                });
            }
        });
        let page = self.agent_browser.runs.entry(session.into()).or_default();
        page.driver = Some(driver.clone());
        page._accepting = Some(accepting);
        Ok(driver)
    }

    /// A session's host, connected: its page, in an agent tab of the run.
    fn agent_host(
        &mut self,
        stream: UnixStream,
        session: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.agent_browser.runs.get(session) else {
            return;
        };
        // One page a session: WebDriver starts no second host for it.
        if entry.page.as_ref().is_some_and(|p| p.upgrade().is_some()) {
            return;
        }
        let session = session.to_string();
        let dark = Theme::get(cx).dark;
        let engine = cx.new(|cx| {
            let mut engine = browser::Engine::connected(stream, cx);
            engine.set_dark(dark);
            engine
        });
        // Its size, zoom and mute as before a restart, from the tab kept for
        // it. A new one starts muted: the agent opens pages the user didn't
        // pick, often out of sight, and can't hear them; its tab shows a
        // speaker when it makes sound.
        let kept = (self.workspaces.iter())
            .flat_map(|ws| ws.runs.iter())
            .filter(|r| r.agent.session == session)
            .flat_map(|r| r.tabs.iter())
            .find_map(|t| match t {
                Tab::Agent {
                    view: None, kept, ..
                } => Some(*kept),
                _ => None,
            });
        let page = cx.new(|cx| {
            let mut page = PageView::new(&engine, "about:blank".into(), window, cx);
            match kept {
                Some(kept) => page.restore(kept.zoom, None, kept.forced, false, kept.muted, cx),
                None => page.set_muted(true, cx),
            }
            page
        });
        let (gone, id) = (session.clone(), page.entity_id());
        cx.observe_release(&page, move |root, _, cx| {
            root.agent_page_closed(&gone, id, cx)
        })
        .detach();
        // Its title shows on the tab.
        let titles = cx.subscribe(&page, |_, _, _: &PageEvent, cx| cx.notify());
        // In the tab restored for it after a restart, or a new one.
        for ws in &mut self.workspaces {
            for run in ws.runs.iter_mut().filter(|r| r.agent.session == session) {
                let restored = run.tabs.iter_mut().find_map(|t| match t {
                    Tab::Agent {
                        view: view @ None, ..
                    } => Some(view),
                    _ => None,
                });
                match restored {
                    Some(view) => *view = Some(page.clone()),
                    None => run.tabs.push(Tab::Agent {
                        url: "about:blank".into(),
                        kept: Default::default(),
                        mute_set: false,
                        view: Some(page.clone()),
                        name: None,
                    }),
                }
            }
        }
        let entry = self.agent_browser.runs.entry(session).or_default();
        entry.page = Some(page.downgrade());
        entry._engine = Some(engine);
        entry._titles = Some(titles);
        cx.notify();
    }

    /// The agent's tab closed: its session and WebDriver end, and the next
    /// call starts others.
    /// A page left from a session that failed is not the run's page now, and
    /// closing it leaves the run's session be.
    fn agent_page_closed(&mut self, session: &str, id: gpui::EntityId, cx: &mut Context<Self>) {
        let current = (self.agent_browser.runs.get(session))
            .is_some_and(|p| p.page.as_ref().is_some_and(|p| p.entity_id() == id));
        if current && let Some(page) = self.agent_browser.runs.remove(session) {
            let (s, driver) = (page.session, page.driver);
            cx.background_executor()
                .spawn(async move {
                    if let Some(s) = s {
                        s.close();
                    }
                    drop(driver);
                })
                .detach();
        }
    }
}

/// Runs `tool` off the main thread, and answers the call of the agent in
/// `run`.
fn run_tool(
    host: Entity<Host>,
    call: u64,
    run: &str,
    tool: String,
    arguments: String,
    session: Arc<Session>,
    cx: &mut Context<Root>,
) {
    let result = cx.background_executor().spawn(async move {
        let arguments: Value = serde_json::from_str(&arguments).unwrap_or_default();
        tool_result(&session, &tool, &arguments)
    });
    let run = run.to_string();
    cx.spawn(async move |this, cx| {
        let result = result.await;
        host.read_with(cx, |host, _| host.answer_tool(call, result));
        let _ = this.update(cx, |root, cx| root.call_answered(&run, cx));
    })
    .detach();
}

/// What `tool` does with the page.
fn tool_result(s: &Session, tool: &str, arguments: &Value) -> Result<Vec<ToolContent>, String> {
    let text = |t: String| Ok(vec![ToolContent::Text(t)]);
    let argument = |name: &str| {
        arguments[name]
            .as_str()
            .ok_or_else(|| format!("`{name}` is missing"))
    };
    let place = || -> Result<String, String> {
        let v = s.run("return [location.href, document.title]")?;
        Ok(format!(
            "{} ({})",
            v[1].as_str().unwrap_or_default(),
            v[0].as_str().unwrap_or_default()
        ))
    };
    match tool {
        "open" => {
            s.open(argument("url")?)?;
            text(format!("Opened {}", place()?))
        }
        "read" => match arguments["selector"].as_str() {
            Some(selector) => text(s.text(&s.find(selector)?)?),
            None => {
                let v = s.run(
                    "return [location.href, document.title, document.body ? document.body.innerText : '']",
                )?;
                let body = v[2].as_str().unwrap_or_default();
                let mut body: String = body.chars().take(READ_CHARS).collect();
                if body.len() < v[2].as_str().unwrap_or_default().len() {
                    body.push_str("\n\n[cut short: read an element with `selector` for the rest]");
                }
                text(format!(
                    "{}\n{}\n\n{body}",
                    v[1].as_str().unwrap_or_default(),
                    v[0].as_str().unwrap_or_default()
                ))
            }
        },
        "screenshot" => Ok(vec![ToolContent::Png(s.screenshot()?)]),
        "click" => {
            s.click(&s.find(argument("selector")?)?)?;
            text(format!("Clicked; now at {}", place()?))
        }
        "type" => {
            let element = s.find(argument("selector")?)?;
            s.click(&element)?;
            let mut typed = argument("text")?.to_string();
            if arguments["submit"].as_bool() == Some(true) {
                typed.push('\u{E007}');
            }
            s.type_text(&element, &typed)?;
            text(format!("Typed; now at {}", place()?))
        }
        "console" => {
            let lines = s.take_console();
            text(if lines.is_empty() {
                "Nothing logged since the last read.".into()
            } else {
                lines.join("\n")
            })
        }
        tool => Err(format!("There's no browser tool {tool}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_in_use_during_a_call_and_a_while_after() {
        let now = Instant::now();
        let long_ago = now.checked_sub(AWAKE_AFTER + Duration::from_secs(1));
        let used = |calls, last| Use { calls, last }.in_use();
        assert!(!used(0, None), "never called");
        assert!(used(1, None), "a first call under way");
        assert!(used(0, Some(now)), "just answered");
        assert!(!used(0, long_ago), "left alone");
        assert!(used(1, long_ago), "a call under way");
        let mut use_ = Use::default();
        use_.started();
        use_.started();
        use_.answered();
        assert_eq!(use_.calls, 1, "one of two answered");
        use_.answered();
        use_.answered();
        assert_eq!(use_.calls, 0, "never below none");
    }
}
