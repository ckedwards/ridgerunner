//! The agents' browser tools: each call from `ridged mcp` runs here, in a page
//! of the agent's own, shown in a tab of its run and driven through
//! Ladybird's WebDriver (`browser::webdriver`).
//!
//! The first call starts WebDriver and a session for the run. WebDriver
//! starts the session's host through the shim, which connects to the app;
//! the app makes its one view, which WebDriver takes as its window, and
//! shows it in an agent tab. Closing that tab ends the session.

use super::*;
use browser::webdriver::{Session, WebDriver};
use futures::{StreamExt, channel::mpsc};
use gpui::Task;
use proto::ToolContent;
use serde_json::Value;
use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::sync::Arc;

/// The most page text a read gives back.
const READ_CHARS: usize = 40_000;

#[derive(Default)]
pub(super) struct AgentBrowser {
    driver: Option<Arc<WebDriver>>,
    /// Each agent's page, by its session.
    runs: HashMap<String, AgentPage>,
    /// The session each tag given to WebDriver stands for.
    tags: HashMap<u64, String>,
    next_tag: u64,
    _accepting: Option<Task<()>>,
}

#[derive(Default)]
struct AgentPage {
    session: Option<Arc<Session>>,
    starting: bool,
    /// Calls that came while the session was starting.
    waiting: Vec<(Entity<Host>, u64, String, String)>,
    page: Option<gpui::WeakEntity<PageView>>,
    _engine: Option<Entity<browser::Engine>>,
    _titles: Option<gpui::Subscription>,
}

impl Root {
    /// Runs an agent's browser tool and answers it.
    pub(super) fn browser_call(
        &mut self,
        host: Entity<Host>,
        call: &BrowserCall,
        cx: &mut Context<Self>,
    ) {
        let BrowserCall {
            session,
            call,
            tool,
            arguments,
        } = call;
        let known =
            (self.workspaces.iter()).any(|ws| ws.runs.iter().any(|r| r.agent.session == *session));
        if !known {
            let error = "This agent's run isn't open in Ridgerunner.".to_string();
            return host.read(cx).answer_browser(*call, Err(error));
        }
        let page = self.agent_browser.runs.entry(session.clone()).or_default();
        let alive = page.page.as_ref().is_some_and(|p| p.upgrade().is_some());
        match (&page.session, alive) {
            (Some(s), true) => {
                let s = s.clone();
                run_tool(host, *call, tool.clone(), arguments.clone(), s, cx)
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

    /// A WebDriver session for the agent in `session`, then its waiting calls.
    fn start_session(&mut self, session: String, cx: &mut Context<Self>) {
        let driver = match self.driver(cx) {
            Ok(driver) => driver,
            Err(e) => return self.session_failed(&session, e, cx),
        };
        let tag = self.agent_browser.next_tag;
        self.agent_browser.next_tag += 1;
        self.agent_browser.tags.insert(tag, session.clone());
        let made = cx
            .background_executor()
            .spawn(async move { driver.session(tag) });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |root, cx| {
                root.agent_browser.tags.remove(&tag);
                match made {
                    Ok(s) => root.session_made(session, Arc::new(s), cx),
                    Err(e) => root.session_failed(&session, e, cx),
                }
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
        for (host, call, tool, arguments) in std::mem::take(&mut page.waiting) {
            run_tool(host, call, tool, arguments, made.clone(), cx);
        }
    }

    fn session_failed(&mut self, session: &str, error: String, cx: &mut Context<Self>) {
        let Some(page) = self.agent_browser.runs.get_mut(session) else {
            return;
        };
        page.starting = false;
        for (host, call, ..) in std::mem::take(&mut page.waiting) {
            let error = format!("The browser didn't start: {error}");
            host.read(cx).answer_browser(call, Err(error));
        }
    }

    /// WebDriver, started if it isn't, with the hosts its sessions start
    /// made into pages.
    fn driver(&mut self, cx: &mut Context<Self>) -> Result<Arc<WebDriver>, String> {
        if let Some(driver) = &self.agent_browser.driver {
            return Ok(driver.clone());
        }
        let (tx, mut rx) = mpsc::unbounded::<(UnixStream, u64)>();
        let driver = WebDriver::start(move |stream, tag| {
            let _ = tx.unbounded_send((stream, tag));
        })?;
        let handle = self.handle;
        self.agent_browser._accepting = Some(cx.spawn(async move |this, cx| {
            while let Some((stream, tag)) = rx.next().await {
                let _ = cx.update_window(handle, |_, window, cx| {
                    let _ = this.update(cx, |root, cx| root.agent_host(stream, tag, window, cx));
                });
            }
        }));
        self.agent_browser.driver = Some(driver.clone());
        Ok(driver)
    }

    /// A session's host, connected: its page, in an agent tab of the run.
    fn agent_host(
        &mut self,
        stream: UnixStream,
        tag: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.agent_browser.tags.get(&tag).cloned() else {
            return;
        };
        let dark = Theme::get(cx).dark;
        let engine = cx.new(|cx| {
            let mut engine = browser::Engine::connected(stream, cx);
            engine.set_dark(dark);
            engine
        });
        let page = cx.new(|cx| PageView::new(&engine, "about:blank".into(), window, cx));
        let gone = session.clone();
        cx.observe_release(&page, move |root, _, cx| root.agent_page_closed(&gone, cx))
            .detach();
        // Its title shows on the tab.
        let titles = cx.subscribe(&page, |_, _, _: &PageEvent, cx| cx.notify());
        for ws in &mut self.workspaces {
            for run in ws.runs.iter_mut().filter(|r| r.agent.session == session) {
                run.tabs.push(Tab::Agent {
                    view: page.clone(),
                    name: None,
                });
            }
        }
        let entry = self.agent_browser.runs.entry(session).or_default();
        entry.page = Some(page.downgrade());
        entry._engine = Some(engine);
        entry._titles = Some(titles);
        cx.notify();
    }

    /// The agent's tab closed: its session ends, and the next call starts
    /// another.
    fn agent_page_closed(&mut self, session: &str, cx: &mut Context<Self>) {
        if let Some(page) = self.agent_browser.runs.remove(session)
            && let Some(s) = page.session
        {
            cx.background_executor()
                .spawn(async move { s.close() })
                .detach();
        }
    }
}

/// Runs `tool` off the main thread, and answers the call.
fn run_tool(
    host: Entity<Host>,
    call: u64,
    tool: String,
    arguments: String,
    session: Arc<Session>,
    cx: &mut Context<Root>,
) {
    let result = cx.background_executor().spawn(async move {
        let arguments: Value = serde_json::from_str(&arguments).unwrap_or_default();
        tool_result(&session, &tool, &arguments)
    });
    cx.spawn(async move |_, cx| {
        let result = result.await;
        let _ = host.read_with(cx, |host, _| host.answer_browser(call, result));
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
