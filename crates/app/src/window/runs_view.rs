//! The lookout's Runs view: a field that starts a run from its first prompt,
//! and the workspace's runs, each with what its agent is doing and how its
//! pull request stands.

use super::*;
use crate::clipped::Clipped;
use crate::look::agent_icon;
use crate::menu::pressed;
use crate::workspace::{on_branch, pull_request_pending};
use gpui::{Animation, AnimationExt};
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Input, InputEvent, Textarea, TextareaState};

/// How many of a prompt's words name its branch, and how long the name gets.
const NAME_WORDS: usize = 5;
const NAME_MOST: usize = 40;

/// How long a start takes before it shows that it's under way.
const SLOW: Duration = Duration::from_millis(400);

/// A start under way.
#[derive(Clone, Copy)]
struct Busy {
    since: Instant,
    /// Its branch is being named; then its run is starting.
    naming: bool,
}

/// The field that starts a run, one for each workspace, kept while the app
/// runs so what's typed is there on the way back.
pub(super) struct FirstPrompt {
    prompt: Entity<TextareaState>,
    /// The new branch's name, if the user types one. It's named as the run
    /// starts otherwise.
    branch: Entity<InputState>,
    /// The agent picked, else the default.
    agent: Option<AgentKind>,
    picking: Dropdown,
    /// It says it's for the first run.
    first: bool,
    /// Its run is starting.
    busy: Option<Busy>,
    /// Its run started: the field empties at the next frame.
    sent: bool,
    /// The worktree made, with its branch, when its container then failed:
    /// tried again without making it twice.
    made: Option<(String, String)>,
    error: Option<String>,
    _heard: [gpui::Subscription; 2],
}

/// A branch's name from the first words of `prompt`, for when its agent gives
/// none; empty when it has none.
fn branch_from(prompt: &str) -> String {
    let mut name = String::new();
    let words = (prompt.split(|c: char| !c.is_alphanumeric() && c != '\''))
        .map(|w| w.replace('\'', "").to_lowercase())
        .filter(|w| !w.is_empty());
    for word in words.take(NAME_WORDS) {
        let long = name.chars().count() + word.chars().count() >= NAME_MOST;
        if long && !name.is_empty() {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.extend(word.chars().take(NAME_MOST));
    }
    name
}

impl Root {
    /// The active workspace's field, made at the first frame its Runs view
    /// shows, and emptied once its run has started.
    pub(super) fn show_first_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace().filter(|_| !self.overview) else {
            return;
        };
        if ws.run().is_none_or(|run| run.view != View::Runs) {
            return;
        }
        let (id, first) = (ws.id, ws.runs.len() == ws.pinned());
        let placeholder = match first {
            true => "What should the first run do?",
            false => "Start a run: what should it do?",
        };
        if let Some(field) = self.first_prompts.get_mut(&id) {
            let sent = std::mem::take(&mut field.sent);
            let other = std::mem::replace(&mut field.first, first) != first;
            if sent {
                (field.made, field.error) = (None, None);
                (field.branch).update(cx, |s, cx| s.set_value("", window, cx));
            }
            field.prompt.update(cx, |s, cx| {
                if sent {
                    s.set_value("", window, cx);
                }
                if other {
                    s.set_placeholder(placeholder, window, cx);
                }
            });
            return;
        }
        let prompt = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .auto_grow(2, 10)
                .placeholder(placeholder);
            state.set_submit_on_enter(true, cx);
            state
        });
        let branch = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("named as it starts")
                .validate(|name, _| start_run::is_branch_name(name))
        });
        let heard = move |root: &mut Self, event: &InputEvent, cx: &mut Context<Self>| match event {
            InputEvent::Change => {
                if let Some(field) = root.first_prompts.get_mut(&id) {
                    field.error = None;
                }
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => root.start_first_prompt(id, cx),
            _ => {}
        };
        let typed = cx.subscribe(&prompt, move |root, _, event, cx| heard(root, event, cx));
        let named = cx.subscribe(&branch, move |root, _, event, cx| heard(root, event, cx));
        let field = FirstPrompt {
            prompt,
            branch,
            agent: None,
            picking: Dropdown::default(),
            first,
            busy: None,
            sent: false,
            made: None,
            error: None,
            _heard: [typed, named],
        };
        self.first_prompts.insert(id, field);
    }

    /// What has the keys in the Runs view: its field, once made.
    pub(super) fn first_prompt_focus(&self, cx: &App) -> Option<FocusHandle> {
        let field = self.first_prompts.get(&self.workspace()?.id)?;
        Some(field.prompt.read(cx).focus_handle(cx))
    }

    /// Escape, with the field's list of agents open. Whether it was.
    pub(super) fn close_first_prompt_agents(&mut self) -> bool {
        let Some(id) = self.workspace().map(|ws| ws.id) else {
            return false;
        };
        (self.first_prompts.get_mut(&id)).is_some_and(|field| field.picking.close())
    }

    /// Starts the run typed in workspace `id`'s field: in a new worktree on a
    /// new branch from the checkout's, its container first in a devcontainer
    /// workspace. The lookout stays shown, the run in its list. The branch is
    /// first named by the run's agent if the user didn't.
    fn start_first_prompt(&mut self, id: u64, cx: &mut Context<Self>) {
        let default = self.default_agent.unwrap_or_default();
        let Some(ws) = self.workspaces.iter().find(|ws| ws.id == id) else {
            return;
        };
        let (host, path) = (ws.host.clone(), ws.path.clone());
        let base = on_branch(host.read(cx).branch(&path)).map(String::from);
        let Some(field) = (self.first_prompts.get_mut(&id)).filter(|f| f.busy.is_none()) else {
            return;
        };
        let prompt = field.prompt.read(cx).value().trim().to_string();
        if prompt.is_empty() {
            return;
        }
        let typed = field.branch.read(cx).value().trim().to_string();
        cx.notify();
        let Some(base) = base else {
            let e = "The checkout has no branch checked out, to start the new one from.";
            field.error = Some(e.into());
            return;
        };
        let agent = field.agent.unwrap_or(default);
        // One made before its container failed is the one, unless another
        // name's been typed since.
        let made = (field.made.clone()).filter(|(b, _)| typed.is_empty() || *b == typed);
        let naming = typed.is_empty() && made.is_none();
        field.error = None;
        field.busy = Some(Busy {
            since: Instant::now(),
            naming,
        });
        // Drawn again once it's slow enough to say so.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        let start = Start {
            prompt: Some(prompt.clone()),
            agent,
            quiet: true,
            branch: Some(typed.clone()),
        };
        if let Some((branch, folder)) = made {
            let branch = Some(branch);
            return self.first_prompt_in(id, folder, Start { branch, ..start }, cx);
        }
        if !naming {
            return self.first_prompt_on(id, typed, base, start, cx);
        }
        let fallback = branch_from(&prompt);
        let this = cx.entity().downgrade();
        host.update(cx, |host, cx| {
            host.name_branch(
                path,
                agent,
                prompt,
                fallback,
                move |result, cx| {
                    let _ = this.update(cx, |root, cx| {
                        let named = result.and_then(|name| match name.is_empty() {
                            true => Err("The new branch needs a name: type one.".into()),
                            false => Ok(name),
                        });
                        match named {
                            Ok(name) => root.first_prompt_on(id, name, base, start, cx),
                            Err(e) => root.first_prompt_started(id, Err(e), cx),
                        }
                    });
                },
                cx,
            )
        });
    }

    /// Its branch has a name: its worktree is made on it, from `base`.
    fn first_prompt_on(
        &mut self,
        id: u64,
        branch: String,
        base: String,
        mut start: Start,
        cx: &mut Context<Self>,
    ) {
        let Some(ws) = self.workspaces.iter().find(|ws| ws.id == id) else {
            return;
        };
        let (host, path) = (ws.host.clone(), ws.path.clone());
        if let Some(busy) = (self.first_prompts.get_mut(&id)).and_then(|f| f.busy.as_mut()) {
            busy.naming = false;
        }
        start.branch = Some(branch.clone());
        cx.notify();
        let this = cx.entity().downgrade();
        host.update(cx, |host, cx| {
            host.add_worktree(
                path,
                branch.clone(),
                Some(base),
                move |result, cx| {
                    let _ = this.update(cx, |root, cx| match result {
                        Ok(folder) => {
                            if let Some(field) = root.first_prompts.get_mut(&id) {
                                field.made = Some((branch, folder.clone()));
                            }
                            root.first_prompt_in(id, folder, start, cx)
                        }
                        Err(e) => root.first_prompt_started(id, Err(e), cx),
                    });
                },
                cx,
            )
        });
    }

    /// Its worktree is made, in `folder`: the run goes in it, or in its
    /// container.
    fn first_prompt_in(&mut self, id: u64, folder: String, start: Start, cx: &mut Context<Self>) {
        let credentials = self.container_defaults;
        let colors = Theme::get(cx).terminal;
        let Some(ws) = self.workspace_by_id(id) else {
            return;
        };
        if ws.devcontainer {
            return self.container_run(
                id,
                None,
                folder,
                credentials,
                start,
                cx,
                move |root, result, cx| root.first_prompt_started(id, result, cx),
            );
        }
        let place = ws.plain(&folder);
        ws.add_run(folder, place, start, colors, cx);
        self.first_prompt_started(id, Ok(()), cx);
    }

    /// The field's run started, or didn't: what was typed stays for another
    /// try.
    fn first_prompt_started(
        &mut self,
        id: u64,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = self.first_prompts.get_mut(&id) {
            field.busy = None;
            field.sent = result.is_ok();
            field.error = result.err();
        }
        self.save(cx);
        cx.notify();
    }

    /// The Runs view.
    pub(super) fn runs_view(&self, ws: &Workspace, t: &Theme, cx: &mut Context<Self>) -> Div {
        let rows: Vec<_> = (ws.runs.iter().enumerate().skip(ws.pinned()))
            .map(|(i, run)| self.runs_row(ws, i, run, t, cx).into_any_element())
            .chain((ws.pending.iter()).map(|p| pending_row(p, t).into_any_element()))
            .collect();
        let none = rows.is_empty().then(|| {
            div()
                .py(px(26.))
                .text_center()
                .text_color(t.muted)
                .child("No runs yet. Each gets a worktree, a branch and an agent of its own.")
        });
        let page = div()
            .id("runs-page")
            .size_full()
            .track_scroll(&self.runs_scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .px(px(18.))
            .py(px(16.))
            .child(
                div()
                    .w_full()
                    .max_w(px(900.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(self.first_prompt(ws, t, cx))
                    .children(rows)
                    .children(none),
            );
        div()
            .relative()
            .size_full()
            .child(page)
            .child(Scrollbar::vertical(&self.runs_scroll).id("runs-scrollbar"))
    }

    /// The field, and under it what its run starts with.
    fn first_prompt(&self, ws: &Workspace, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let id = ws.id;
        let field = self.first_prompts.get(&id)?;
        let host = ws.host.read(cx);
        let base = on_branch(host.branch(&ws.path)).unwrap_or("the checkout");
        let from = Clipped::new(format!("from {base}"));
        let empty = field.prompt.read(cx).value().trim().is_empty();
        let kind = field
            .agent
            .unwrap_or(self.default_agent.unwrap_or_default());
        let agent = div()
            .relative()
            .flex_none()
            .child(
                div()
                    .id("first-prompt-agent")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .text_color(t.muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover).text_color(t.text))
                    .on_click(cx.listener(move |this, ev, _, cx| {
                        if let Some(field) = this.first_prompts.get_mut(&id) {
                            field.picking.toggle((), pressed(ev));
                        }
                        cx.notify();
                    }))
                    .child(agent_icon(kind, 13., t))
                    .child(kind.name())
                    .child(div().text_color(t.faint).child("▾")),
            )
            .children((field.picking.is_open()).then(|| self.first_prompt_agents(ws, kind, t, cx)));
        let exists = div()
            .id("first-prompt-exists")
            .flex_shrink(1.)
            .min_w_0()
            .text_color(t.muted)
            .cursor_pointer()
            .hover(|s| s.text_color(t.text))
            .on_click(cx.listener(|this, _, window, cx| {
                this.new_run_that_exists(window, cx);
            }));
        let link = Clipped::new("A branch or worktree that exists…");
        let exists = exists.tooltip(link.tooltip()).child(link.text());
        let busy = field.busy.is_some();
        // A quick start says nothing: words there and gone are a flicker.
        let slow = field.busy.filter(|b| b.since.elapsed() >= SLOW);
        let label = match slow {
            Some(Busy { naming: true, .. }) => "Naming…",
            Some(_) => "Starting…",
            None => "Start",
        };
        // As wide for each of its words, so what's beside it stays put.
        let start = button(t, "first-prompt-start", label, true)
            .flex_none()
            .min_w(px(82.))
            .text_center();
        let start = match slow {
            Some(_) => start
                .with_animation(
                    "first-prompt-busy",
                    Animation::new(Duration::from_millis(1000)).repeat(),
                    |b, delta| b.opacity(0.35 + 0.65 * (1. - (delta * 2. - 1.).abs())),
                )
                .into_any_element(),
            None if busy || empty => start.opacity(0.5).into_any_element(),
            None => start
                .on_click(cx.listener(move |this, _, _, cx| this.start_first_prompt(id, cx)))
                .into_any_element(),
        };
        let foot = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .pl(px(12.))
            .pr(px(8.))
            .py(px(6.))
            .border_t_1()
            .border_color(t.border)
            .text_size(px(12.5))
            .child(
                div()
                    .flex_1()
                    .min_w(px(190.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .font_family(theme::mono())
                    .text_color(t.muted)
                    .child(div().flex_none().child("+"))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(110.))
                            .max_w(px(300.))
                            .text_color(t.text)
                            .child(
                                Input::new(&field.branch)
                                    .appearance(false)
                                    .small()
                                    .text_size(px(12.5))
                                    .px_0()
                                    .disabled(busy),
                            ),
                    )
                    .child(from.el("first-prompt-from").max_w(px(160.))),
            )
            .child(
                // On a line of its own when the window is too narrow for both.
                div()
                    .min_w_0()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(agent)
                    .child(exists)
                    .child(start),
            );
        let starting = (field.busy.is_some_and(|b| !b.naming) && ws.devcontainer).then(|| {
            div()
                .text_color(t.muted)
                .child("Starting its container: the first time can take a few minutes.")
        });
        let error = field
            .error
            .clone()
            .map(|e| div().text_color(t.error).child(e));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .mb(px(6.))
                .text_size(px(12.5))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .bg(t.chrome)
                        .border_1()
                        .border_color(t.border)
                        .rounded(px(8.))
                        .child(
                            div()
                                .px(px(4.))
                                .py(px(6.))
                                .text_size(px(14.))
                                .text_color(t.bright)
                                .child(
                                    Textarea::new(&field.prompt)
                                        .appearance(false)
                                        .disabled(busy),
                                ),
                        )
                        .child(foot),
                )
                .children(starting)
                .children(error),
        )
    }

    /// The agents the field's run can have, those the host lacks grayed out.
    fn first_prompt_agents(
        &self,
        ws: &Workspace,
        on: AgentKind,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = ws.id;
        let mut menu = div()
            .min_w(px(150.))
            .p(px(4.))
            .flex()
            .flex_col()
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(8.))
            .shadow_lg()
            .text_size(px(12.5))
            .occlude()
            .on_mouse_down_out(cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if let Some(field) = this.first_prompts.get_mut(&id) {
                    field.picking.press_outside(ev);
                }
                cx.notify();
            }));
        for (i, kind) in AgentKind::ALL.into_iter().enumerate() {
            let missing = agents::missing(Some(&ws.host), kind, cx);
            menu = menu.child(
                div()
                    .id(SharedString::from(format!("first-prompt-agent-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(5.))
                    .text_color(if kind == on { t.bright } else { t.text })
                    .when(kind == on, |d| d.bg(t.select))
                    .when(missing, |d| d.opacity(0.4))
                    .when(!missing, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(t.hover).text_color(t.bright))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(field) = this.first_prompts.get_mut(&id) {
                                    field.agent = Some(kind);
                                    field.picking.close();
                                }
                                cx.notify();
                            }))
                    })
                    .child(agent_icon(kind, 13., t))
                    .child(kind.name()),
            );
        }
        let card = anchored()
            .offset(gpui::point(px(0.), px(3.)))
            .snap_to_window_with_margin(px(8.))
            .child(menu);
        div()
            .absolute()
            .left_0()
            .bottom_0()
            .child(deferred(card))
            .into_any_element()
    }

    /// The new-run dialog on a branch that exists, with what's typed in the
    /// field as its first prompt.
    fn new_run_that_exists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = (self.workspace())
            .and_then(|ws| self.first_prompts.get(&ws.id))
            .filter(|field| field.busy.is_none())
            .map(|field| {
                (
                    field.prompt.read(cx).value().trim().to_string(),
                    field.agent,
                )
            });
        self.open_new_run(window, cx);
        if let Some(dialog) = &mut self.new_run {
            // Its branches are fetched once they're listed.
            dialog.setup = new_run::Setup::Branch;
            if let Some((prompt, agent)) = typed {
                dialog.prompt = Some(prompt).filter(|p| !p.is_empty());
                dialog.agent = agent.unwrap_or(dialog.agent);
            }
        }
    }

    /// The new-run dialog's run has started: it closes, and the field whose
    /// prompt it took empties.
    pub(super) fn new_run_started(&mut self) {
        let Some(dialog) = self.new_run.take() else {
            return;
        };
        if dialog.prompt.is_some()
            && let Some(ws) = self.workspaces.get(dialog.ws)
            && let Some(field) = self.first_prompts.get_mut(&ws.id)
        {
            field.sent = true;
        }
    }

    /// One of the workspace's runs: its state, name and what its agent is
    /// doing, and its pull request. A click shows it.
    fn runs_row(
        &self,
        ws: &Workspace,
        i: usize,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (state, since) = run.state(cx);
        let name = Clipped::new(ws.run_name(run));
        let doing = run.doing(cx).map(Clipped::new);
        let branch = ws.host.read(cx).branch(&run.path);
        let pull = match ws.pull_request(&run.path, cx) {
            Some(pr) => div()
                .flex()
                .justify_end()
                .gap(px(6.))
                .child(format!("#{}", pr.number))
                .children(stack::pull_request_marks(pr, t)),
            None if pull_request_pending(ws.pull_requests.get(&run.path), branch) => div(),
            None => div().text_color(t.faint).child("no pull request"),
        };
        let says = match since {
            Some(at) => format!("{} · {}", state.label(), super::ago(at)),
            None => state.label().to_string(),
        };
        row(t, format!("runs-row-{i}"))
            .cursor_pointer()
            .hover(|s| s.bg(t.hover))
            .on_click(cx.listener(move |this, _, window, cx| this.select_run(i, window, cx)))
            .child(state_dot(t, state))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                name.el(SharedString::from(format!("runs-name-{i}")))
                                    .font_family(theme::mono())
                                    .text_color(t.bright),
                            )
                            .children(self.close_mark(ws, run, "runs", t)),
                    )
                    .children(doing.map(|doing| {
                        doing
                            .el(SharedString::from(format!("runs-doing-{i}")))
                            .text_color(t.muted)
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .text_right()
                    .child(pull)
                    .child(div().text_color(t.muted).child(says)),
            )
    }
}

/// A row of the list, its box.
fn row(t: &Theme, id: String) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(14.))
        .py(px(9.))
        .border_1()
        .border_color(t.border)
        .rounded(px(6.))
        .text_size(px(12.5))
}

/// A run waiting on its container.
fn pending_row(p: &crate::workspace::Pending, t: &Theme) -> impl IntoElement {
    let name = p.path.rsplit('/').next().unwrap_or("").to_string();
    let (says, color) = match &p.error {
        None => ("Starting its container…".to_string(), t.muted),
        Some(e) => (format!("Its container didn't start: {e}"), t.error),
    };
    row(t, format!("runs-pending-{}", p.id))
        .child(state_dot(t, RunState::Idle))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_family(theme::mono())
                        .text_color(t.bright)
                        .child(name),
                )
                .child(
                    Clipped::new(says)
                        .el(SharedString::from(format!("runs-pending-says-{}", p.id)))
                        .text_color(color),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_is_named_by_the_prompts_first_words() {
        assert_eq!(
            branch_from("Fix the typo in README.md, and its link"),
            "fix-the-typo-in-readme"
        );
        assert_eq!(branch_from("  It doesn't\nwrap"), "it-doesnt-wrap");
        assert_eq!(branch_from("--- ?"), "");
        let long = branch_from("internationalization considerations everywhere throughout");
        assert_eq!(long, "internationalization-considerations");
        assert_eq!(branch_from(&"x".repeat(90)).len(), NAME_MOST);
        for prompt in ["Fix the total", "-rf /", "Größe prüfen", "what's `@{1}`..?"] {
            assert!(start_run::is_branch_name(&branch_from(prompt)), "{prompt}");
        }
    }
}
