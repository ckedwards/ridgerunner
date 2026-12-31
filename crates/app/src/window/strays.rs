//! What changed in a locked lookout's checkout after all, by a command or
//! outside the app: a bar over the lookout says so, and offers a way out
//! that loses nothing. The changes, or the branch checked out, move to a run
//! of their own, or go, once the user has seen what goes.

use super::*;
use crate::field::Field;
use crate::workspace::on_branch;
use gpui_kit::component::scroll::Scrollbar;
use std::rc::Rc;

/// How long changes have to stay before the bar says so: a fast-forward, or
/// a command that cleans up after itself, leaves none.
const SETTLED: Duration = Duration::from_millis(600);

/// A lookout's checkout, watched for changes.
pub(super) struct Watched {
    host: Entity<Host>,
    path: String,
    files: Vec<String>,
    looking: bool,
    again: bool,
}

impl Watched {
    fn new(host: Entity<Host>, path: String, cx: &mut Context<Self>) -> Self {
        Host::watch(&host, path.clone(), cx, |this, cx| this.look(cx));
        let mut this = Self {
            host,
            path,
            files: Vec::new(),
            looking: false,
            again: false,
        };
        this.look(cx);
        this
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.looking, true) {
            self.again = true;
            return;
        }
        self.ask(false, cx);
    }

    /// Asks what's changed. The first changes since there were none are only
    /// told once they've been there for a while.
    fn ask(&mut self, sure: bool, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let path = self.path.clone();
        self.host.update(cx, |h, _| {
            h.changes(path, proto::Mode::Uncommitted, None, move |result, cx| {
                let _ = this.update(cx, |this, cx| {
                    let files: Vec<String> = (result.into_iter())
                        .flat_map(|set| set.files)
                        .map(|f| f.path)
                        .collect();
                    if !sure && this.files.is_empty() && !files.is_empty() {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(SETTLED).await;
                            let _ = this.update(cx, |this, cx| this.ask(true, cx));
                        })
                        .detach();
                        return;
                    }
                    this.looking = false;
                    if this.files != files {
                        this.files = files;
                        cx.notify();
                    }
                    if std::mem::take(&mut this.again) {
                        this.look(cx);
                    }
                });
            })
        });
    }
}

/// What's asked, or under way.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// The changes to a run on a new branch.
    Move,
    /// The branch checked out, and any changes, to a run.
    MoveBranch,
    Discard,
    /// The checkout to its default branch.
    Back,
    /// A repository just added isn't on its default branch: whether that one
    /// moves to a run, or the lookout starts unlocked.
    Added {
        leave: bool,
    },
}

/// The bar's dialog. What needs no question has none, until it fails.
pub(super) struct Clearing {
    ws: u64,
    what: What,
    /// The branch checked out.
    branch: Option<String>,
    name: Field,
    /// What's changed, as `ridged` found when asked for this.
    found: Option<proto::Strays>,
    scroll: ScrollHandle,
    busy: bool,
    error: Option<String>,
}

impl Clearing {
    fn shown(&self) -> bool {
        self.error.is_some() || !matches!(self.what, What::MoveBranch | What::Back)
    }

    /// Whether its button does anything yet.
    fn ready(&self) -> bool {
        !self.busy
            && match self.what {
                What::Move => !self.name.text.trim().is_empty(),
                What::Discard => self.found.is_some(),
                What::Added { .. } => true,
                What::MoveBranch | What::Back => false,
            }
    }
}

/// What the bar says: the text, and the files after it.
#[derive(Debug, PartialEq)]
struct Says {
    text: String,
    files: String,
    /// The branch it's on isn't `trunk`: on another, or on none.
    off: bool,
}

/// What to say of a checkout on `branch`, none when that isn't known, whose
/// default branch is `trunk`, with `files` changed: nothing when it's as it
/// should be.
fn says(branch: Option<&str>, trunk: Option<&str>, files: &[String]) -> Option<Says> {
    let count = match files.len() {
        1 => "1 file changed".into(),
        n => format!("{n} files changed"),
    };
    let names = files.join(", ");
    if let (Some(branch), Some(trunk)) = (branch, trunk)
        && branch != trunk
    {
        let on = on_branch(Some(branch)).unwrap_or("no branch");
        let with = match files.is_empty() {
            true => ".".into(),
            false => format!(", with {count}:"),
        };
        return Some(Says {
            text: format!("This checkout is on {on}, not {trunk}{with}"),
            files: names,
            off: true,
        });
    }
    (!files.is_empty()).then(|| Says {
        text: format!("{count} here, where nothing is written:"),
        files: names,
        off: false,
    })
}

impl Root {
    /// Watches each lookout's checkout, and stops for those gone.
    pub(super) fn watch_strays(&mut self, cx: &mut Context<Self>) {
        for ws in &self.workspaces {
            if ws.lookout().is_none() || self.strays.contains_key(&ws.id) {
                continue;
            }
            let (host, path) = (ws.host.clone(), ws.path.clone());
            let watched = cx.new(|cx| Watched::new(host, path, cx));
            let seen = cx.observe(&watched, |_, _, cx| cx.notify());
            self.strays.insert(ws.id, (watched, seen));
        }
        self.ask_added(cx);
    }

    /// Asks about a repository just added that isn't on its default branch,
    /// once both are known.
    fn ask_added(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.just_added else {
            return;
        };
        let Some(ws) = (self.workspaces.iter()).find(|ws| ws.id == id && ws.lookout().is_some())
        else {
            self.just_added = None;
            return;
        };
        let branch = ws.host.read(cx).branch(&ws.path).map(String::from);
        let trunk = match self.trunk_of(id) {
            Ok(trunk) => trunk,
            // It couldn't be told, so there's nothing to ask.
            Err(false) => return self.just_added = None,
            Err(true) => return,
        };
        let Some(branch) = branch else {
            return;
        };
        self.just_added = None;
        // On no branch there's none to move: the bar says so.
        if branch != trunk && on_branch(Some(&branch)).is_some() {
            self.clear_strays(id, What::Added { leave: false }, cx);
        }
    }

    /// The bar over a locked lookout that isn't as it should be.
    pub(super) fn strays_bar(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if ws.unlocked || !ws.is_lookout(run.id) {
            return None;
        }
        let id = ws.id;
        let (watched, _) = self.strays.get(&id)?;
        let branch = ws.host.read(cx).branch(&ws.path).map(String::from);
        let trunk = self.trunk_of(id).ok();
        let says = says(branch.as_deref(), trunk.as_deref(), &watched.read(cx).files)?;
        let changed = !says.files.is_empty();
        let busy = (self.clearing.as_ref()).is_some_and(|c| c.ws == id && c.busy);
        let link = |name: &'static str, label: String, color: Hsla| {
            div()
                .id(name)
                .flex_none()
                .px(px(6.))
                .cursor_pointer()
                .text_color(color)
                .hover(|s| s.text_color(t.bright))
                .child(label)
        };
        let act = |what: What| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.clear_strays(id, what, cx)
            })
        };
        let mut links = Vec::new();
        if says.off {
            links.push(match on_branch(branch.as_deref()) {
                Some(_) => link("strays-move", "Move it to a run".into(), t.accent)
                    .on_click(act(What::MoveBranch)),
                None => link("strays-move", "Move to a new run".into(), t.accent)
                    .on_click(act(What::Move)),
            });
        } else {
            links.push(
                link("strays-move", "Move to a new run".into(), t.accent).on_click(act(What::Move)),
            );
        }
        if changed {
            links.push(link("strays-show", "Show".into(), t.text).on_click(
                cx.listener(move |this, _, window, cx| this.show_strays(id, window, cx)),
            ));
        }
        match says.off {
            true => links.extend(trunk.map(|trunk| {
                link("strays-back", format!("Back to {trunk}"), t.text).on_click(act(What::Back))
            })),
            false => links.push(
                link("strays-discard", "Discard…".into(), t.text).on_click(act(What::Discard)),
            ),
        }
        let (text, files) = (Clipped::new(says.text), Clipped::new(says.files));
        Some(
            div()
                .flex_none()
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(12.))
                .pr(px(6.))
                .text_size(px(12.5))
                .bg(t.input.opacity(0.12))
                .border_b_1()
                .border_color(t.input.opacity(0.4))
                .child(
                    div()
                        .id("strays-text")
                        .flex()
                        .min_w_0()
                        .text_color(t.bright)
                        .tooltip(text.tooltip())
                        .child(text.shortening(px(120.))),
                )
                .child(files.el("strays-files").flex_1().text_color(t.text))
                .map(|d| match busy {
                    true => d.child(
                        div()
                            .flex_none()
                            .px(px(6.))
                            .text_color(t.muted)
                            .child("Working…"),
                    ),
                    false => d.children(links),
                }),
        )
    }

    /// Shows a lookout's changes.
    fn show_strays(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspace_by_id(id) {
            if let Some(run) = ws.run() {
                (run.changes).update(cx, |v, cx| v.set_mode(proto::Mode::Uncommitted, cx));
            }
            ws.select_view(View::Changes);
        }
        self.select_view(View::Changes, window, cx);
    }

    /// Begins `what`: with its question, or at once when it has none.
    fn clear_strays(&mut self, id: u64, what: What, cx: &mut Context<Self>) {
        if self.clearing.as_ref().is_some_and(|c| c.busy) {
            return;
        }
        let Some(ws) = self.workspaces.iter().find(|ws| ws.id == id) else {
            return;
        };
        let (host, path) = (ws.host.clone(), ws.path.clone());
        let branch = on_branch(host.read(cx).branch(&path)).map(String::from);
        self.clearing = Some(Clearing {
            ws: id,
            what,
            branch,
            name: Field::new("", "new-branch").allowing(start_run::is_branch_name),
            found: None,
            scroll: ScrollHandle::new(),
            busy: false,
            error: None,
        });
        cx.notify();
        if matches!(what, What::MoveBranch | What::Back) {
            return self.go_clear(cx);
        }
        let this = cx.entity().downgrade();
        host.update(cx, |h, _| {
            h.strays(path, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    let Some(c) = (root.clearing.as_mut()).filter(|c| c.ws == id && !c.busy) else {
                        return;
                    };
                    match result {
                        Ok(found) => c.found = Some(found),
                        // What can't move now could later: only said.
                        Err(e) => c.error = Some(e),
                    }
                    cx.notify();
                });
            })
        });
    }

    /// Does what's asked.
    fn go_clear(&mut self, cx: &mut Context<Self>) {
        let trunk_known = (self.clearing.as_ref()).is_some_and(|c| self.trunk_of(c.ws).is_ok());
        let Some(c) = self.clearing.as_mut().filter(|c| !c.busy) else {
            return;
        };
        let id = c.ws;
        if let What::Added { leave } = c.what {
            if leave {
                self.clearing = None;
                self.refocus = true;
                return self.set_unlocked(id, true, cx);
            }
            c.what = What::MoveBranch;
        }
        let new = c.what == What::Move;
        let branch = match new {
            true => Some(c.name.text.trim().to_string()),
            false => c.branch.clone(),
        };
        let discard = match c.what {
            What::Discard => match &c.found {
                Some(found) => Some(found.tree.clone()),
                None => return,
            },
            _ => None,
        };
        if new && branch.as_deref() == Some("") {
            c.error = Some("The new branch needs a name.".into());
            return cx.notify();
        }
        (c.busy, c.error) = (true, None);
        let moves = matches!(c.what, What::Move | What::MoveBranch);
        let Some(ws) = self.workspaces.iter().find(|ws| ws.id == id) else {
            self.clearing = None;
            return;
        };
        let (host, path) = (ws.host.clone(), ws.path.clone());
        let this = cx.entity().downgrade();
        host.update(cx, |h, cx| match (moves, branch) {
            (true, Some(branch)) => {
                let name = branch.clone();
                h.move_strays(
                    path,
                    branch,
                    new,
                    move |result, cx| {
                        let _ = this.update(cx, |root, cx| match result {
                            Ok(folder) => root.strays_moved(id, folder, name, cx),
                            Err(e) => root.cleared(id, Err(e), cx),
                        });
                    },
                    cx,
                )
            }
            _ => h.put_back(
                path,
                discard,
                move |result, cx| {
                    let _ = this.update(cx, |root, cx| root.cleared(id, result, cx));
                },
                cx,
            ),
        });
        // Which branch is the default one is asked again when it wasn't told.
        if !trunk_known {
            self.keep_current(id, true, cx);
        }
        cx.notify();
    }

    /// The changes are in `folder`, a worktree on `branch`: a run goes in it.
    fn strays_moved(&mut self, id: u64, folder: String, branch: String, cx: &mut Context<Self>) {
        let start = Start {
            agent: self.default_agent.unwrap_or_default(),
            branch: Some(branch),
            ..Start::default()
        };
        let credentials = self.container_defaults;
        let colors = Theme::get(cx).terminal;
        let Some(ws) = self.workspace_by_id(id) else {
            return;
        };
        if ws.devcontainer {
            let said = folder.clone();
            return self.container_run(
                id,
                None,
                folder,
                credentials,
                start,
                cx,
                move |root, result, cx| {
                    let result = result.map_err(|e| {
                        format!("The changes are in {said}, but its container didn't start: {e}")
                    });
                    root.cleared(id, result, cx)
                },
            );
        }
        let place = ws.plain(&folder);
        ws.add_run(folder, place, start, colors, cx);
        self.cleared(id, Ok(()), cx);
    }

    /// It's done, or why not, which stays until it's read.
    fn cleared(&mut self, id: u64, result: Result<(), String>, cx: &mut Context<Self>) {
        match result {
            Ok(()) => {
                self.clearing = None;
                self.refocus = true;
                self.save(cx);
                // Clean and on its branch, how it stands has changed.
                self.keep_current(id, true, cx);
            }
            Err(e) => {
                if let Some(c) = self.clearing.as_mut().filter(|c| c.ws == id) {
                    (c.busy, c.error) = (false, Some(e));
                }
            }
        }
        cx.notify();
    }

    /// Whether the dialog is up, and has the keys.
    pub(super) fn is_clearing(&self) -> bool {
        self.clearing.as_ref().is_some_and(Clearing::shown)
    }

    fn close_clearing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Under way, it ends by itself.
        if self.clearing.as_ref().is_some_and(|c| !c.busy) {
            self.clearing = None;
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// The dialog's keys: Enter goes on, Esc cancels, and ↑ and ↓ pick.
    /// Whether it took `key`; its field has the others.
    pub(super) fn clearing_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(c) = self.clearing.as_mut() else {
            return false;
        };
        let ready = c.ready();
        match (key, &mut c.what) {
            ("enter", _) if ready => self.go_clear(cx),
            ("escape", _) => self.close_clearing(window, cx),
            ("up" | "down", What::Added { leave }) => {
                *leave = !*leave;
                cx.notify();
            }
            (_, What::Move) => return key == "enter",
            _ => {}
        }
        true
    }

    /// The dialog's field, at each frame, while it's up; the dialog has the
    /// keys when it has none.
    pub(super) fn show_clearing_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.clearing.as_mut().filter(|c| c.shown()) else {
            return;
        };
        if c.what == What::Move {
            c.name.show(window, cx, |root: &mut Self, cx| {
                if let Some(c) = root.clearing.as_mut() {
                    c.name.pull(cx);
                    c.error = None;
                }
                cx.notify();
            });
        } else if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
    }

    pub(super) fn clearing_dialog(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.clearing.as_ref().filter(|c| c.shown())?;
        let ws = self.workspaces.iter().find(|w| w.id == c.ws)?;
        let trunk = self
            .trunk_of(c.ws)
            .unwrap_or_else(|_| "its default branch".into());
        let branch = c.branch.as_deref().unwrap_or("this branch");
        let count = c.found.as_ref().map(|f| match f.files.len() {
            1 => "1 change".to_string(),
            n => format!("{n} changes"),
        });
        let text = |s: String| div().text_color(t.text).child(s);
        let (title, go, body): (String, &'static str, Vec<AnyElement>) = match c.what {
            What::Move => (
                "Move to a new run".into(),
                if c.busy { "Moving…" } else { "Move" },
                vec![
                    text(format!(
                        "These go to a new worktree as they are, uncommitted, and the lookout \
                         goes back to a clean {trunk}."
                    ))
                    .into_any_element(),
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(div().text_color(t.muted).child("New branch"))
                        .child(c.name.view(30., t))
                        .into_any_element(),
                ],
            ),
            What::Discard => (
                match &count {
                    Some(count) => format!("Discard {count}?"),
                    None => "Discard the changes?".into(),
                },
                if c.busy { "Discarding…" } else { "Discard" },
                vec![
                    text(format!(
                        "These go back to what {trunk} has, and those that are new are deleted. \
                         This can't be undone."
                    ))
                    .into_any_element(),
                ],
            ),
            What::Added { leave } => {
                let goes = match &count {
                    Some(n) if n != "0 changes" => format!("{branch} and its {n} go"),
                    _ => format!("{branch} goes"),
                };
                let pick = |leave: bool| {
                    cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                        if let Some(c) = this.clearing.as_mut() {
                            c.what = What::Added { leave };
                        }
                        cx.notify();
                    })
                };
                (
                    "Not on its default branch".into(),
                    "Go on",
                    vec![
                        text(format!(
                            "{}'s checkout is on {branch}. Ridgerunner keeps a repository's main \
                             checkout on its default branch, here {trunk}, as the lookout, and \
                             works in runs.",
                            ws.name
                        ))
                        .into_any_element(),
                        option_card(
                            t,
                            "added-move",
                            !leave,
                            false,
                            "Move it to a run",
                            format!(
                                "{goes} to a worktree of its own, with an agent. The \
                                 checkout goes back to {trunk}."
                            ),
                        )
                        .on_click(pick(false))
                        .into_any_element(),
                        option_card(
                            t,
                            "added-leave",
                            leave,
                            false,
                            "Leave it as it is",
                            format!(
                                "The lookout starts unlocked, on {branch}. Lock it once it's \
                                 back on {trunk}."
                            ),
                        )
                        .on_click(pick(true))
                        .into_any_element(),
                    ],
                )
            }
            What::MoveBranch => ("The branch didn't move".into(), "", Vec::new()),
            What::Back => ("The checkout didn't go back".into(), "", Vec::new()),
        };
        let listed = matches!(c.what, What::Move | What::Discard);
        let files = (c.found.as_ref().filter(|_| listed)).map(|f| self.stray_files(c, f, t));
        let ready = c.ready();
        let card = dialog_card(t, 500.)
            .child(dialog_title(t, &title))
            .children(body)
            .children(files)
            .children(c.error.clone().map(|e| div().text_color(t.input).child(e)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1())
                    .child(
                        button(
                            t,
                            "clearing-cancel",
                            if go.is_empty() { "Close" } else { "Cancel" },
                            false,
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_clearing(window, cx)),
                        ),
                    )
                    .when(!go.is_empty(), |d| {
                        d.child(
                            button(t, "clearing-go", go, true)
                                .when(!ready, |b| b.opacity(0.5))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.clearing.as_ref().is_some_and(Clearing::ready) {
                                        this.go_clear(cx)
                                    }
                                })),
                        )
                    }),
            );
        Some(overlay(card))
    }

    /// Every file concerned, as `ridged` listed them.
    fn stray_files(&self, c: &Clearing, found: &proto::Strays, t: &Theme) -> Div {
        let rows: Rc<[SharedString]> = found.files.iter().map(|f| f.clone().into()).collect();
        div()
            .relative()
            .child(
                div()
                    .id("stray-files")
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .track_scroll(&c.scroll)
                    .flex()
                    .flex_col()
                    .px(px(10.))
                    .py(px(6.))
                    .bg(t.bg)
                    .border_1()
                    .border_color(t.border)
                    .rounded(px(6.))
                    .font_family(theme::mono())
                    .text_size(px(12.5))
                    .children(rows.iter().map(|f| div().flex_none().child(f.clone()))),
            )
            .child(Scrollbar::vertical(&c.scroll).id("stray-files-scrollbar"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(branch: Option<&str>, trunk: Option<&str>, files: &[&str]) -> Option<(String, bool)> {
        let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
        says(branch, trunk, &files).map(|s| (s.text, s.off))
    }

    #[test]
    fn the_bar_says_what_isnt_as_it_should_be() {
        let main = Some("main");
        assert_eq!(text(main, main, &[]), None);
        assert_eq!(
            text(main, main, &["a.txt"]),
            Some((
                "1 file changed here, where nothing is written:".into(),
                false
            ))
        );
        assert_eq!(
            text(Some("old-idea"), main, &[]),
            Some(("This checkout is on old-idea, not main.".into(), true))
        );
        assert_eq!(
            text(Some("old-idea"), main, &["a.txt", "b.txt"]),
            Some((
                "This checkout is on old-idea, not main, with 2 files changed:".into(),
                true
            ))
        );
        assert_eq!(
            text(Some("(detached)"), main, &[]),
            Some(("This checkout is on no branch, not main.".into(), true))
        );
        // Until the default branch and the one checked out are known, only
        // changes are told.
        assert_eq!(text(Some("old-idea"), None, &[]), None);
        assert_eq!(text(None, main, &[]), None);
        assert!(text(None, None, &["a.txt"]).is_some());
    }
}
