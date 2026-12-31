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

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, KeyDownEvent, Render, ScrollHandle, SharedString, Stateful, Subscription,
    WeakEntity, Window, div, prelude::*, px,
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
use crate::file_icon;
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
            "{why} Waxwing reads its Anthropic API key from {}, as its config at {path} says. \
             Set it up in Settings, under Waxwing.",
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
    /// What the agent is doing, in a line, for the lookout's list of runs:
    /// the last thing asked, said, done or waited for.
    pub fn doing(&self) -> Option<String> {
        if let Some((_, text)) = self.sent.last() {
            return proto::plain_line(text);
        }
        (self.entries.iter().chain(&self.streaming).rev())
            .flat_map(|entry| entry.blocks.iter().rev())
            .find_map(|block| match block {
                Block::Text { text } => proto::plain_line(text),
                // A read's summary is only its file.
                Block::ToolCall { name, summary, .. } => {
                    proto::plain_line(&format!("{name} {summary}"))
                }
                Block::Approval { name, prompt, .. } => Some(match prompt {
                    Some(prompt) => format!("Asks: {}", proto::plain_line(prompt)?),
                    None => format!("Asks to use {name}"),
                }),
                _ => None,
            })
    }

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

/// A tool call, as its block has it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Call<'a> {
    id: &'a str,
    name: &'a str,
    /// What the model sent, as it sent it.
    input: &'a serde_json::Value,
    summary: &'a str,
    files: &'a [String],
}

/// What the transcript draws, a row each.
#[derive(Debug)]
enum Piece<'a> {
    /// A prompt of the user's, in its box.
    Prompt(&'a Entry),
    /// One on its way.
    Sent(&'a str),
    /// One of the agent's blocks other than a tool call.
    Block(&'a Entry, usize, &'a Block),
    /// Tool calls in a row, with nothing shown between them: over the
    /// agent's messages, as each call's result comes in an entry between.
    Calls(Vec<Call<'a>>),
}

fn pieces(transcript: &Transcript) -> Vec<Piece<'_>> {
    fn flush<'a>(out: &mut Vec<Piece<'a>>, calls: &mut Vec<Call<'a>>) {
        if !calls.is_empty() {
            out.push(Piece::Calls(std::mem::take(calls)));
        }
    }
    let (mut out, mut calls) = (Vec::new(), Vec::new());
    for shown in transcript.shown() {
        match shown {
            Shown::Sent(text) => {
                flush(&mut out, &mut calls);
                out.push(Piece::Sent(text));
            }
            Shown::Entry(entry) if entry.role == Role::User => {
                // Only results, drawn under their calls.
                if (entry.blocks.iter()).all(|b| matches!(b, Block::ToolResult { .. })) {
                    continue;
                }
                flush(&mut out, &mut calls);
                out.push(Piece::Prompt(entry));
            }
            Shown::Entry(entry) => {
                for (i, block) in entry.blocks.iter().enumerate() {
                    match block {
                        Block::ToolCall {
                            id,
                            name,
                            input,
                            summary,
                            files,
                        } => calls.push(Call {
                            id,
                            name,
                            input,
                            summary,
                            files,
                        }),
                        Block::ToolResult { .. } => {}
                        Block::Thinking { text } if text.trim().is_empty() => {}
                        _ => {
                            flush(&mut out, &mut calls);
                            out.push(Piece::Block(entry, i, block));
                        }
                    }
                }
            }
        }
    }
    flush(&mut out, &mut calls);
    out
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

/// Advanced's "Tool calls as sent": an opened call shows the input the
/// model sent and the answer it got, whole and as they are.
pub struct Raw(pub bool);

impl gpui::Global for Raw {}

/// The tallest an opened call's box gets before it scrolls.
const BOX_HEIGHT: f32 = 280.;

/// What the view asks of the window.
pub enum WaxwingEvent {
    /// Shows a file of the worktree, by its path there.
    ShowFile(String),
    /// Shows a folder of the worktree in Files' tree.
    ShowFolder(String),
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
    /// Something came in below while the transcript was scrolled up from
    /// its end: the button back down has a dot.
    unseen: bool,
    /// Where each opened box is scrolled to, by its key.
    scrolls: RefCell<HashMap<String, ScrollHandle>>,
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
            // Advanced's "Tool calls as sent" turned on or off.
            subscriptions: vec![cx.observe_global::<Raw>(|_, cx| cx.notify())],
            scroll: ScrollHandle::new(),
            unseen: false,
            scrolls: RefCell::default(),
        }
    }

    /// One of the session's events, from `ridged`.
    pub fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        let opened = matches!(event, Event::Opened { .. });
        if opened {
            self.ended = None;
        }
        let follow = self.at_end();
        let adds = matches!(event, Event::Delta { .. } | Event::Entry { .. });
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
        } else if adds {
            self.unseen = true;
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

    fn entry(&self, entry: &Entry, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let blocks: Vec<AnyElement> = (entry.blocks.iter().enumerate())
            .filter_map(|(i, block)| self.block(entry, i, block, t, cx))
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
                let group = SharedString::from(format!("think-{id}"));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        fold_line(group.clone(), t)
                            .text_color(t.faint)
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx)))
                            .child(line_icon("icons/lightbulb.svg", t))
                            .child("Thought")
                            .child(chevron(&group, open, t)),
                    )
                    .when(open, |d| {
                        d.child(
                            div()
                                .ml(px(20.))
                                .text_size(px(12.5))
                                .text_color(t.muted)
                                .child(text.clone()),
                        )
                    })
                    .into_any_element()
            }
            // Drawn in their groups, by `pieces`.
            Block::ToolCall { .. } => return None,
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

    /// Tool calls in a row, with nothing shown between them: one line that
    /// says what they did, opening to a line a call. It stays open while one
    /// of them runs. A call on its own is just its line.
    fn calls(
        &self,
        calls: &[Call],
        results: &HashMap<&str, (bool, &str)>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let [call] = calls {
            return self.tool_call(call, results.get(call.id), true, t, cx);
        }
        let key = format!("group-{}", calls[0].id);
        let running = calls.iter().any(|c| !results.contains_key(c.id));
        let open = running || self.opened.contains(&key);
        let failed = (calls.iter())
            .filter(|c| matches!(results.get(c.id), Some((true, _))))
            .count();
        let kids: Vec<AnyElement> = match open {
            true => (calls.iter())
                .map(|c| self.tool_call(c, results.get(c.id), false, t, cx))
                .collect(),
            false => Vec::new(),
        };
        let group = SharedString::from(key.clone());
        let line = fold_line(group.clone(), t)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx)))
            .child(line_icon("icons/wrench.svg", t))
            .child(
                div()
                    .min_w_0()
                    .text_color(t.text)
                    .child(Clipped::new(group_summary(calls, results)).text()),
            )
            .child(chevron(&group, open, t))
            .child(div().flex_1())
            .when(running, |d| {
                d.child(div().flex_none().text_color(t.working).child("running…"))
            })
            .when(!running && failed > 0, |d| {
                d.child((div().flex_none().text_color(t.error)).child(format!("{failed} failed")))
            });
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(line)
            .when(open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .ml(px(6.))
                        .pl(px(12.))
                        .border_l_1()
                        .border_color(t.border)
                        .children(kids),
                )
            })
            .into_any_element()
    }

    /// A tool call, on a line: an icon for what it did, then its files as
    /// chips that show them, or what it ran or looked for, and on the right
    /// what came of it. A click opens it, to show what it gave back.
    ///
    /// Waxwing answers a reply's calls together, once they've all run, so
    /// which of a group's is running isn't known: the group's line says it,
    /// and a call's says it only on its own.
    fn tool_call(
        &self,
        call: &Call,
        result: Option<&(bool, &str)>,
        alone: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Call {
            id,
            name,
            summary,
            files,
            ..
        } = *call;
        let open = self.opened.contains(id) && result.is_some();
        let key = id.to_string();
        let group = SharedString::from(format!("call-{id}"));
        let mut line = fold_line(group.clone(), t)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx)))
            .child(line_icon(tool_icon(name), t))
            .child(div().flex_none().text_color(t.text).child(done_verb(name)));
        // A read or an edit shows its files; a command, a search or a plan
        // says what it was.
        if files.is_empty() || name == waxwing_tools::SHELL || name == waxwing_tools::SEARCH {
            line = line.child(
                div()
                    .min_w_0()
                    .px(px(4.))
                    .rounded(px(3.))
                    .bg(t.text.opacity(0.06))
                    .font_family(crate::theme::mono())
                    .text_size(px(11.5))
                    .text_color(t.bright)
                    .child(
                        Clipped::new(first_line(summary).to_string())
                            .full(summary.to_string())
                            .el(SharedString::from(format!("summary-{id}"))),
                    ),
            );
        } else {
            let folders = result
                .map(|(_, text)| folders_read(text))
                .unwrap_or_default();
            let labels = chip_labels(files);
            for (i, (file, label)) in files.iter().zip(labels).enumerate().take(CHIPS) {
                let folder = file == "." || folders.contains(file.trim_end_matches('/'));
                line = line.child(self.chip(id, i, file, label, folder, t, cx));
            }
            if files.len() > CHIPS {
                line = line.child(
                    (div().flex_none().text_color(t.faint))
                        .child(format!("+{} more", files.len() - CHIPS)),
                );
            }
        }
        if result.is_some() {
            line = line.child(chevron(&group, open, t));
        }
        line = line
            .child(div().flex_1())
            .child(match outcome(name, result) {
                Outcome::Running if alone => {
                    div().flex_none().text_color(t.working).child("running…")
                }
                Outcome::Running => div(),
                Outcome::Said(text, bad) => (div().flex_none())
                    .text_color(if bad { t.error } else { t.faint })
                    .child(text),
                Outcome::Changed(added, removed) => div()
                    .flex_none()
                    .flex()
                    .gap(px(4.))
                    .child(div().text_color(t.added).child(format!("+{added}")))
                    .child(div().text_color(t.deleted).child(format!("−{removed}"))),
            });
        div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(line)
            .when_some(result.filter(|_| open), |d, (error, text)| {
                d.child(match call.name {
                    _ if cx.try_global::<Raw>().is_some_and(|r| r.0) => {
                        self.raw_detail(call, *error, text, t)
                    }
                    waxwing_tools::READ if !*error => self.read_detail(call, text, t, cx),
                    _ => self.detail(call, *error, text, t, cx),
                })
            })
            .into_any_element()
    }

    /// A file a call read or edited, as a quiet chip with its type's icon:
    /// a click shows it in Files. A folder has a folder's icon and a `/`,
    /// and a click shows it in the tree.
    #[allow(clippy::too_many_arguments)]
    fn chip(
        &self,
        call: &str,
        i: usize,
        file: &str,
        label: String,
        folder: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = file.to_string();
        let tip = format!("Show {file} in Files");
        let (icon, label) = match folder {
            true => (
                line_icon("icons/folder-open.svg", t)
                    .size(px(12.))
                    .text_color(t.folder)
                    .into_any_element(),
                format!("{}/", label.trim_end_matches('/')),
            ),
            false => (file_icon::view(file, px(12.), t.faint), label),
        };
        div()
            .id(SharedString::from(format!("file-{call}-{i}")))
            .flex()
            .items_center()
            .gap(px(4.))
            .min_w(px(40.))
            .px(px(4.))
            .rounded(px(3.))
            .bg(t.text.opacity(0.06))
            .font_family(crate::theme::mono())
            .text_size(px(11.5))
            .text_color(t.text)
            .hover(|s| s.bg(t.hover).text_color(t.bright))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(icon)
            .child(Clipped::new(label).text())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(match folder {
                    true => WaxwingEvent::ShowFolder(path.clone()),
                    false => WaxwingEvent::ShowFile(path.clone()),
                })
            }))
            .into_any_element()
    }

    /// What an opened call gave back, readably: a read's first lines, a
    /// search's matches, an edit's change, a command and its output with the
    /// terminal it ran in.
    fn detail(
        &self,
        call: &Call,
        error: bool,
        text: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use waxwing_tools::{EDIT, SEARCH, SHELL};
        let label = match call.name {
            SHELL => "Output",
            _ if error => "What went wrong",
            SEARCH => "Matches",
            EDIT => "The change",
            _ => "What came back",
        };
        let edit = call.name == EDIT;
        let lines = text.trim_end().lines().map(|line| {
            let color = match line.as_bytes() {
                _ if error && call.name != SHELL => t.error,
                [b'+', rest @ ..] if edit && !rest.starts_with(b"++") => t.added,
                [b'-', rest @ ..] if edit && !rest.starts_with(b"--") => t.deleted,
                _ => t.text,
            };
            div().text_color(color).child(line.replace('\t', "    "))
        });
        // A command's output is read from its end, where it says how it went.
        let lines = self.scroll_box(
            &format!("detail-{}", call.id),
            call.name == SHELL,
            div().flex().flex_col().children(lines),
        );
        let strip = |d: Div| d.px(px(8.)).py(px(3.)).bg(t.chrome).text_color(t.faint);
        let terminal = self.terminal_of(call.id, call.name, true);
        div()
            .ml(px(20.))
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .text_size(px(11.5))
            .when(call.name == SHELL, |d| {
                d.child(
                    div()
                        .px(px(8.))
                        .py(px(5.))
                        .border_b_1()
                        .border_color(t.border)
                        .font_family(crate::theme::mono())
                        .text_color(t.text)
                        .child(format!("$ {}", call.summary)),
                )
            })
            .child(
                strip(div())
                    .border_b_1()
                    .border_color(t.border)
                    .child(label),
            )
            .child(div().font_family(crate::theme::mono()).child(lines))
            .when_some(terminal, |d, terminal| {
                d.child(
                    strip(div())
                        .id(SharedString::from(format!("terminal-{}", call.id)))
                        .border_t_1()
                        .border_color(t.border)
                        .text_color(t.accent)
                        .cursor_pointer()
                        .hover(|s| s.underline())
                        .child("terminal ↗")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(WaxwingEvent::ShowCommand(terminal.clone()))
                        })),
                )
            })
            .into_any_element()
    }

    /// What an opened read gave back. One file shows at once; of several,
    /// each starts as its header, and a click on it opens it. A file's
    /// lines are numbered in a gutter, whole, in a box that scrolls.
    fn read_detail(
        &self,
        call: &Call,
        text: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parts = read_parts(text);
        let one = parts.len() == 1;
        let mut box_ = div()
            .ml(px(20.))
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .text_size(px(11.5))
            .font_family(crate::theme::mono());
        for (i, part) in parts.iter().enumerate() {
            let key = format!("{}/{i}", call.id);
            let open = one || self.opened.contains(&key);
            box_ = box_.child(self.read_header(call, i, part, open, !one, t, cx));
            if !open || part.body.is_empty() {
                continue;
            }
            let folder = part.folder;
            let rows = part.body.iter().map(|(number, line)| {
                let note = number.is_none() && !folder;
                div()
                    .flex()
                    .gap(px(10.))
                    .when(!folder, |d| {
                        d.child(
                            div()
                                .w(px(26.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .text_color(t.faint)
                                .child(number.map(|n| n.to_string()).unwrap_or_default()),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(if note { t.faint } else { t.text })
                            .child(line.replace('\t', "    ")),
                    )
            });
            box_ = box_.child(
                div()
                    .when(i + 1 < parts.len(), |d| d.border_b_1())
                    .border_color(t.border)
                    .child(self.scroll_box(
                        &format!("read-{key}"),
                        false,
                        div().flex().flex_col().children(rows),
                    )),
            );
        }
        box_.into_any_element()
    }

    /// A file's or folder's header in an opened read: its icon and path,
    /// which show it in Files, and its length; of several, a click on the
    /// rest opens or closes it.
    #[allow(clippy::too_many_arguments)]
    fn read_header(
        &self,
        call: &Call,
        i: usize,
        part: &ReadPart,
        open: bool,
        folds: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = part.path.to_string();
        let folder = part.folder;
        let tip = format!("Show {path} in Files");
        let (icon, name) = match folder {
            true => (
                line_icon("icons/folder-open.svg", t)
                    .size(px(12.))
                    .text_color(t.folder)
                    .into_any_element(),
                format!("{}/", path.trim_end_matches('/')),
            ),
            false => (file_icon::view(&path, px(12.), t.faint), path.clone()),
        };
        let group = SharedString::from(format!("read-{}-{i}", call.id));
        let key = format!("{}/{i}", call.id);
        let link = div()
            .id(SharedString::from(format!("read-{}-{i}-link", call.id)))
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .text_color(t.text)
            .cursor_pointer()
            .hover(|s| s.text_color(t.bright).underline())
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(icon)
            .child(Clipped::new(name).text().min_w_0())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(match folder {
                    true => WaxwingEvent::ShowFolder(path.clone()),
                    false => WaxwingEvent::ShowFile(path.clone()),
                })
            }));
        let length = part.lines.map(|n| match n {
            1 => "1 line".to_string(),
            n => format!("{n} lines"),
        });
        div()
            .id(group.clone())
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(3.))
            .bg(t.chrome)
            .when(i > 0, |d| d.border_t_1())
            .when(open, |d| d.border_b_1())
            .border_color(t.border)
            .when(folds, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx)))
            })
            .child(link)
            .when(folds, |d| d.child(chevron(&group, open, t)))
            .child(div().flex_1())
            .when_some(length, |d, length| {
                d.child(div().flex_none().text_color(t.faint).child(length))
            })
            .into_any_element()
    }

    /// An opened call as it went: the input the model sent and the answer
    /// it got, whole, each in a box that scrolls.
    fn raw_detail(&self, call: &Call, error: bool, text: &str, t: &Theme) -> AnyElement {
        let input = serde_json::to_string_pretty(call.input).unwrap_or_default();
        let section =
            |label: &'static str, key: String, body: &str, color: gpui::Hsla| {
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(3.))
                            .bg(t.chrome)
                            .border_b_1()
                            .border_color(t.border)
                            .text_color(t.faint)
                            .child(label),
                    )
                    .child(
                        self.scroll_box(
                            &key,
                            false,
                            div().flex().flex_col().text_color(color).children(
                                body.lines().map(|l| div().child(l.replace('\t', "    "))),
                            ),
                        ),
                    )
            };
        div()
            .ml(px(20.))
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .text_size(px(11.5))
            .font_family(crate::theme::mono())
            .child(section(
                "Input",
                format!("raw-in-{}", call.id),
                &input,
                t.text,
            ))
            .child(div().border_t_1().border_color(t.border).child(section(
                if error { "Output, an error" } else { "Output" },
                format!("raw-out-{}", call.id),
                text,
                if error { t.error } else { t.text },
            )))
            .into_any_element()
    }

    /// `content` in a box that grows to `BOX_HEIGHT` and then scrolls, with
    /// a scrollbar; it starts at its end if `bottom`. Where it's scrolled
    /// to is kept, by `key`, while the view is.
    fn scroll_box(&self, key: &str, bottom: bool, content: Div) -> Div {
        let handle = (self.scrolls.borrow_mut())
            .entry(key.to_string())
            .or_insert_with(|| {
                let handle = ScrollHandle::new();
                if bottom {
                    handle.scroll_to_bottom();
                }
                handle
            })
            .clone();
        let (look, hold) = crate::scroll::own_wheel(&handle);
        div()
            .relative()
            .child(
                div()
                    .id(SharedString::from(format!("box-{key}")))
                    .max_h(px(BOX_HEIGHT))
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .on_scroll(hold)
                    // Clear of the scrollbar drawn over the right edge.
                    .child(content.pl(px(8.)).pr(px(18.)).py(px(6.)).on_scroll(look)),
            )
            .child(Scrollbar::vertical(&handle).id(SharedString::from(format!("bar-{key}"))))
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

    /// The button back to the transcript's end, while it's scrolled up from
    /// there, with a dot once something has come in below.
    fn to_end(&self, unseen: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("waxwing-to-end")
            .absolute()
            .right(px(22.))
            .bottom(px(10.))
            .size(px(28.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .text_color(t.text)
            .cursor_pointer()
            .hover(|s| s.bg(t.hover).text_color(t.bright))
            .tooltip(|window, cx| Tooltip::new("Scroll to the end").build(window, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                this.scroll.scroll_to_bottom();
                this.unseen = false;
                cx.notify();
            }))
            .child(
                gpui::svg()
                    .path("icons/arrow-down.svg")
                    .size(px(14.))
                    .text_color(t.text),
            )
            .when(unseen, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-2.))
                        .right(px(-2.))
                        .size(px(9.))
                        .rounded_full()
                        .bg(t.accent)
                        .border_2()
                        .border_color(t.bg),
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
        for piece in pieces(&self.transcript) {
            match piece {
                Piece::Prompt(entry) => {
                    if let Some(row) = self.entry(entry, &t, cx) {
                        rows.push(row);
                    }
                }
                Piece::Block(entry, i, block) => {
                    if let Some(row) = self.block(entry, i, block, &t, cx) {
                        rows.push(row);
                    }
                }
                Piece::Calls(calls) => rows.push(self.calls(&calls, &results, &t, cx)),
                Piece::Sent(text) => rows.push(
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
        let at_end = self.at_end();
        if at_end {
            self.unseen = false;
        }
        let unseen = self.unseen;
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
                                    // The scrollbar is drawn over the text's
                                    // right edge: room for it, and 4px more.
                                    .pl(px(10.))
                                    .pr(px(20.))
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
                    .when(!at_end, |d| d.child(self.to_end(unseen, &t, cx)))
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

/// What a tool did, on its line.
fn done_verb(name: &str) -> &'static str {
    match name {
        waxwing_tools::READ => "Read",
        waxwing_tools::SEARCH => "Searched for",
        waxwing_tools::EDIT => "Edited",
        waxwing_tools::SHELL => "Ran",
        waxwing_tools::TODO => "Planned",
        _ => "Used a tool",
    }
}

fn tool_icon(name: &str) -> &'static str {
    match name {
        waxwing_tools::READ => "icons/book-open.svg",
        waxwing_tools::SEARCH => "icons/search.svg",
        waxwing_tools::EDIT => "icons/pencil.svg",
        waxwing_tools::SHELL => "icons/square-terminal.svg",
        waxwing_tools::TODO => "icons/list-todo.svg",
        _ => "icons/wrench.svg",
    }
}

/// What tool calls in a row did, in the order they first did each:
/// "Read 3 files, searched 1 time". A read's folders are counted apart,
/// once its answer has said which they are.
fn group_summary(calls: &[Call], results: &HashMap<&str, (bool, &str)>) -> String {
    let mut folders: HashSet<&str> = HashSet::new();
    for call in calls.iter().filter(|c| c.name == waxwing_tools::READ) {
        let read = results.get(call.id).map(|(_, text)| folders_read(text));
        for file in call.files {
            let path = file.trim_end_matches('/');
            if file == "." || read.as_ref().is_some_and(|r| r.contains(path)) {
                folders.insert(file);
            }
        }
    }
    let mut kinds: Vec<(&str, usize, HashSet<&str>)> = Vec::new();
    for call in calls {
        let kind = match kinds.iter_mut().find(|(k, ..)| *k == call.name) {
            Some(kind) => kind,
            None => {
                kinds.push((call.name, 0, HashSet::new()));
                kinds.last_mut().expect("just pushed")
            }
        };
        kind.1 += 1;
        kind.2.extend(call.files.iter().map(String::as_str));
    }
    let count = |n: usize, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    let parts: Vec<String> = (kinds.iter())
        .map(|(name, used, files)| {
            // A read or an edit without a file named counts as one.
            let files = if files.is_empty() { *used } else { files.len() };
            match *name {
                waxwing_tools::READ => {
                    let dirs = (call_files(calls, name).iter())
                        .filter(|f| folders.contains(*f))
                        .count();
                    match (files - dirs, dirs) {
                        (_, 0) => format!("read {}", count(files, "file", "files")),
                        (0, d) => format!("read {}", count(d, "folder", "folders")),
                        (f, d) => format!(
                            "read {} and {}",
                            count(f, "file", "files"),
                            count(d, "folder", "folders")
                        ),
                    }
                }
                waxwing_tools::EDIT => format!("edited {}", count(files, "file", "files")),
                waxwing_tools::SEARCH => format!("searched {}", count(*used, "time", "times")),
                waxwing_tools::SHELL => format!("ran {}", count(*used, "command", "commands")),
                waxwing_tools::TODO => "updated the plan".to_string(),
                _ => format!("used {}", count(*used, "tool", "tools")),
            }
        })
        .collect();
    let text = parts.join(", ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => text,
    }
}

/// The files the calls of one tool named, each once.
fn call_files<'a>(calls: &[Call<'a>], name: &str) -> Vec<&'a str> {
    let mut files: Vec<&str> = Vec::new();
    for file in calls
        .iter()
        .filter(|c| c.name == name)
        .flat_map(|c| c.files)
    {
        if !files.contains(&file.as_str()) {
            files.push(file);
        }
    }
    files
}

/// What came of a call, on the right of its line.
#[derive(Debug, PartialEq)]
enum Outcome {
    Running,
    /// Said in a word or two, and whether it went wrong.
    Said(String, bool),
    /// An edit's lines added and taken out.
    Changed(usize, usize),
}

fn outcome(name: &str, result: Option<&(bool, &str)>) -> Outcome {
    let Some((error, text)) = result else {
        return Outcome::Running;
    };
    let said = |text: String| Outcome::Said(text, *error);
    match name {
        waxwing_tools::SHELL if *error => {
            let last = text.lines().last().unwrap_or_default();
            match last.strip_prefix("[exit status ") {
                Some(code) => said(format!("exit {}", code.trim_end_matches(']'))),
                None if last == "[ended by a signal]" => said("stopped".into()),
                None => said("failed".into()),
            }
        }
        _ if *error => said("failed".into()),
        waxwing_tools::READ => {
            let (files, folders) = read_counts(text);
            let count = |n: usize, one: &str, many: &str| match n {
                1 => format!("1 {one}"),
                n => format!("{n} {many}"),
            };
            match (files, folders) {
                (1, 0) => (text.lines())
                    .find_map(|l| {
                        l.strip_prefix("== ")?
                            .rsplit_once(" (")?
                            .1
                            .strip_suffix(" lines) ==")
                    })
                    .map_or_else(|| said(String::new()), |n| said(format!("{n} lines"))),
                (0, 0) => said(String::new()),
                (0, n) => said(count(n, "folder", "folders")),
                (n, 0) => said(count(n, "file", "files")),
                (f, d) => said(format!(
                    "{}, {}",
                    count(f, "file", "files"),
                    count(d, "folder", "folders")
                )),
            }
        }
        waxwing_tools::SEARCH if text.starts_with("No matches") => said("no matches".into()),
        waxwing_tools::SEARCH => {
            let n = (text.lines())
                .filter(|l| !l.trim().is_empty() && !l.starts_with('['))
                .count();
            said(match n {
                1 => "1 match".into(),
                n => format!("{n} matches"),
            })
        }
        waxwing_tools::EDIT => {
            let (mut added, mut removed) = (0, 0);
            for line in text.lines() {
                match line.as_bytes() {
                    [b'+', b'+', b'+', ..] | [b'-', b'-', b'-', ..] => {}
                    [b'+', ..] => added += 1,
                    [b'-', ..] => removed += 1,
                    _ => {}
                }
            }
            Outcome::Changed(added, removed)
        }
        _ => said(String::new()),
    }
}

/// The most chips a call's line shows; the rest are counted.
const CHIPS: usize = 3;

/// The files' headers in a read's answer, `== path (N lines) ==`, or
/// `== path/ ==` for a folder.
fn read_headers(text: &str) -> impl Iterator<Item = &str> {
    (text.lines()).filter_map(|l| l.strip_prefix("== ")?.strip_suffix(" =="))
}

/// The folders a read listed, by their paths.
fn folders_read(text: &str) -> HashSet<&str> {
    read_headers(text)
        .filter_map(|h| h.strip_suffix('/'))
        .collect()
}

/// How many files and folders a read's answer has.
fn read_counts(text: &str) -> (usize, usize) {
    let folders = read_headers(text).filter(|h| h.ends_with('/')).count();
    (read_headers(text).count() - folders, folders)
}

/// A file or folder in a read's answer.
#[derive(Debug, PartialEq)]
struct ReadPart<'a> {
    path: &'a str,
    folder: bool,
    /// How long the file is, as its header says.
    lines: Option<usize>,
    /// Its lines, numbered where they're the file's, and a folder's
    /// entries or a note unnumbered.
    body: Vec<(Option<usize>, &'a str)>,
}

/// A read's answer, a part for each header: `== path (N lines) ==` before a
/// file's numbered lines, `== path/ ==` before a folder's entries, and
/// `== path ==` before a note of why it wasn't read.
fn read_parts(text: &str) -> Vec<ReadPart<'_>> {
    let mut parts: Vec<ReadPart> = Vec::new();
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("== ").and_then(|l| l.strip_suffix(" ==")) {
            let (path, lines) = match header.rsplit_once(" (") {
                Some((path, n)) => match n.strip_suffix(" lines)").and_then(|n| n.parse().ok()) {
                    Some(n) => (path, Some(n)),
                    None => (header, None),
                },
                None => (header, None),
            };
            let folder = path.ends_with('/');
            let path = match path.trim_end_matches('/') {
                "" | "." => ".",
                path => path.strip_prefix("./").unwrap_or(path),
            };
            parts.push(ReadPart {
                path,
                folder,
                lines,
                body: Vec::new(),
            });
            continue;
        }
        let Some(part) = parts.last_mut() else {
            continue;
        };
        let numbered =
            (line.split_once('\t')).and_then(|(n, rest)| Some((n.trim().parse().ok()?, rest)));
        match numbered {
            Some((n, rest)) => part.body.push((Some(n), rest)),
            None if line.trim().is_empty() => {}
            None => part.body.push((None, line.trim_end())),
        }
    }
    parts
}

/// Each file's name on its chip: the last part of its path, with as many
/// folders before it as tell it from the call's others of that name.
fn chip_labels(files: &[String]) -> Vec<String> {
    let parts: Vec<Vec<&str>> = (files.iter())
        .map(|f| f.trim_end_matches('/').split('/').collect())
        .collect();
    (parts.iter())
        .map(|mine| {
            let mut n = 1;
            while n < mine.len()
                && parts.iter().any(|other| {
                    !std::ptr::eq(other, mine)
                        && other.len() >= n
                        && other[other.len() - n..] == mine[mine.len() - n..]
                })
            {
                n += 1;
            }
            mine[mine.len().saturating_sub(n)..].join("/")
        })
        .collect()
}

/// A line that folds open: the whole width, lit on hover, its fold mark
/// shown on hover and while it's open.
fn fold_line(group: SharedString, t: &Theme) -> Stateful<Div> {
    div()
        .id(group.clone())
        .group(group)
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .px(px(4.))
        .mx(px(-4.))
        .py(px(1.))
        .rounded(px(4.))
        .text_size(px(12.5))
        .text_color(t.muted)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover))
}

/// A line's fold mark: ▸ on hover, ▾ while it's open.
fn chevron(group: &SharedString, open: bool, t: &Theme) -> Div {
    let path = match open {
        true => "icons/chevron-down.svg",
        false => "icons/chevron-right.svg",
    };
    div()
        .flex_none()
        .when(!open, |d| {
            d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
        })
        .child(gpui::svg().path(path).size(px(12.)).text_color(t.muted))
}

fn line_icon(path: &'static str, t: &Theme) -> gpui::Svg {
    gpui::svg()
        .path(path)
        .size(px(14.))
        .flex_none()
        .text_color(t.faint)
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
        // The lookout lists what it's doing: the call, not its result.
        assert_eq!(t.doing().as_deref(), Some("read a.py"));
        t.sent
            .push(("r1".into(), "**Now** fix it\n\nPlease".into()));
        assert_eq!(t.doing().as_deref(), Some("Now fix it"));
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
    fn counts_are_short() {
        assert_eq!(tokens(950), "950");
        assert_eq!(tokens(12_345), "12.3K");
        assert_eq!(tokens(1_250_000), "1.2M");
    }

    fn agent(id: &str, blocks: Vec<Block>) -> Entry {
        Entry {
            id: id.into(),
            role: Role::Agent,
            at: 0,
            blocks,
            steer: false,
        }
    }

    fn call(id: &str, name: &str, file: &str) -> Block {
        Block::ToolCall {
            id: id.into(),
            name: name.into(),
            input: json!({}),
            summary: file.into(),
            files: vec![file.into()],
        }
    }

    fn answer(id: &str, call: &str) -> Entry {
        let blocks = vec![Block::ToolResult {
            id: call.into(),
            error: false,
            text: "ok".into(),
        }];
        Entry {
            role: Role::User,
            ..agent(id, blocks)
        }
    }

    #[test]
    fn calls_in_a_row_are_one_group_over_the_agent_s_messages() {
        let mut t = Transcript::default();
        let say = |text: &str| Block::Text { text: text.into() };
        t.apply(opened(
            vec![
                text("u1", Role::User, "fix it"),
                agent("a1", vec![say("Looking."), call("c1", "read", "a.py")]),
                answer("u2", "c1"),
                agent(
                    "a2",
                    vec![call("c2", "read", "b.py"), call("c3", "search", "x")],
                ),
                answer("u3", "c2"),
                agent(
                    "a3",
                    vec![
                        Block::Thinking { text: " ".into() },
                        call("c4", "edit", "a.py"),
                    ],
                ),
                answer("u4", "c4"),
                agent("a4", vec![say("Done."), call("c5", "shell", "pytest")]),
            ],
            State::Running,
        ));
        let shape: Vec<String> = (pieces(&t).iter())
            .map(|p| match p {
                Piece::Prompt(e) => format!("prompt {}", e.id),
                Piece::Sent(text) => format!("sent {text}"),
                Piece::Block(e, i, _) => format!("block {}-{i}", e.id),
                Piece::Calls(calls) => {
                    let ids: Vec<&str> = calls.iter().map(|c| c.id).collect();
                    format!("calls {}", ids.join(" "))
                }
            })
            .collect();
        assert_eq!(
            shape,
            [
                "prompt u1",
                "block a1-0",
                "calls c1 c2 c3 c4",
                "block a4-0",
                "calls c5"
            ]
        );
        let Piece::Calls(calls) = &pieces(&t)[2] else {
            panic!("not calls");
        };
        assert_eq!(
            group_summary(calls, &HashMap::new()),
            "Read 2 files, searched 1 time, edited 1 file"
        );
    }

    #[test]
    fn a_call_s_line_says_what_came_of_it() {
        let said = |text: &str, bad| Outcome::Said(text.into(), bad);
        assert_eq!(outcome("shell", None), Outcome::Running);
        let failed = (true, "E   assert -5 == 0\n[exit status 1]");
        assert_eq!(outcome("shell", Some(&failed)), said("exit 1", true));
        assert_eq!(
            outcome("shell", Some(&(false, "ok\n[exit status 0]"))),
            said("", false)
        );
        let read = (false, "== shop/cart.py (80 lines) ==\n   1  import x\n");
        assert_eq!(outcome("read", Some(&read)), said("80 lines", false));
        let two = (false, "== a (1 lines) ==\nx\n\n== b (2 lines) ==\ny\n");
        assert_eq!(outcome("read", Some(&two)), said("2 files", false));
        let found = (false, "a.py:1:x\nb.py:4:x\n");
        assert_eq!(outcome("search", Some(&found)), said("2 matches", false));
        let none = (false, "No matches for x. ");
        assert_eq!(outcome("search", Some(&none)), said("no matches", false));
        let diff = "Written.\n\n--- a/x\n+++ b/x\n@@ -1 +1,2 @@\n-a\n+b\n+c\n";
        assert_eq!(
            outcome("edit", Some(&(false, diff))),
            Outcome::Changed(2, 1)
        );
        assert_eq!(
            outcome("edit", Some(&(true, "Nothing was written."))),
            said("failed", true)
        );
    }

    #[test]
    fn chips_tell_files_of_one_name_apart_and_know_folders() {
        let files: Vec<String> = ["packages/api/src", "packages/server/src", "a/b/x.rs", "."]
            .map(String::from)
            .into();
        assert_eq!(chip_labels(&files), ["api/src", "server/src", "x.rs", "."]);
        let same: Vec<String> = ["a/src/lib.rs", "b/src/lib.rs"].map(String::from).into();
        assert_eq!(chip_labels(&same), ["a/src/lib.rs", "b/src/lib.rs"]);
        let read = "== ./ ==\n.github/\nREADME.md\n\n== packages/api/src/ ==\nindex.ts\n\n== README.md (126 lines) ==\n1 x\n";
        let folders = folders_read(read);
        assert!(folders.contains(".") && folders.contains("packages/api/src"));
        assert!(!folders.contains("README.md"));
        assert_eq!(
            outcome("read", Some(&(false, read))),
            Outcome::Said("1 file, 2 folders".into(), false)
        );
        let calls = [
            Call {
                id: "r1",
                name: "read",
                input: &serde_json::Value::Null,
                summary: "",
                files: &files[..2],
            },
            Call {
                id: "r2",
                name: "read",
                input: &serde_json::Value::Null,
                summary: "",
                files: &files[2..],
            },
        ];
        let mut results = HashMap::new();
        results.insert(
            "r1",
            (
                false,
                "== packages/api/src/ ==\nx\n\n== packages/server/src/ ==\ny\n",
            ),
        );
        assert_eq!(group_summary(&calls, &results), "Read 1 file and 3 folders");
        assert_eq!(
            group_summary(&calls, &HashMap::new()),
            "Read 3 files and 1 folder"
        );
        assert_eq!(
            outcome("read", Some(&(false, "== src/ ==\na.ts\n"))),
            Outcome::Said("1 folder".into(), false)
        );
    }

    #[test]
    fn a_read_s_answer_is_a_part_a_file_numbered_and_a_part_a_folder() {
        let read = "== ./ ==\nshop/\n  cart.py\nREADME.md\n\n== README.md (126 lines) ==\n    1\t# Shop\n    2\t\n    3\tA small shop.\n\n== gone.py ==\n[doesn't read as text, or isn't there]\n";
        let parts = read_parts(read);
        let part = |path, folder, lines, body| ReadPart {
            path,
            folder,
            lines,
            body,
        };
        assert_eq!(
            parts,
            [
                part(
                    ".",
                    true,
                    None,
                    vec![(None, "shop/"), (None, "  cart.py"), (None, "README.md")]
                ),
                part(
                    "README.md",
                    false,
                    Some(126),
                    vec![
                        (Some(1), "# Shop"),
                        (Some(2), ""),
                        (Some(3), "A small shop.")
                    ]
                ),
                part(
                    "gone.py",
                    false,
                    None,
                    vec![(None, "[doesn't read as text, or isn't there]")]
                ),
            ]
        );
        assert_eq!(
            read_parts("== packages/api/src/ ==\nindex.ts\n")[0].path,
            "packages/api/src"
        );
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
