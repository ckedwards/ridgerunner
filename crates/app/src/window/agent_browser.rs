//! The agents' browsers: the pages each agent opens to work in, and which
//! page a browser tool is for. What the tools do in one is `page_tools`.
//!
//! An agent's pages are in a profile of its own, with none of the user's
//! sign-ins: a Ladybird host for each run, started with the first page and
//! ended with the last, its profile with it. A page is a tab of the run, or
//! hidden, with no tab, for what the user has no need to see. The agent may
//! use them from the start; a page of the user's only once they hand it over.
//! See "The agent and the browser" in `docs/design/architecture.md`.

use super::run_tools::tab_named;
use super::*;
use crate::workspace::AgentsPage;
use browser::Engine;
use futures::channel::oneshot;
use proto::ToolContent;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long a page the agent uses stays awake after its last call: told it's
/// on screen while its tab isn't, so an agent working in it sees a page as a
/// browser on screen would show it, its animation frames and timers at full
/// rate, rather than a hidden one woken for each call.
const AWAKE_AFTER: Duration = Duration::from_secs(30);

/// How long a hidden page is kept after its last call: no one sees it to
/// close it. As long as a tab's page is kept loaded out of sight.
const HIDDEN_KEPT: Duration = crate::memory::IDLE;

/// The size a hidden page is laid out at, in CSS pixels, having no tab to
/// fit: a laptop's, until the agent sets another. And a tab's page, until a
/// page has been shown to say how large that is.
pub(super) const TAB_SIZE: (u32, u32) = (1280, 800);

/// The agent's use of a page: its calls not answered yet, and when the last
/// was.
#[derive(Default, Clone, Copy)]
struct Use {
    calls: usize,
    last: Option<Instant>,
}

impl Use {
    /// A call is under way, or was answered less than `after` ago.
    fn within(&self, after: Duration) -> bool {
        self.calls > 0 || self.last.is_some_and(|t| t.elapsed() < after)
    }

    fn in_use(&self) -> bool {
        self.within(AWAKE_AFTER)
    }

    fn started(&mut self) {
        self.calls += 1;
    }

    fn answered(&mut self) {
        self.calls = self.calls.saturating_sub(1);
        self.last = Some(Instant::now());
    }
}

/// A page an agent works in with no tab for it.
struct Hidden {
    /// Its agent's.
    session: String,
    /// From its run's tabs' numbers, which the tools take alike.
    number: u32,
    /// As a tab of the run would be.
    tab: Tab,
    used: Use,
    _events: Option<gpui::Subscription>,
}

#[derive(Default)]
pub(super) struct AgentBrowser {
    /// Each agent's browser, by its session, while it has a page.
    engines: HashMap<String, Entity<Engine>>,
    hidden: Vec<Hidden>,
    /// The agents' use of the pages in tabs, by the page.
    used: HashMap<gpui::EntityId, Use>,
    /// What each page opened while an agent acted in it, for its answer.
    opened: HashMap<gpui::EntityId, Vec<String>>,
}

impl AgentBrowser {
    /// The pages the agents are using, told they're on screen meanwhile: a
    /// screenshot is a page's newest frame, which a hidden one doesn't draw.
    pub(super) fn awake(&self) -> HashSet<gpui::EntityId> {
        (self.used.iter())
            .filter(|(_, used)| used.in_use())
            .map(|(id, _)| *id)
            .collect()
    }

    /// Tells the hidden pages no agent has used for a while that they're
    /// hidden.
    pub(super) fn rest_hidden(&self, cx: &mut App) {
        for hidden in self.hidden.iter().filter(|h| !h.used.in_use()) {
            if let Tab::Page { view: Some(v), .. } = &hidden.tab {
                v.update(cx, |v, _| v.set_visible(false));
            }
        }
    }

    /// The hidden pages of the agent in `session`, by their numbers.
    pub(super) fn hidden_of(&self, session: &str) -> impl Iterator<Item = (u32, &Tab)> {
        (self.hidden.iter())
            .filter(move |h| h.session == session)
            .map(|h| (h.number, &h.tab))
    }

    /// Tells the agents' pages whether the app is dark.
    pub(super) fn set_dark(&self, dark: bool, cx: &mut App) {
        for engine in self.engines.values() {
            engine.update(cx, |e, _| e.set_dark(dark));
        }
    }

    /// The use of the page `id`, hidden or in a tab.
    fn used(&mut self, id: gpui::EntityId) -> &mut Use {
        let hidden = (self.hidden.iter_mut()).find(|h| h.tab.view_id() == Some(id));
        match hidden {
            Some(hidden) => &mut hidden.used,
            None => self.used.entry(id).or_default(),
        }
    }

    /// A call in the page `id` begins: whether it follows others there.
    pub(super) fn call_started(&mut self, id: gpui::EntityId) -> bool {
        self.opened.remove(&id);
        let used = self.used(id);
        let returning = used.in_use();
        used.started();
        returning
    }

    /// The call in the page `id` is answered: what the page opened
    /// meanwhile.
    pub(super) fn call_answered(&mut self, id: gpui::EntityId) -> Vec<String> {
        self.used(id).answered();
        self.used.retain(|_, used| used.in_use());
        self.opened.remove(&id).unwrap_or_default()
    }
}

/// A page a tool runs in.
pub(super) struct Target {
    pub page: Entity<PageView>,
    /// Its tab's number, or its own if it's hidden.
    pub number: u32,
    pub hidden: bool,
    /// Answered once it has loaded, for one made or loaded for the call.
    pub loading: Option<oneshot::Receiver<()>>,
}

impl Root {
    /// Runs an agent's browser tool and answers it.
    pub(super) fn browser_call(
        &mut self,
        host: Entity<Host>,
        call: &ToolCall,
        cx: &mut Context<Self>,
    ) {
        let (session, tool, call) = (call.session.clone(), call.tool.clone(), {
            let arguments: Value = serde_json::from_str(&call.arguments).unwrap_or_default();
            (call.call, arguments)
        });
        let (this, handle) = (cx.entity().downgrade(), self.handle);
        // Making a page needs the window, which this isn't called with.
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                this.update(cx, |root, cx| {
                    root.browser_tool(host, &session, &tool, call, window, cx)
                })
            });
        });
    }

    fn browser_tool(
        &mut self,
        host: Entity<Host>,
        session: &str,
        tool: &str,
        (call, arguments): (u64, Value),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((w, r)) = self.run_of(session) else {
            let error = "This agent's run isn't open in Ridgerunner.".to_string();
            return host.read(cx).answer_tool(call, Err(error));
        };
        let new = tool == "open" && arguments["tab"].is_null();
        let target = match tool {
            "close_tab" => {
                let closed = self.close_tab_for_agent(w, r, &arguments, window, cx);
                let answer = closed.map(|t| vec![ToolContent::Text(t)]);
                return host.read(cx).answer_tool(call, answer);
            }
            _ if new => self.page_to_open(w, r, &arguments, window, cx),
            _ => self.page_to_use(w, r, &arguments, window, cx),
        };
        if let Ok(target) = &target {
            // Where its tab would draw it, as other pages are, or were.
            let shown = self.workspaces.iter().flat_map(|ws| ws.runs.iter());
            let mut boxes = shown.flat_map(|r| r.all_tabs()).filter_map(|t| match t {
                Tab::Page { view: Some(v), .. } => v.read(cx).drawn_in(),
                _ => None,
            });
            let (w, h) = TAB_SIZE;
            let area = (boxes.next()).unwrap_or_else(|| {
                (
                    gpui::size(px(w as f32), px(h as f32)),
                    window.scale_factor(),
                )
            });
            target.page.update(cx, |p, _| p.lay_out_in(area));
        }
        match target {
            Err(e) => host.read(cx).answer_tool(call, Err(e)),
            Ok(target) if tool == "size" => self.size_call(host, call, &arguments, target, cx),
            Ok(target) => self.page_call(host, call, tool, arguments, target, cx),
        }
    }

    /// The browser of the agent in `session`, made if it has none.
    fn agent_engine(&mut self, session: &str, cx: &mut Context<Self>) -> Entity<Engine> {
        let dark = Theme::get(cx).dark;
        (self.agent_browser.engines.entry(session.to_string()))
            .or_insert_with(|| {
                cx.new(|_| {
                    let mut engine = Engine::temporary();
                    engine.set_dark(dark);
                    engine
                })
            })
            .clone()
    }

    /// The engine the page in `tab` is made in: its agent's, or the user's.
    pub(super) fn engine_for(
        &mut self,
        agents: Option<&AgentsPage>,
        cx: &mut Context<Self>,
    ) -> Entity<Engine> {
        match agents {
            Some(agents) => self.agent_engine(&agents.session, cx),
            None => self.engine.clone(),
        }
    }

    /// The page for `open` without a `tab`: the agent's page at that address
    /// loaded again, or a new one, in a tab at the row's end that isn't
    /// shown, or hidden.
    fn page_to_open(
        &mut self,
        w: usize,
        r: usize,
        arguments: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Target, String> {
        let url = address(arguments)?;
        let hidden = arguments["hidden"].as_bool() == Some(true);
        let session = self.workspaces[w].runs[r].agent.session.clone();
        let engine = self.agent_engine(&session, cx);
        let agents = AgentsPage {
            session: session.clone(),
            mute_set: false,
        };
        let has = |tab: &Tab, cx: &App| {
            (tab.agents()).is_some_and(|a| a.session == session)
                && tab.agent_may_use(cx)
                && tab.url(cx).is_some_and(|at| same_address(at, &url))
        };
        if hidden {
            let open = (self.agent_browser.hidden.iter()).position(|h| has(&h.tab, cx));
            let new = open.is_none();
            let index = open.unwrap_or_else(|| {
                let number = self.workspaces[w].runs[r].tabs.take_number();
                self.add_hidden(session.clone(), number, &url);
                self.agent_browser.hidden.len() - 1
            });
            // Its number, which no other page of the run is given.
            self.save_soon(cx);
            let page = &mut self.agent_browser.hidden[index];
            let target = target(&mut page.tab, page.number, true, !new, &engine, window, cx)?;
            self.follow_hidden(index, &target.page, cx);
            return Ok(target);
        }
        let run = &mut self.workspaces[w].runs[r];
        let open = run.tabs.iter().position(|t| has(t, cx));
        let index = open.unwrap_or_else(|| {
            run.tabs.push(Tab::page(url.clone(), Some(agents)));
            run.tabs.len() - 1
        });
        let number = run.tabs.number(index);
        let target = target(
            &mut run.tabs[index],
            number,
            false,
            open.is_some(),
            &engine,
            window,
            cx,
        );
        self.save_soon(cx);
        cx.notify();
        target
    }

    /// The page a tool's `tab` names, if the agent may use it: its own is
    /// loaded for the call if it isn't.
    fn page_to_use(
        &mut self,
        w: usize,
        r: usize,
        arguments: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Target, String> {
        let session = self.workspaces[w].runs[r].agent.session.clone();
        if let Some(index) = self.hidden_named(&session, arguments) {
            let engine = self.agent_engine(&session, cx);
            let page = &mut self.agent_browser.hidden[index];
            let target = target(&mut page.tab, page.number, true, false, &engine, window, cx)?;
            self.follow_hidden(index, &target.page, cx);
            return Ok(target);
        }
        let run = &self.workspaces[w].runs[r];
        let (number, tab) = tab_named(arguments, run)?;
        let Tab::Page { url, view, .. } = tab else {
            return Err(format!("Tab {number} isn't a page: `run` lists the tabs."));
        };
        if !tab.agent_may_use(cx) {
            return Err(format!(
                "Tab {number} isn't shared with you. The user can turn on \"Let the agent use \
                 this page\" on its bar."
            ));
        }
        let agents = tab.agents().cloned();
        if agents.is_none() && view.is_none() {
            return Err(format!(
                "Tab {number} isn't loaded, and isn't loaded for you, as it's the user's: \
                 it's {url}"
            ));
        }
        let engine = self.engine_for(agents.as_ref(), cx);
        let run = &mut self.workspaces[w].runs[r];
        let tab = run.numbered_mut(number).ok_or("The tab closed.")?;
        target(tab, number, false, false, &engine, window, cx)
    }

    /// Where the hidden page is that `tab` names, if it's one of the agent's
    /// in `session`.
    fn hidden_named(&self, session: &str, arguments: &Value) -> Option<usize> {
        let number = arguments["tab"].as_u64()?;
        (self.agent_browser.hidden.iter())
            .position(|h| h.session == session && u64::from(h.number) == number)
    }

    /// The view of the hidden page `tab` names, if it has one.
    pub(super) fn hidden_view(&self, session: &str, arguments: &Value) -> Option<Entity<PageView>> {
        let index = self.hidden_named(session, arguments)?;
        match &self.agent_browser.hidden[index].tab {
            Tab::Page { view, .. } => view.clone(),
            _ => None,
        }
    }

    /// A hidden page at `url`, made when it's first used.
    fn add_hidden(&mut self, session: String, number: u32, url: &str) {
        let agents = AgentsPage {
            session: session.clone(),
            mute_set: false,
        };
        let mut tab = Tab::page(url.to_string(), Some(agents));
        if let Tab::Page { kept, .. } = &mut tab {
            kept.forced = Some(TAB_SIZE);
        }
        self.agent_browser.hidden.push(Hidden {
            session,
            number,
            tab,
            used: Use::default(),
            _events: None,
        });
    }

    /// Listens to the hidden page at `index` for the pages it opens, hidden
    /// too.
    fn follow_hidden(&mut self, index: usize, page: &Entity<PageView>, cx: &mut Context<Self>) {
        let hidden = &mut self.agent_browser.hidden[index];
        let session = hidden.session.clone();
        hidden._events = Some(cx.subscribe(page, move |root, page, event: &PageEvent, _| {
            let PageEvent::NewWindow { url, .. } = event else {
                return;
            };
            let Some((w, r)) = root.run_of(&session) else {
                return;
            };
            let number = root.workspaces[w].runs[r].tabs.take_number();
            root.add_hidden(session.clone(), number, url);
            root.agent_browser
                .opened
                .entry(page.entity_id())
                .or_default()
                .push(format!(
                    "The page opened another, hidden page {number}: {url}"
                ));
        }));
    }

    /// Shows the address a page asked a new window for, in a tab of its run
    /// with the profile the page has. One an agent's click opened, or a page
    /// out of sight did, isn't shown, as the agent's own tabs aren't.
    pub(super) fn open_from_page(
        &mut self,
        page: &Entity<PageView>,
        url: String,
        popup: bool,
        cx: &mut Context<Self>,
    ) {
        let id = page.entity_id();
        let found = self.workspaces.iter().enumerate().find_map(|(w, ws)| {
            ws.runs.iter().enumerate().find_map(|(r, run)| {
                run.all_tabs().find(|t| t.view_id() == Some(id))?;
                Some((w, r))
            })
        });
        let Some((w, r)) = found else {
            return;
        };
        let on_screen = self.on_screen(w, r);
        let (acting, may) = (page.read(cx).acting(), page.read(cx).agent_may_use());
        let ws = &mut self.workspaces[w];
        let run = &mut ws.runs[r];
        let is_it = |tab: Option<&Tab>| tab.and_then(Tab::view_id) == Some(id);
        let seen = on_screen
            && match run.view {
                View::Bench => is_it(run.active()),
                View::PullRequest => is_it(run.pull.as_ref().map(|p| &p.tab)),
                View::Runs | View::Files | View::Changes => false,
            };
        let Some(from) = run.all_tabs().find(|t| is_it(Some(t))) else {
            return;
        };
        let agents = (from.agents()).map(|a| AgentsPage {
            mute_set: false,
            ..a.clone()
        });
        let own = agents.is_some();
        let web_by_agent = from.web_by_agent(cx);
        let (index, new) = run.page_tab(url.clone(), agents, cx);
        if let (
            true,
            Tab::Page {
                popup: p,
                kept,
                by_agent,
                ..
            },
        ) = (new, &mut run.tabs[index])
        {
            *p = popup;
            *by_agent = web_by_agent;
            // The agent goes on in its own; the user handed over the one page.
            kept.agent = own && may;
        }
        if acting {
            let shared = match run.tabs[index].agent_may_use(cx) {
                true => "",
                false => ", which isn't shared with you",
            };
            let number = run.tabs.number(index);
            let told = format!("The page opened another, in tab {number}{shared}: {url}");
            self.agent_browser.opened.entry(id).or_default().push(told);
        }
        if seen && !acting {
            run.active_tab = index;
            run.view = View::Bench;
            self.refocus = true;
        }
        self.save(cx);
        cx.notify();
    }

    /// Opens the address of an agent's page in a tab of the user's, with
    /// their sign-ins, and shows it.
    pub(super) fn open_as_user(&mut self, page: gpui::EntityId, cx: &mut Context<Self>) {
        let found = (self.workspaces.iter()).find_map(|ws| {
            ws.runs.iter().find_map(|run| {
                let tab = run.tabs.iter().find(|t| t.view_id() == Some(page))?;
                Some((ws.id, run.id, tab.page_url(cx)?.to_string()))
            })
        });
        if let Some((ws, run, url)) = found {
            self.open_page(ws, run, url, cx);
        }
    }

    /// Closes a page the agent opened, in a tab or hidden: never one of the
    /// user's, nor one they took back.
    fn close_tab_for_agent(
        &mut self,
        w: usize,
        r: usize,
        arguments: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let session = self.workspaces[w].runs[r].agent.session.clone();
        if let Some(index) = self.hidden_named(&session, arguments) {
            let closed = self.agent_browser.hidden.remove(index);
            cx.notify();
            return Ok(format!("Closed hidden page {}.", closed.number));
        }
        let run = &self.workspaces[w].runs[r];
        let (number, tab) = tab_named(arguments, run)?;
        if tab.agents().is_none_or(|a| a.session != session) {
            return Err(format!(
                "Tab {number} isn't one you opened with `open`: it's the user's to close."
            ));
        }
        if !tab.agent_may_use(cx) {
            return Err(format!(
                "The user took tab {number} back from you: it's theirs to close."
            ));
        }
        let index = run.tabs.numbered(number).ok_or("The tab closed.")?;
        // Keys that went to it go nowhere until the user picks where, rather
        // than into the tab that takes its place.
        let had_keys = self.on_screen(w, r)
            && run.view == View::Bench
            && run.active_tab == index
            && (self.active_focus(cx)).is_some_and(|f| f.contains_focused(window, cx));
        if self.on_screen(w, r) {
            // These name a tab by its place, which closing moves.
            self.tab_menu = None;
            self.stop_renaming_tab();
            if matches!(self.discard, Some(Discard::Tab(_))) {
                self.discard = None;
            }
        }
        self.workspaces[w].close_tab_of(r, index, cx);
        if had_keys {
            window.focus(&self.focus, cx);
        }
        self.save(cx);
        cx.notify();
        Ok(format!("Closed tab {number}."))
    }

    /// Ends the browsers of the agents with no page left, and the hidden
    /// pages of runs gone. A page in a tab counts wherever its tab went,
    /// loaded or not.
    pub(super) fn end_agent_browsers(&mut self) {
        let runs = || self.workspaces.iter().flat_map(|ws| ws.runs.iter());
        let open: HashSet<&str> = runs().map(|r| r.agent.session.as_str()).collect();
        self.agent_browser
            .hidden
            .retain(|h| open.contains(h.session.as_str()));
        let used: HashSet<&str> = runs()
            .flat_map(|r| r.tabs.iter())
            .filter_map(|t| Some(t.agents()?.session.as_str()))
            .chain(self.agent_browser.hidden.iter().map(|h| h.session.as_str()))
            .collect();
        self.agent_browser
            .engines
            .retain(|session, _| used.contains(session.as_str()));
    }

    /// Once the agent has left a page alone for `AWAKE_AFTER`, it's told
    /// it's hidden, if its tab is; and a hidden page left for `HIDDEN_KEPT`
    /// is closed.
    pub(super) fn rest_later(&mut self, hidden: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AWAKE_AFTER).await;
            let _ = this.update(cx, |_, cx| cx.notify());
            if !hidden {
                return;
            }
            let rest = HIDDEN_KEPT.saturating_sub(AWAKE_AFTER);
            cx.background_executor().timer(rest).await;
            let _ = this.update(cx, |root, cx| {
                (root.agent_browser.hidden).retain(|h| h.used.within(HIDDEN_KEPT));
                cx.notify();
            });
        })
        .detach();
    }
}

/// The page in `tab`, for a tool: made if it isn't loaded, or its host
/// ended, and otherwise loaded again if `again`.
fn target(
    tab: &mut Tab,
    number: u32,
    hidden: bool,
    again: bool,
    engine: &Entity<Engine>,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Result<Target, String> {
    let ended = matches!(tab, Tab::Page { view: Some(v), .. } if v.read(cx).ended());
    if ended {
        tab.unload(cx);
    }
    let made = tab.view_id().is_none();
    let page = (tab.load(engine, window, cx)).ok_or("The tab isn't a page.")?;
    if let Some(error) = page.read(cx).error().filter(|_| page.read(cx).ended()) {
        let error = format!("The browser didn't start: {error}");
        tab.unload(cx);
        return Err(error);
    }
    let loading = (made || again).then(|| {
        page.update(cx, |p, _| {
            if !made {
                p.reload();
            }
            p.next_load()
        })
    });
    Ok(Target {
        page,
        number,
        hidden,
        loading,
    })
}

/// The address `open` is given: a full one, of a page.
pub(super) fn address(arguments: &Value) -> Result<String, String> {
    let url = (arguments["url"].as_str().map(str::trim))
        .filter(|u| !u.is_empty())
        .ok_or("`url` is missing")?;
    let scheme = url::Url::parse(url).map(|u| u.scheme().to_string());
    match scheme.as_deref() {
        Ok("http" | "https" | "file" | "about" | "data") => Ok(url.to_string()),
        _ => Err(format!(
            "{url} isn't a page's full address, such as http://localhost:3000/ or \
             file:///srv/page.html."
        )),
    }
}

/// Whether two addresses are one, however they're written.
fn same_address(a: &str, b: &str) -> bool {
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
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

    #[test]
    fn open_takes_a_pages_full_address() {
        let open = |url: &str| address(&serde_json::json!({ "url": url }));
        for url in [
            "http://localhost:3000",
            "https://a.test/x#y",
            "file:///srv/a.html",
            "about:blank",
        ] {
            assert_eq!(open(url).as_deref(), Ok(url));
        }
        for url in ["", "localhost:3000", "a.test", "javascript:alert(1)"] {
            assert!(open(url).is_err(), "{url}");
        }
        assert!(same_address(
            "http://localhost:3000",
            "http://localhost:3000/"
        ));
        assert!(!same_address(
            "http://localhost:3000/a",
            "http://localhost:3000/"
        ));
    }
}
