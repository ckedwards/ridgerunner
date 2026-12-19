//! A run's stack, as `gh stack` keeps it: where its branch is, up and down
//! and a new branch on top, from controls beside its pull request; Branch
//! mode's base before there's a pull request; and the pull request's tab
//! following the run along the stack. The page never moves the run.

use super::*;
use proto::StackMove;

/// A new branch's name, typed in the tab row, for the run it goes on.
pub(super) struct NamingBranch {
    ws: u64,
    run: u32,
    name: Entity<InputState>,
}

/// What Branch mode compares the run at `path` with: its open pull
/// request's base, which on GitHub is the branch below; else, before
/// there's one, the branch below in its stack; else the default branch.
pub(super) fn branch_base(ws: &Workspace, path: &str, cx: &App) -> Option<String> {
    let host = ws.host.read(cx);
    let branch = host.branch(path);
    let from_pull_request = (ws.pull_requests.get(path))
        .filter(|asked| asked.branch.as_deref() == branch)
        .and_then(|asked| asked.pull_request.as_ref())
        .filter(|pr| pr.state == "OPEN")
        .map(|pr| pr.base.clone());
    from_pull_request.or_else(|| host.stack(path).map(|s| s.below().to_string()))
}

impl Root {
    /// Gives the shown run's files tab the base it compares with, as its
    /// pull request or stack last said.
    pub(super) fn sync_base(&mut self, cx: &mut Context<Self>) {
        if self.overview {
            return;
        }
        let Some(ws) = self.workspaces.get(self.active) else {
            return;
        };
        let Some(run) = ws.run() else { return };
        let base = branch_base(ws, &run.path, cx);
        run.changes.update(cx, |c, cx| c.set_base(base, cx));
    }

    /// The run's pull request changed with its branch: a tab of the run on
    /// the old one's page goes to the new one's, so the page follows the
    /// run up and down its stack.
    pub(super) fn follow_pull_request(
        &mut self,
        ws: u64,
        path: &str,
        old: &str,
        new: &str,
        cx: &App,
    ) {
        let Some(ws) = self.workspace_by_id(ws) else {
            return;
        };
        let Some(run) = ws.runs.iter_mut().find(|r| r.path == path) else {
            return;
        };
        for tab in &mut run.tabs {
            if let Tab::Page { url, view, .. } = tab {
                match view {
                    Some(v) if on_page(v.read(cx).url(), old) => v.read(cx).load(new),
                    None if on_page(url, old) => *url = new.to_string(),
                    _ => {}
                }
            }
        }
    }

    /// Moves the run along its stack, through `gh stack` on the workspace's
    /// host; the branch, its pull request and the files follow from the
    /// checkout. What went wrong shows as a notice.
    pub(super) fn move_in_stack(
        &mut self,
        ws: u64,
        run: u32,
        to: StackMove,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let Some(path) = workspace
            .runs
            .iter()
            .find(|r| r.id == run)
            .map(|r| r.path.clone())
        else {
            return;
        };
        let this = cx.entity().downgrade();
        workspace.host.update(cx, |h, cx| {
            h.move_in_stack(
                path,
                to,
                move |result, cx| {
                    if let Err(e) = result {
                        let _ = this.update(cx, |root, cx| {
                            root.notice = Some(format!("gh stack: {e}"));
                            cx.notify();
                        });
                    }
                },
                cx,
            )
        });
    }

    /// Opens the field for a new branch's name in the tab row.
    pub(super) fn start_naming_branch(
        &mut self,
        ws: u64,
        run: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = field::state("", "new branch", window, cx);
        field::focus(&name, window, cx);
        self.naming_branch = Some(NamingBranch { ws, run, name });
        cx.notify();
    }

    /// Closes the field: with `keep` and a name, adds the branch on top.
    pub(super) fn finish_naming_branch(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(naming) = self.naming_branch.take() else {
            return;
        };
        let name = field::value(&naming.name, cx).trim().to_string();
        if keep && !name.is_empty() {
            self.move_in_stack(naming.ws, naming.run, StackMove::Add(name), cx);
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Keys for the name's field that it leaves: Enter adds, Esc doesn't.
    pub(super) fn naming_branch_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match key {
            "enter" => self.finish_naming_branch(true, window, cx),
            "escape" => self.finish_naming_branch(false, window, cx),
            _ => return false,
        }
        true
    }

    /// Where the run's branch is in its stack, counted from the bottom as
    /// GitHub counts it, with ↓ and ↑ to move and "+ branch" for a new
    /// branch on top, and a mark when it needs rebasing on the branch below. None for
    /// a branch in no stack.
    pub(super) fn stack_controls(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let stack = ws.host.read(cx).stack(&run.path)?.clone();
        let (ws_id, run_id) = (ws.id, run.id);
        let naming = (self.naming_branch.as_ref()).filter(|n| n.ws == ws_id && n.run == run_id);
        let control = |id: &'static str, enabled: bool| {
            div()
                .id(id)
                .flex_none()
                .px(px(4.))
                .text_color(if enabled { t.muted } else { t.faint })
                .when(enabled, |d| {
                    d.cursor_pointer().hover(|s| s.text_color(t.bright))
                })
        };
        let movable = stack.can_move;
        let row = div()
            // In a narrow window, as the pull request's, its words go
            // before the run's tabs do.
            .min_w(px(60.))
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(6.))
            .text_size(px(12.5))
            .text_color(t.muted)
            .when(stack.needs_rebase, |row| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .mr(px(4.))
                        .text_color(t.modified)
                        .child(format!("needs rebase on {}", stack.below())),
                )
            })
            .when(movable, |row| {
                let down = stack.at > 0;
                row.child(control("stack-down", down).child("↓").when(down, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.move_in_stack(ws_id, run_id, StackMove::Down, cx)
                    }))
                }))
            })
            .child(
                div()
                    .flex_none()
                    .child(format!("{}/{}", stack.at + 1, stack.branches.len())),
            )
            .when(movable, |row| {
                let up = !stack.at_top();
                row.child(control("stack-up", up).child("↑").when(up, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.move_in_stack(ws_id, run_id, StackMove::Up, cx)
                    }))
                }))
            });
        let row = match naming {
            Some(naming) => row.child(
                field::view(&naming.name, 22., t)
                    .w(px(160.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        this.finish_naming_branch(false, window, cx)
                    })),
            ),
            None if movable => row.child(control("stack-add", true).child("+ branch").on_click(
                cx.listener(move |this, _, window, cx| {
                    this.start_naming_branch(ws_id, run_id, window, cx)
                }),
            )),
            None => row,
        };
        Some(row)
    }
}

/// `url` is the pull request page at `page`, or one of its tabs, such as
/// its files or checks.
fn on_page(url: &str, page: &str) -> bool {
    url.strip_prefix(page)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '#', '?']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_request_page_includes_its_tabs() {
        let page = "https://github.com/o/r/pull/12";
        assert!(on_page(page, page));
        assert!(on_page(&format!("{page}/files"), page));
        assert!(on_page(&format!("{page}#discussion"), page));
        assert!(!on_page("https://github.com/o/r/pull/123", page));
    }
}
