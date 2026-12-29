//! Waxwing, the agent of Ridgerunner's own, drawn by the app where the other
//! agents get a terminal. `ridged` runs the session (`waxwing serve`) and
//! relays its events; this keeps the transcript they make and draws it,
//! with a prompt box, and sends the user's prompts and cancels back. See
//! `docs/design/workspaces-and-runs.md`, "Waxwing".
//!
//! What a later run can rely on: [`Transcript`] is the whole of what the
//! view knows, made only from `waxwing_wire` events, so review, steering
//! and the pickers add to it rather than replace it; [`WaxwingView::send`]
//! is the one way a message reaches the agent; and [`WaxwingEvent`] is how
//! the view asks the window for anything outside it.

use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, KeyDownEvent, Render, ScrollHandle, SharedString, Stateful,
    Subscription, WeakEntity, Window, div, prelude::*, px,
};
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use proto::AgentState;
use waxwing_wire::config::Config;
use waxwing_wire::{Block, Delta, Entry, Event, Role, Secret, State, Stop, Usage};

use crate::clipped::Clipped;
use crate::host::Host;
use crate::shortcuts::{Id, Keys, Place};
use crate::theme::Theme;

/// What the app sends with a session's start, from Waxwing's config on this
/// machine: the key, read from where the config says, and the choices.
pub struct Start {
    pub key: Secret,
    pub model: Option<String>,
    pub effort: Option<waxwing_wire::Effort>,
    pub compact_at: Option<u64>,
    pub base_url: Option<String>,
}

/// Reads Waxwing's config and gets the key, as a session starts. The error
/// says plainly what's missing and where to set it up, and never holds the
/// key. It may run a command, so it's called off the window's thread.
pub fn start() -> Result<Start, String> {
    let path = Config::path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "~/.config/waxwing/config.toml".into());
    let config = Config::load()?;
    let source = config.key_source();
    let key = source.resolve().map_err(|why| {
        format!(
            "{why} Waxwing reads its Anthropic API key from {}, as its config at {path} says \
             (`[key]` with `env`, `command` or `keychain`).",
            source.describe()
        )
    })?;
    Ok(Start {
        key,
        model: config.model,
        effort: config.effort,
        compact_at: config.compact_at,
        base_url: config.base_url,
    })
}

/// Where the key comes from, as the new-run dialog says it, without
/// getting it: a missing config file is the default, the environment.
pub fn key_source() -> Result<String, String> {
    Ok(Config::load()?.key_source().describe())
}

/// What the run's state becomes on a session's event: working while a turn
/// runs, needing the user while one waits on them or was cut short, and
/// done once it ends. The state found on attaching, idle, is nothing new.
pub fn reported(event: &Event) -> Option<AgentState> {
    let (state, found) = match event {
        Event::Opened { state, .. } => (*state, true),
        Event::State { state } => (*state, false),
        _ => return None,
    };
    match state {
        State::Running => Some(AgentState::Working),
        State::Waiting | State::Interrupted => Some(AgentState::NeedsYou),
        State::Idle if found => None,
        State::Idle => Some(AgentState::Done),
    }
}

/// The session as the app knows it, from its events: what the view draws.
#[derive(Default, Debug)]
pub struct Transcript {
    /// The entries shown, in order: those compaction hid are gone.
    pub entries: Vec<Entry>,
    /// The reply being written, until it's saved as an entry.
    streaming: Option<Entry>,
    /// None until the session has opened.
    pub state: Option<State>,
    pub model: Option<String>,
    /// The last request's: the context's size and what it cost.
    pub usage: Option<Usage>,
    /// What the session has cost, as Waxwing keeps it.
    pub cost: f64,
    /// A passing note from the loop, such as compaction starting, until the
    /// turn ends.
    pub notice: Option<String>,
    /// What went wrong last, for the user, until they send a prompt.
    pub problem: Option<String>,
    /// Prompts sent and not taken yet, by their request ID, shown as the
    /// user's at once.
    sent: Vec<(String, String)>,
}

impl Transcript {
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Opened {
                model,
                entries,
                state,
                cost,
                ..
            } => {
                self.entries = entries;
                self.streaming = None;
                self.state = Some(state);
                self.model = Some(model);
                self.cost = cost;
            }
            Event::State { state } => self.state = Some(state),
            Event::Accepted { request, .. } => self.sent.retain(|(r, _)| *r != request),
            Event::Delta { entry, delta } => {
                if self.entries.iter().any(|e| e.id == entry) {
                    return;
                }
                let streaming = match &mut self.streaming {
                    Some(s) if s.id == entry => s,
                    other => other.insert(Entry {
                        id: entry,
                        role: Role::Agent,
                        at: 0,
                        blocks: Vec::new(),
                        steer: false,
                    }),
                };
                add_delta(&mut streaming.blocks, delta);
            }
            Event::Entry { entry } => {
                if self.streaming.as_ref().is_some_and(|s| s.id == entry.id) {
                    self.streaming = None;
                }
                match self.entries.iter_mut().find(|e| e.id == entry.id) {
                    Some(old) => *old = entry,
                    None => self.entries.push(entry),
                }
            }
            Event::Hide { id } => self.entries.retain(|e| e.id != id),
            Event::Usage {
                usage,
                session_cost,
            } => {
                self.cost = session_cost;
                self.usage = Some(usage);
            }
            Event::Notice { text } => self.notice = Some(text),
            Event::TurnEnded { stop } => {
                self.notice = None;
                self.streaming = None;
                self.problem = match stop {
                    Stop::Error { message } => Some(message),
                    Stop::Limit => Some(
                        "The turn took as many steps as one may: send a prompt to go on.".into(),
                    ),
                    Stop::Done | Stop::Cancelled | Stop::Waiting => None,
                };
            }
            Event::Error { message } => {
                self.sent.clear();
                self.problem = Some(message);
            }
        }
    }

    /// A turn runs, or a prompt is on its way: the prompt box doesn't send.
    pub fn busy(&self) -> bool {
        matches!(self.state, Some(State::Running | State::Waiting)) || !self.sent.is_empty()
    }

    /// What's drawn, in order: the entries, then the prompts on their way,
    /// then the reply being written.
    fn shown(&self) -> impl Iterator<Item = Shown<'_>> {
        (self.entries.iter().map(Shown::Entry))
            .chain(self.sent.iter().map(|(_, text)| Shown::Sent(text)))
            .chain(self.streaming.iter().map(Shown::Entry))
    }

    /// Each tool call's result, by the call's ID.
    fn results(&self) -> HashMap<&str, (bool, &str)> {
        (self.entries.iter())
            .flat_map(|e| &e.blocks)
            .filter_map(|b| match b {
                Block::ToolResult { id, error, text } => {
                    Some((id.as_str(), (*error, text.as_str())))
                }
                _ => None,
            })
            .collect()
    }
}

enum Shown<'a> {
    Entry(&'a Entry),
    Sent(&'a str),
}

/// Adds a piece of a reply to the blocks it's making: text and thinking run
/// on in their block, a tool call is one whole.
fn add_delta(blocks: &mut Vec<Block>, delta: Delta) {
    match (blocks.last_mut(), delta) {
        (Some(Block::Text { text }), Delta::Text { text: more })
        | (Some(Block::Thinking { text }), Delta::Thinking { text: more }) => text.push_str(&more),
        (_, Delta::Text { text }) => blocks.push(Block::Text { text }),
        (_, Delta::Thinking { text }) => blocks.push(Block::Thinking { text }),
        (
            _,
            Delta::ToolCall {
                id,
                name,
                input,
                summary,
                files,
            },
        ) => blocks.push(Block::ToolCall {
            id,
            name,
            input,
            summary,
            files,
        }),
    }
}

/// What the view asks of the window.
pub enum WaxwingEvent {
    /// Shows a file of the worktree, by its path there.
    ShowFile(String),
    /// Follows a link in the agent's text, as a link in a file is followed.
    OpenLink(String),
    /// Shows the terminal a command ran in, in the Commands tab.
    ShowCommand(String),
}

impl EventEmitter<WaxwingEvent> for WaxwingView {}

/// A run's Waxwing session, drawn.
pub struct WaxwingView {
    session: String,
    host: WeakEntity<Host>,
    pub focus: FocusHandle,
    pub transcript: Transcript,
    /// Why the session isn't running, once it has ended or couldn't start:
    /// none when it ended as asked, or only wasn't running yet.
    pub ended: Option<Option<String>>,
    /// The terminal each command ran in, by its tool call.
    commands: HashMap<String, String>,
    /// Tool calls and thoughts opened to show what they hold.
    opened: HashSet<String>,
    /// The app's messages for the agent, such as Fix CI's, waiting for the
    /// turn running to end.
    waiting: Vec<String>,
    input: Option<Entity<TextareaState>>,
    subscriptions: Vec<Subscription>,
    scroll: ScrollHandle,
}

impl WaxwingView {
    pub fn new(session: String, host: WeakEntity<Host>, cx: &mut Context<Self>) -> Self {
        Self {
            session,
            host,
            focus: cx.focus_handle(),
            transcript: Transcript::default(),
            ended: None,
            commands: HashMap::new(),
            opened: HashSet::new(),
            waiting: Vec::new(),
            input: None,
            subscriptions: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }

    /// One of the session's events, from `ridged`.
    pub fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        let opened = matches!(event, Event::Opened { .. });
        if opened {
            self.ended = None;
        }
        let follow = self.at_end();
        self.transcript.apply(event);
        // Opened, on this link or again: prompts it hasn't taken go again,
        // with their IDs, so one lost with the link arrives and one that
        // did is acknowledged, not taken twice.
        if opened {
            for (request, text) in self.transcript.sent.clone() {
                self.to_host(proto::WaxwingInput::Prompt { request, text }, cx);
            }
        }
        if follow {
            self.scroll.scroll_to_bottom();
        }
        if !self.transcript.busy() && !self.waiting.is_empty() {
            let next = self.waiting.remove(0);
            self.send(&next, cx);
        }
        cx.notify();
    }

    /// The session ran command `call` in terminal session `terminal`.
    pub fn command(&mut self, call: String, terminal: String, cx: &mut Context<Self>) {
        self.commands.insert(call, terminal);
        cx.notify();
    }

    /// The session isn't running: why, if it didn't end as asked.
    pub fn end(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        self.transcript.sent.clear();
        if self.transcript.state != Some(State::Interrupted) {
            self.transcript.state = None;
        }
        self.ended = Some(why);
        cx.notify();
    }

    /// Sends `text` as a prompt, as the user's: the one way a message
    /// reaches the agent, the app's own (Fix CI's, Ask Waxwing) among them.
    /// Not while a turn runs.
    pub fn send(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let text = text.trim();
        if text.is_empty() || self.transcript.busy() {
            return false;
        }
        let request = uuid::Uuid::new_v4().to_string();
        self.transcript.problem = None;
        (self.transcript.sent).push((request.clone(), text.to_string()));
        let input = proto::WaxwingInput::Prompt {
            request,
            text: text.to_string(),
        };
        self.to_host(input, cx);
        self.scroll.scroll_to_bottom();
        cx.notify();
        true
    }

    /// Gives the agent a message of the app's: now, or once the turn
    /// running ends.
    pub fn tell(&mut self, text: &str, cx: &mut Context<Self>) {
        if !text.trim().is_empty() && !self.send(text, cx) {
            self.waiting.push(text.to_string());
            cx.notify();
        }
    }

    /// Stops the turn running.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.transcript.busy() {
            self.to_host(proto::WaxwingInput::Cancel, cx);
        }
    }

    /// Deferred, as the view is often told something by the host, which
    /// can't be updated again while it does.
    fn to_host(&self, input: proto::WaxwingInput, cx: &mut Context<Self>) {
        let (session, host) = (self.session.clone(), self.host.clone());
        cx.defer(move |cx| {
            if let Some(host) = host.upgrade() {
                host.update(cx, |h, cx| h.waxwing_input(&session, input, cx));
            }
        });
    }

    /// Scrolled to the end, so what comes next is followed.
    fn at_end(&self) -> bool {
        let (offset, max) = (self.scroll.offset().y, self.scroll.max_offset().y);
        -offset >= max - px(24.)
    }

    /// The prompt box, made once there's a window: Enter sends, Shift+Enter
    /// starts a new line.
    fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        if let Some(input) = &self.input {
            return input.clone();
        }
        let input = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .placeholder("Ask Waxwing…");
            state.set_submit_on_enter(true, cx);
            state
        });
        let sent = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            // Shift+Enter is told too, once the box has put in the new line.
            if let InputEvent::PressEnter { shift: false, .. } = event {
                let text = input.read(cx).value().to_string();
                if this.send(&text, cx) {
                    input.update(cx, |s, cx| s.set_value("", window, cx));
                }
            }
        });
        // The view's focus goes on to the prompt box, as the run's agent is
        // focused by the view's handle.
        let focused = cx.on_focus(&self.focus, window, |this, window, cx| {
            if let Some(input) = &this.input {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
        });
        self.subscriptions.extend([sent, focused]);
        self.input = Some(input.clone());
        input
    }

    fn key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = cx.global::<Keys>();
        if keys.find(Place::Waxwing, &ev.keystroke) == Some(Id::CancelTurn)
            && self.transcript.busy()
        {
            self.cancel(cx);
            cx.stop_propagation();
        }
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.opened.remove(id) {
            self.opened.insert(id.to_string());
        }
        cx.notify();
    }

    fn entry(
        &self,
        entry: &Entry,
        results: &HashMap<&str, (bool, &str)>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let blocks: Vec<AnyElement> = (entry.blocks.iter().enumerate())
            .filter_map(|(i, block)| self.block(entry, i, block, results, t, cx))
            .collect();
        if blocks.is_empty() {
            return None;
        }
        let column = div().flex().flex_col().gap(px(6.)).children(blocks);
        Some(match entry.role {
            Role::User => user_box(t).child(column).into_any_element(),
            Role::Agent => column.into_any_element(),
        })
    }

    fn block(
        &self,
        entry: &Entry,
        i: usize,
        block: &Block,
        results: &HashMap<&str, (bool, &str)>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = format!("{}-{i}", entry.id);
        Some(match block {
            Block::Text { text } if entry.role == Role::User => div()
                .text_color(t.bright)
                .child(self.markdown(&id, &keep_breaks(text), cx))
                .into_any_element(),
            Block::Text { text } => self.markdown(&id, text, cx).into_any_element(),
            Block::Thinking { text } if text.trim().is_empty() => return None,
            Block::Thinking { text } => {
                let open = self.opened.contains(&id);
                let key = id.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .id(SharedString::from(format!("think-{id}")))
                            .text_color(t.faint)
                            .text_size(px(12.))
                            .cursor_pointer()
                            .hover(|s| s.text_color(t.muted))
                            .child(if open { "▾ Thinking" } else { "▸ Thinking" })
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx))),
                    )
                    .when(open, |d| {
                        d.child(
                            div()
                                .pl(px(12.))
                                .border_l_1()
                                .border_color(t.border)
                                .text_color(t.muted)
                                .child(text.clone()),
                        )
                    })
                    .into_any_element()
            }
            Block::ToolCall {
                id: call,
                name,
                summary,
                files,
                ..
            } => self.tool_call(
                call,
                name,
                summary,
                files,
                results.get(call.as_str()),
                t,
                cx,
            ),
            // Drawn under their calls.
            Block::ToolResult { .. } => return None,
            Block::Approval { call, name, .. } => self.approval(call, name, t, cx),
            Block::Notice { text } => div()
                .text_color(t.faint)
                .text_size(px(12.))
                .child(text.clone())
                .into_any_element(),
            Block::Error { text } => div()
                .text_color(t.error)
                .child(text.clone())
                .into_any_element(),
        })
    }

    fn markdown(&self, id: &str, text: &str, cx: &mut Context<Self>) -> TextView {
        let this = cx.entity().downgrade();
        TextView::markdown(
            ElementId::from(SharedString::from(format!("md-{id}"))),
            SharedString::from(text.to_string()),
        )
        .selectable(true)
        .on_link_click(move |url, _: &ClickEvent, _, cx| {
            let url = url.to_string();
            let _ = this.update(cx, |_, cx| cx.emit(WaxwingEvent::OpenLink(url)));
        })
    }

    /// A tool call, on a line: what it did, its files as links, and for a
    /// command, the terminal it ran in. A click shows what it gave back.
    #[allow(clippy::too_many_arguments)]
    fn tool_call(
        &self,
        call: &str,
        name: &str,
        summary: &str,
        files: &[String],
        result: Option<&(bool, &str)>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.opened.contains(call);
        let (mark, color) = match result {
            None => ("·", t.working),
            Some((true, _)) => ("✗", t.error),
            Some((false, _)) => ("✓", t.done),
        };
        let key = call.to_string();
        let mut line = div()
            .id(SharedString::from(format!("call-{call}")))
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .text_size(px(12.5))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx)))
            .child(div().flex_none().text_color(color).child(mark))
            .child(
                div()
                    .flex_none()
                    .text_color(t.muted)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(verb(name)),
            );
        // A command, a search or a plan says what it was; a read or an edit,
        // its files.
        if files.is_empty() || name == waxwing_tools::SHELL || name == waxwing_tools::SEARCH {
            line = line.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_color(t.text)
                    .font_family("monospace")
                    .child(
                        Clipped::new(first_line(summary).to_string())
                            .full(summary.to_string())
                            .el(SharedString::from(format!("summary-{call}"))),
                    ),
            );
        }
        if name != waxwing_tools::SHELL {
            for (i, file) in files.iter().enumerate() {
                let path = file.clone();
                line = line.child(
                    div()
                        .id(SharedString::from(format!("file-{call}-{i}")))
                        .min_w_0()
                        .text_color(t.accent)
                        .hover(|s| s.underline())
                        .child(Clipped::new(file.clone()).text())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(WaxwingEvent::ShowFile(path.clone()))
                        })),
                );
            }
        }
        if let Some(terminal) = self.terminal_of(call, name, result.is_some()) {
            line = line.child(div().flex_1()).child(
                div()
                    .id(SharedString::from(format!("terminal-{call}")))
                    .flex_none()
                    .text_color(t.faint)
                    .hover(|s| s.text_color(t.accent))
                    .child("terminal ↗")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(WaxwingEvent::ShowCommand(terminal.clone()))
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(line)
            .when_some(result.filter(|_| open), |d, (error, text)| {
                d.child(
                    div()
                        .ml(px(14.))
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(4.))
                        .bg(t.chrome)
                        .text_size(px(12.))
                        .font_family("monospace")
                        .text_color(if *error { t.error } else { t.muted })
                        .child(tail(text, 40)),
                )
            })
            .into_any_element()
    }

    /// The terminal command `call` ran in: as `ridged` said, or for one run
    /// before the app opened, by the name `ridged` gives it,
    /// `<workspace>#<run>/cmd-<call>`, once it has its result.
    fn terminal_of(&self, call: &str, name: &str, answered: bool) -> Option<String> {
        if let Some(terminal) = self.commands.get(call) {
            return Some(terminal.clone());
        }
        let run = self.session.rsplit_once('/')?.0;
        (name == waxwing_tools::SHELL && answered).then(|| format!("{run}/cmd-{}", safe_call(call)))
    }

    /// A call waiting for the user's yes or no.
    fn approval(&self, call: &str, name: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let waiting = self.transcript.state == Some(State::Waiting);
        let (yes, no) = (call.to_string(), call.to_string());
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.5))
            .child(
                div()
                    .text_color(t.input)
                    .child(format!("Waxwing asks to {}.", verb(name).to_lowercase())),
            )
            .when(waiting, |d| {
                d.child(
                    small_button(t, format!("allow-{call}"), "Allow").on_click(cx.listener(
                        move |this, _, _, cx| {
                            let input = proto::WaxwingInput::Approve {
                                call: yes.clone(),
                                allow: true,
                                reason: None,
                            };
                            this.to_host(input, cx)
                        },
                    )),
                )
                .child(
                    small_button(t, format!("deny-{call}"), "Deny").on_click(cx.listener(
                        move |this, _, _, cx| {
                            let input = proto::WaxwingInput::Approve {
                                call: no.clone(),
                                allow: false,
                                reason: None,
                            };
                            this.to_host(input, cx)
                        },
                    )),
                )
            })
            .into_any_element()
    }

    /// Below the transcript: what it's doing, what went wrong, and the
    /// prompt box with Send, or Cancel while a turn runs.
    fn foot(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let input = self.input(window, cx);
        let busy = self.transcript.busy();
        let keys = cx.global::<Keys>();
        let cancel_keys = keys.label(Id::CancelTurn);
        let status = match (&self.transcript.notice, self.transcript.state) {
            (Some(notice), _) => Some(notice.clone()),
            (None, Some(State::Running)) => Some("Working…".into()),
            (None, Some(State::Waiting)) => Some("Waiting for you".into()),
            _ if busy => Some("Sending…".into()),
            _ => None,
        };
        let facts = facts(&self.transcript);
        let problem = (self.ended.clone().flatten()).or_else(|| self.transcript.problem.clone());
        let interrupted = self.transcript.state == Some(State::Interrupted);
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(8.))
            .py(px(6.))
            .border_t_1()
            .border_color(t.border)
            .when_some(problem, |d, problem| {
                d.child(div().text_color(t.error).text_size(px(12.5)).child(problem))
            })
            .when(interrupted, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.5))
                        .child(
                            div()
                                .text_color(t.input)
                                .child("The last turn was cut short when Waxwing stopped."),
                        )
                        .child(
                            small_button(t, "resume".into(), "Resume").on_click(cx.listener(
                                |this, _, _, cx| this.to_host(proto::WaxwingInput::Resume, cx),
                            )),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(2.))
                            .py(px(4.))
                            .bg(t.bg)
                            .border_1()
                            .border_color(t.accent)
                            .rounded(px(6.))
                            .text_color(t.bright)
                            // Small: its own padding is 8px a side and 2px above
                            // and below, the text the size it is elsewhere.
                            .child(Textarea::new(&input).appearance(false).small()),
                    )
                    .child(match busy {
                        true => small_button(t, "cancel-turn".into(), "Cancel")
                            .tooltip(move |window, cx| {
                                Tooltip::new(format!("Cancel the turn ({cancel_keys})"))
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        false => small_button(t, "send-prompt".into(), "Send").on_click(
                            cx.listener(move |this, _, window, cx| {
                                let Some(input) = this.input.clone() else {
                                    return;
                                };
                                let text = input.read(cx).value().to_string();
                                if this.send(&text, cx) {
                                    input.update(cx, |s, cx| s.set_value("", window, cx));
                                }
                            }),
                        ),
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .text_size(px(11.5))
                    .text_color(t.faint)
                    .when_some(status, |d, s| d.child(div().text_color(t.working).child(s)))
                    .child(div().flex_1())
                    .child(facts),
            )
    }
}

impl Focusable for WaxwingView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for WaxwingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let results = self.transcript.results();
        let mut rows: Vec<AnyElement> = Vec::new();
        for shown in self.transcript.shown() {
            match shown {
                Shown::Entry(entry) => {
                    if let Some(row) = self.entry(entry, &results, &t, cx) {
                        rows.push(row);
                    }
                }
                Shown::Sent(text) => rows.push(
                    user_box(&t)
                        .opacity(0.6)
                        .child(text.to_string())
                        .into_any_element(),
                ),
            }
        }
        for text in &self.waiting {
            rows.push(
                user_box(&t)
                    .opacity(0.6)
                    .child(text.clone())
                    .child(
                        div()
                            .pt(px(4.))
                            .text_size(px(11.5))
                            .text_color(t.faint)
                            .child("Sent once the turn ends"),
                    )
                    .into_any_element(),
            );
        }
        let empty = rows.is_empty();
        let foot = self.foot(&t, window, cx);
        div()
            .track_focus(&self.focus)
            .key_context("Waxwing")
            .capture_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(13.5))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("waxwing-transcript")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.))
                                    .px(px(10.))
                                    .py(px(8.))
                                    .when(empty, |d| {
                                        d.child(
                                            div()
                                                .text_color(t.faint)
                                                .child(empty_text(&self.transcript, &self.ended)),
                                        )
                                    })
                                    .children(rows),
                            ),
                    )
                    .child(Scrollbar::vertical(&self.scroll).id("waxwing-scrollbar")),
            )
            .child(foot)
    }
}

/// What the transcript says before there's anything in it.
fn empty_text(transcript: &Transcript, ended: &Option<Option<String>>) -> &'static str {
    match (transcript.state, ended) {
        (Some(_), _) => "Ask Waxwing to do something in this worktree.",
        (None, Some(Some(_))) => "Waxwing isn't running.",
        (None, _) => "Starting Waxwing…",
    }
}

/// The model, the context's size and the cost so far, on one line.
fn facts(transcript: &Transcript) -> String {
    let mut facts = Vec::new();
    if let Some(model) = &transcript.model {
        facts.push(model.trim_start_matches("claude-").to_string());
    }
    if let Some(usage) = &transcript.usage {
        facts.push(format!("{} context", tokens(usage.context)));
    }
    match transcript.cost {
        0. => {}
        // A cheap model's turns cost fractions of a cent.
        cost if cost < 0.01 => facts.push(format!("${cost:.4}")),
        cost if cost < 0.1 => facts.push(format!("${cost:.3}")),
        cost => facts.push(format!("${cost:.2}")),
    }
    facts.join(" · ")
}

/// A count of tokens, short: 950, 12.3K, 1.2M.
fn tokens(n: u64) -> String {
    match n {
        n if n < 1_000 => n.to_string(),
        n if n < 1_000_000 => format!("{:.1}K", n as f64 / 1e3),
        n => format!("{:.1}M", n as f64 / 1e6),
    }
}

/// What a tool did, as a word.
fn verb(name: &str) -> &'static str {
    match name {
        waxwing_tools::READ => "Read",
        waxwing_tools::SEARCH => "Search",
        waxwing_tools::EDIT => "Edit",
        waxwing_tools::SHELL => "Run",
        waxwing_tools::TODO => "Plan",
        _ => "Use a tool",
    }
}

/// The tools' names, as `waxwing` gives them.
mod waxwing_tools {
    pub const READ: &str = "read";
    pub const SEARCH: &str = "search";
    pub const EDIT: &str = "edit";
    pub const SHELL: &str = "shell";
    pub const TODO: &str = "todo_write";
}

/// A tool call's ID as `ridged` puts it in a terminal's name.
fn safe_call(call: &str) -> String {
    (call.chars())
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect()
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// The last `lines` lines of a tool's result, with how many were left out.
fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    match all.len() > lines {
        true => format!(
            "… {} lines before\n{}",
            all.len() - lines,
            all[all.len() - lines..].join("\n")
        ),
        false => text.to_string(),
    }
}

/// A prompt as markdown, its line breaks kept: a single newline joins two
/// lines in markdown, but each was typed as a line of its own. A line ends
/// in two spaces, markdown's line break, but in a code fence, where
/// newlines show already, and before or after a blank line.
fn keep_breaks(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = String::with_capacity(text.len() + lines.len() * 2);
    let mut fenced = false;
    for (i, line) in lines.iter().enumerate() {
        let fence = ["```", "~~~"]
            .iter()
            .any(|f| line.trim_start().starts_with(f));
        out.push_str(line);
        if let Some(next) = lines.get(i + 1) {
            if !fenced && !fence && !line.trim().is_empty() && !next.trim().is_empty() {
                out.push_str("  ");
            }
            out.push('\n');
        }
        fenced ^= fence;
    }
    out
}

/// A prompt of the user's: set apart by its shade alone.
fn user_box(t: &Theme) -> Div {
    div().px(px(8.)).py(px(5.)).rounded(px(6.)).bg(t.raised)
}

fn small_button(t: &Theme, id: String, label: &'static str) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .flex_none()
        .px(px(10.))
        .py(px(4.))
        .rounded(px(5.))
        .border_1()
        .border_color(t.border)
        .text_size(px(12.5))
        .text_color(t.text)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover).text_color(t.bright))
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_prompt_keeps_its_line_breaks() {
        assert_eq!(keep_breaks("one\ntwo"), "one  \ntwo");
        assert_eq!(keep_breaks("one\n\ntwo"), "one\n\ntwo");
        assert_eq!(
            keep_breaks("see\n```\na\nb\n```\nok"),
            // Before a fence the break changes nothing: the fence starts a
            // block of its own.
            "see  \n```\na\nb\n```\nok"
        );
        assert_eq!(keep_breaks("single"), "single");
    }

    fn text(id: &str, role: Role, text: &str) -> Entry {
        Entry {
            id: id.into(),
            role,
            at: 0,
            blocks: vec![Block::Text { text: text.into() }],
            steer: false,
        }
    }

    fn opened(entries: Vec<Entry>, state: State) -> Event {
        Event::Opened {
            session: "s".into(),
            dir: "/w".into(),
            model: "claude-haiku-5-5".into(),
            effort: Default::default(),
            compact_at: 1000,
            entries,
            state,
            cost: 0.5,
        }
    }

    #[test]
    fn a_reply_streams_then_its_saved_entry_takes_its_place() {
        let mut t = Transcript::default();
        t.apply(opened(vec![text("u1", Role::User, "hi")], State::Idle));
        t.sent.push(("r1".into(), "fix it".into()));
        assert!(t.busy());
        t.apply(Event::Accepted {
            request: "r1".into(),
            duplicate: false,
        });
        t.apply(Event::State {
            state: State::Running,
        });
        for (i, piece) in ["Look", "ing"].into_iter().enumerate() {
            t.apply(Event::Delta {
                entry: "a1".into(),
                delta: match i {
                    0 => Delta::Thinking { text: "hmm".into() },
                    _ => Delta::Text { text: piece.into() },
                },
            });
        }
        t.apply(Event::Delta {
            entry: "a1".into(),
            delta: Delta::Text { text: "!".into() },
        });
        let streamed = t.streaming.as_ref().unwrap();
        assert_eq!(
            streamed.blocks,
            vec![
                Block::Thinking { text: "hmm".into() },
                Block::Text {
                    text: "ing!".into()
                }
            ]
        );
        assert_eq!(t.shown().count(), 2);
        t.apply(Event::Entry {
            entry: text("a1", Role::Agent, "Looking!"),
        });
        assert!(t.streaming.is_none());
        // A late piece of a saved entry is dropped.
        t.apply(Event::Delta {
            entry: "a1".into(),
            delta: Delta::Text { text: "x".into() },
        });
        assert!(t.streaming.is_none());
        assert_eq!(t.entries.len(), 2);
        assert!(t.busy());
        t.apply(Event::State { state: State::Idle });
        t.apply(Event::TurnEnded { stop: Stop::Done });
        assert!(!t.busy());
    }

    #[test]
    fn hidden_entries_go_and_results_are_found_by_call() {
        let mut t = Transcript::default();
        let call = Entry {
            id: "a1".into(),
            role: Role::Agent,
            at: 0,
            blocks: vec![Block::ToolCall {
                id: "t1".into(),
                name: "read".into(),
                input: json!({"path": "a.py"}),
                summary: "a.py".into(),
                files: vec!["a.py".into()],
            }],
            steer: false,
        };
        let result = Entry {
            id: "u2".into(),
            role: Role::User,
            at: 0,
            blocks: vec![Block::ToolResult {
                id: "t1".into(),
                error: false,
                text: "print(1)".into(),
            }],
            steer: false,
        };
        t.apply(opened(
            vec![text("u1", Role::User, "read it"), call, result],
            State::Idle,
        ));
        assert_eq!(t.results().get("t1"), Some(&(false, "print(1)")));
        t.apply(Event::Hide { id: "u1".into() });
        assert_eq!(t.entries.len(), 2);
    }

    #[test]
    fn problems_show_until_the_next_prompt_and_the_session_s_cost() {
        let mut t = Transcript::default();
        t.apply(opened(Vec::new(), State::Idle));
        assert_eq!(facts(&t), "haiku-5-5 · $0.50");
        let usage = Usage {
            context: 12_345,
            cost: Some(0.25),
            ..Default::default()
        };
        // Waxwing's own total, not a sum of what the app happened to see.
        t.apply(Event::Usage {
            usage,
            session_cost: 0.75,
        });
        t.apply(Event::Usage {
            usage,
            session_cost: 0.75,
        });
        assert_eq!(facts(&t), "haiku-5-5 · 12.3K context · $0.75");
        t.cost = 0.046;
        assert_eq!(facts(&t), "haiku-5-5 · 12.3K context · $0.046");
        t.cost = 0.00042;
        assert_eq!(facts(&t), "haiku-5-5 · 12.3K context · $0.0004");
        t.apply(Event::TurnEnded {
            stop: Stop::Error {
                message: "401: invalid x-api-key".into(),
            },
        });
        assert_eq!(t.problem.as_deref(), Some("401: invalid x-api-key"));
        t.apply(Event::TurnEnded { stop: Stop::Limit });
        assert!(t.problem.as_deref().unwrap().contains("as many steps"));
        t.sent.push(("r".into(), "x".into()));
        t.apply(Event::Error {
            message: "a turn is running".into(),
        });
        assert!(!t.busy());
    }

    #[test]
    fn the_run_reports_working_needs_you_and_done() {
        let state = |state| reported(&Event::State { state });
        assert_eq!(state(State::Running), Some(AgentState::Working));
        assert_eq!(state(State::Waiting), Some(AgentState::NeedsYou));
        assert_eq!(state(State::Interrupted), Some(AgentState::NeedsYou));
        assert_eq!(state(State::Idle), Some(AgentState::Done));
        // Found idle on attaching: nothing new.
        assert_eq!(reported(&opened(Vec::new(), State::Idle)), None);
        assert_eq!(
            reported(&opened(Vec::new(), State::Running)),
            Some(AgentState::Working)
        );
        assert_eq!(reported(&Event::Notice { text: "x".into() }), None);
    }

    #[test]
    fn a_command_s_terminal_is_found_by_its_call() {
        assert_eq!(safe_call("toolu_01A/b c"), "toolu_01Abc");
    }

    #[test]
    fn counts_and_results_are_short() {
        assert_eq!(tokens(950), "950");
        assert_eq!(tokens(12_345), "12.3K");
        assert_eq!(tokens(1_250_000), "1.2M");
        let long: String = (1..=50).map(|n| format!("{n}\n")).collect();
        let shown = tail(&long, 40);
        assert!(shown.starts_with("… 10 lines before\n11\n"));
        assert_eq!(tail("a\nb", 40), "a\nb");
    }

    #[test]
    fn a_missing_key_says_where_to_set_it_up() {
        let dir = std::env::temp_dir().join(format!("ridge-waxwing-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.toml");
        std::fs::write(
            &config,
            "[key]\nenv = \"RIDGE_TEST_NO_SUCH_KEY_VARIABLE\"\n",
        )
        .unwrap();
        // SAFETY: only this test reads WAXWING_CONFIG, and it sets it before
        // reading.
        unsafe { std::env::set_var("WAXWING_CONFIG", &config) };
        let Err(why) = start() else {
            panic!("a key from nowhere")
        };
        assert!(why.contains("RIDGE_TEST_NO_SUCH_KEY_VARIABLE"), "{why}");
        assert!(why.contains(&config.display().to_string()), "{why}");
        assert_eq!(
            key_source().unwrap(),
            "the environment variable RIDGE_TEST_NO_SUCH_KEY_VARIABLE"
        );
        std::fs::write(&config, "[key]\ncommand = \"printf %s%s sk- secret\"\n").unwrap();
        let start = start().unwrap();
        assert_eq!(start.key.expose(), "sk-secret");
        unsafe { std::env::remove_var("WAXWING_CONFIG") };
        let _ = std::fs::remove_dir_all(&dir);
    }
}
