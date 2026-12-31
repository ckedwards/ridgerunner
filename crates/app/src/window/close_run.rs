//! The agent's `runs` and `close_run`: the runs of its workspace, and
//! closing one of them, its own among them, with its worktree and branch if
//! asked. Claude Code's permission prompt is the user's say, as for
//! `start_run`; the settings' "Runs by the agent" can take closing away.

use super::*;
use crate::state::AgentRuns;
use crate::workspace::RunName;
use proto::ToolContent;
use serde_json::Value;

/// How long the agent's own run stays open after its answer, so the answer
/// reaches it before its session ends.
const OWN_RUN_GRACE: Duration = Duration::from_millis(1500);

/// What `close_run` was asked for.
#[derive(Debug, PartialEq)]
struct Wanted {
    /// The run, by its folder, name or branch; the agent's own when not
    /// given.
    run: Option<String>,
    remove_worktree: bool,
    delete_branch: bool,
    /// Go ahead though the worktree has uncommitted changes, a file has
    /// unsaved edits, or the branch isn't merged and has commits of its own.
    force: bool,
}

/// The run `close_run` closes.
#[derive(Clone)]
struct ToClose {
    ws: u64,
    id: u32,
    path: String,
    /// Open, rather than waiting since a restart for its container.
    open: bool,
    /// The calling agent's own.
    own: bool,
    branch: Option<String>,
}

impl Root {
    /// Answers `runs`: the runs of the agent's workspace.
    pub(super) fn describe_runs(&self, w: usize, own: usize, cx: &App) -> String {
        let ws = &self.workspaces[w];
        let host = ws.host.read(cx);
        let mut out = format!(
            "The workspace {}, on {}, in {}, has these runs, by folder, with the name \
             each has in the run strip:",
            ws.name, host.target, ws.path
        );
        for (r, run) in ws.runs.iter().enumerate() {
            let mut line = format!("\n- {}", run.path);
            if r == own {
                line.push_str(" (yours)");
            }
            match run.name.shown() {
                _ if ws.is_lookout(run.id) => line.push_str(": the workspace's lookout"),
                Some(name) => line.push_str(&format!(": named {name}")),
                None => line.push_str(": not named yet"),
            }
            match host.branch(&run.path) {
                Some(branch) => line.push_str(&format!("; branch {branch}")),
                None => line.push_str("; no branch checked out, or not known yet"),
            }
            line.push_str(match run.path == ws.path {
                true => ", in the workspace's checkout",
                false => ", in a worktree",
            });
            line.push_str(&format!(
                "; its agent: {}",
                run.state(cx).0.label().to_lowercase()
            ));
            if let Some(pr) = ws.pull_request(&run.path, cx) {
                line.push_str(&format!(
                    "; pull request #{}, {}",
                    pr.number,
                    pr.state.to_lowercase()
                ));
            }
            out.push_str(&line);
        }
        for pending in &ws.pending {
            out.push_str(&format!(
                "\n- {}: not up since Ridgerunner restarted{}",
                pending.path,
                pending
                    .error
                    .as_ref()
                    .map_or(String::new(), |e| format!(", as its container failed: {e}"))
            ));
        }
        out.push_str(match self.agent_runs {
            AgentRuns::StartAndClose => {
                "\nThe user's settings let you start runs (`start_run`) and close them (`close_run`)."
            }
            AgentRuns::Start => {
                "\nThe user's settings let you start runs (`start_run`), but not close them."
            }
            AgentRuns::Off => "\nThe user's settings let you neither start runs nor close them.",
        });
        out
    }

    /// Closes the run an agent asked to, once what it would lose is checked,
    /// and answers. Its own run is answered first, then closed, as its
    /// session ends with it.
    pub(super) fn close_run_for_agent(
        &mut self,
        host: Entity<Host>,
        call: &ToolCall,
        cx: &mut Context<Self>,
    ) {
        let id = call.call;
        let refuse = |cx: &mut Context<Self>, e: String| host.read(cx).answer_tool(id, Err(e));
        if self.agent_runs != AgentRuns::StartAndClose {
            return refuse(
                cx,
                "The user's settings don't let you close runs (Settings, \"Runs by the agent\"). \
                 Tell the user which run to close instead."
                    .into(),
            );
        }
        let Some((w, own)) = self.run_of(&call.session) else {
            return refuse(cx, "This agent's run isn't open in Ridgerunner.".into());
        };
        let wanted = match wanted(&call.arguments) {
            Ok(wanted) => wanted,
            Err(e) => return refuse(cx, e),
        };
        let closing = match self.closing_for_agent(w, own, wanted.run.as_deref(), cx) {
            Ok(closing) => closing,
            Err(e) => return refuse(cx, e),
        };
        let ws = &self.workspaces[w];
        if ws.is_lookout(closing.id) {
            return refuse(
                cx,
                "That's the workspace's lookout, in its main checkout: it closes only with \
                 the workspace, which the user does."
                    .into(),
            );
        }
        if wanted.remove_worktree && closing.path == ws.path {
            return refuse(
                cx,
                format!(
                    "{} is the workspace's checkout, not a worktree: it can't be removed. \
                     Close the run without `remove_worktree`.",
                    closing.path
                ),
            );
        }
        if wanted.delete_branch && closing.branch.is_none() {
            return refuse(
                cx,
                "The run's branch isn't known: it has none checked out, or hasn't come up \
                 since a restart. Close it without `delete_branch`, then delete the branch \
                 with git."
                    .into(),
            );
        }
        if !wanted.force {
            let unsaved: Vec<String> = (ws.runs.iter())
                .filter(|r| r.id == closing.id)
                .flat_map(|r| {
                    (r.tabs.iter())
                        .filter(|t| ws.tab_dirty(r, t, cx))
                        .map(|t| t.title(cx))
                        .chain(r.changes.read(cx).unsaved(cx))
                })
                .collect();
            if !unsaved.is_empty() {
                return refuse(
                    cx,
                    format!(
                        "The user has unsaved edits in that run, which closing it loses: {}. \
                         Ask them; `force` closes it anyway.",
                        unsaved.join(", ")
                    ),
                );
            }
        }
        let (ws_host, repo) = (ws.host.clone(), ws.path.clone());
        let changes = (wanted.remove_worktree && !wanted.force).then(|| closing.path.clone());
        let merged = (wanted.delete_branch && !wanted.force)
            .then(|| closing.branch.clone().map(|b| (repo, b)))
            .flatten();
        let this = cx.entity().downgrade();
        let then: Checked = Box::new(move |result, cx| {
            let _ = this.update(cx, |root, cx| match result {
                Err(e) => host.read(cx).answer_tool(id, Err(e)),
                Ok(()) => root.close_for_agent(host, id, closing, &wanted, cx),
            });
        });
        check(ws_host, changes, merged, then, cx);
    }

    /// The run `close_run` names, by folder, name or branch, in the agent's
    /// workspace; its own without a name.
    fn closing_for_agent(
        &self,
        w: usize,
        own: usize,
        name: Option<&str>,
        cx: &App,
    ) -> Result<ToClose, String> {
        let ws = &self.workspaces[w];
        let host = ws.host.read(cx);
        let open = |r: usize| {
            let run = &ws.runs[r];
            ToClose {
                ws: ws.id,
                id: run.id,
                path: run.path.clone(),
                open: true,
                own: r == own,
                branch: host.branch(&run.path).map(String::from),
            }
        };
        let Some(name) = name else {
            return Ok(open(own));
        };
        let name = name.trim_end_matches('/');
        let found = find_run(
            ws.runs
                .iter()
                .map(|r| (r.path.as_str(), &r.name, host.branch(&r.path))),
            name,
        );
        if let Some(r) = found {
            return Ok(open(r));
        }
        match ws.pending.iter().find(|p| p.path == name) {
            Some(p) => Ok(ToClose {
                ws: ws.id,
                id: p.id,
                path: p.path.clone(),
                open: false,
                own: false,
                branch: None,
            }),
            None => Err(format!(
                "No run of your workspace works in {name}, is named {name}, or has it \
                 checked out: `runs` lists them. A run in another workspace can't be closed \
                 from here."
            )),
        }
    }

    /// Closes the run, checked, and answers: at once for the agent's own,
    /// as its session ends with it; for another, once its worktree and
    /// branch are gone.
    fn close_for_agent(
        &mut self,
        host: Entity<Host>,
        call: u64,
        closing: ToClose,
        wanted: &Wanted,
        cx: &mut Context<Self>,
    ) {
        let stack = (wanted.delete_branch)
            .then(|| {
                let host = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == closing.ws)?
                    .host
                    .read(cx);
                Some(close_plan::run_branches(None, host.stack(&closing.path)))
            })
            .flatten()
            .unwrap_or_default();
        let removing = removing_for_agent(&closing, wanted, stack);
        if closing.own {
            let mut text = format!("Closing your run, in {}", closing.path);
            if removing.worktree {
                text.push_str(", and removing its worktree");
            }
            if let Some((own, others)) = removing.branches.split_first() {
                text.push_str(&format!(" and deleting its branch {}", own.name));
                if !others.is_empty() {
                    let names: Vec<&str> = others.iter().map(|d| d.name.as_str()).collect();
                    text.push_str(&format!(
                        ", and its stack's other branches that are merged, of {}",
                        names.join(", ")
                    ));
                }
            }
            text.push_str(
                ". Your session ends with it, so this is your last answer: \
                 Ridgerunner's notice tells the user of anything that isn't done.",
            );
            host.read(cx)
                .answer_tool(call, Ok(vec![ToolContent::Text(text)]));
            let timer = cx.background_executor().timer(OWN_RUN_GRACE);
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |root, cx| root.end_run(closing, removing, None, cx));
            })
            .detach();
            return;
        }
        let done: Done = Box::new(move |result, cx| {
            let result = result.map(|t| vec![ToolContent::Text(t)]);
            host.read(cx).answer_tool(call, result);
        });
        self.end_run(closing, removing, Some(done), cx);
    }

    /// Ends the run: an open one as the close dialog does, or one waiting
    /// since a restart, of which only its worktree is left.
    fn end_run(
        &mut self,
        closing: ToClose,
        removing: Removing,
        done: Option<Done>,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.workspaces.iter().position(|w| w.id == closing.ws) else {
            if let Some(done) = done {
                cx.defer(|cx| done(Err("its workspace closed first".into()), cx));
            }
            return;
        };
        if closing.open {
            self.close_run(index, closing.id, removing, done, cx);
        } else {
            let ws = &mut self.workspaces[index];
            ws.pending.retain(|p| p.id != closing.id);
            let (host, checkout) = (ws.host.clone(), ws.path.clone());
            match removing.worktree {
                true => {
                    let from = Source::folder(&closing.path);
                    let path = Some(closing.path);
                    self.clear_away(&host, &checkout, path, vec![], from, done, cx)
                }
                false => {
                    if let Some(done) = done {
                        cx.defer(|cx| done(Ok("Closed the run.".into()), cx));
                    }
                }
            }
        }
        self.save(cx);
        cx.notify();
    }
}

/// What goes with the run `close_run` closes: its worktree if asked, and
/// with `delete_branch` its branch, refused unless merged, with no commits
/// of its own, or forced, then the other branches of its stack (`stack`, any
/// order), each only if it's the same, without a word in the notice when
/// it's kept.
fn removing_for_agent(closing: &ToClose, wanted: &Wanted, stack: Vec<String>) -> Removing {
    let mut branches = Vec::new();
    if let (true, Some(own)) = (wanted.delete_branch, &closing.branch) {
        branches.push(close_plan::Deleting {
            name: own.clone(),
            force: wanted.force,
            tell: true,
        });
        branches.extend(
            stack
                .into_iter()
                .filter(|b| b != own)
                .map(|name| close_plan::Deleting {
                    name,
                    force: false,
                    tell: false,
                }),
        );
    }
    Removing {
        worktree: wanted.remove_worktree,
        branches,
    }
}

type Checked = Box<dyn FnOnce(Result<(), String>, &mut App)>;

/// Checks what a close would lose, unless forced: the uncommitted changes of
/// the worktree at `changes`, then whether `merged`'s branch is merged in
/// its repository. `then` hears whether the close may go ahead, or why not,
/// always after the update this is called in: it updates the root, which may
/// be what's calling.
fn check(
    host: Entity<Host>,
    changes: Option<String>,
    merged: Option<(String, String)>,
    then: Checked,
    cx: &mut App,
) {
    if let Some(path) = changes {
        let host2 = host.clone();
        return host.update(cx, |h, cx| {
            let name = path.clone();
            h.dirty(
                path,
                move |result, cx| match result {
                    Ok(0) => check(host2, None, merged, then, cx),
                    Ok(n) => then(
                        Err(format!(
                            "{name} has {n} uncommitted change{}, which removing it loses. \
                             Nothing was closed. Commit them, or ask the user; `force` \
                             removes it anyway.",
                            if n == 1 { "" } else { "s" }
                        )),
                        cx,
                    ),
                    Err(e) => then(
                        Err(format!(
                            "Couldn't count {name}'s uncommitted changes: {e}. Nothing was closed."
                        )),
                        cx,
                    ),
                },
                cx,
            )
        });
    }
    let Some((repo, branch)) = merged else {
        return cx.defer(move |cx| then(Ok(()), cx));
    };
    host.update(cx, |h, _| {
        let b = branch.clone();
        h.branch_state(repo, branch, move |result, cx| {
            let result = match result {
                Ok(state) => match state.merge {
                    proto::Merge::Ahead(ahead) => Err(format!(
                        "{b} isn't merged: {ahead} of its commits are in no copy of the trunk, \
                         nor in a merged pull request. Nothing was closed. Ask the user; \
                         `force` deletes it anyway."
                    )),
                    // Merged, or with no commits of its own: deleting it
                    // loses nothing.
                    proto::Merge::Into(_) | proto::Merge::NoCommits => Ok(()),
                },
                Err(e) => Err(format!(
                    "Couldn't tell whether {b} is merged: {e}. Nothing was closed."
                )),
            };
            then(result, cx)
        })
    });
}

/// The arguments of a `close_run` call, checked.
fn wanted(arguments: &str) -> Result<Wanted, String> {
    let arguments: Value = serde_json::from_str(arguments).unwrap_or_default();
    let flag = |key: &str| arguments[key].as_bool().unwrap_or(false);
    let wanted = Wanted {
        run: (arguments["run"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        remove_worktree: flag("remove_worktree"),
        delete_branch: flag("delete_branch"),
        force: flag("force"),
    };
    if wanted.delete_branch && !wanted.remove_worktree {
        return Err(
            "`delete_branch` needs `remove_worktree`: git can't delete a branch that's \
             checked out in a worktree that stays."
                .into(),
        );
    }
    Ok(wanted)
}

/// Which of `runs`, each by its folder, name and branch, `wanted` names:
/// the one working in that folder, else the one of that name, else the one
/// with that branch checked out.
fn find_run<'a>(
    runs: impl Iterator<Item = (&'a str, &'a RunName, Option<&'a str>)> + Clone,
    wanted: &str,
) -> Option<usize> {
    (runs.clone().position(|(path, _, _)| path == wanted))
        .or_else(|| runs.clone().position(|(_, name, _)| name.is(wanted)))
        .or_else(|| {
            runs.clone()
                .position(|(_, _, branch)| branch == Some(wanted))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_run_takes_a_run_and_what_goes_with_it() {
        assert_eq!(
            wanted("{}"),
            Ok(Wanted {
                run: None,
                remove_worktree: false,
                delete_branch: false,
                force: false,
            })
        );
        let all =
            r#"{"run": " feat/x ", "remove_worktree": true, "delete_branch": true, "force": true}"#;
        assert_eq!(
            wanted(all),
            Ok(Wanted {
                run: Some("feat/x".into()),
                remove_worktree: true,
                delete_branch: true,
                force: true,
            })
        );
        assert_eq!(wanted(r#"{"run": ""}"#).unwrap().run, None);
        assert!(wanted("not json").is_ok());
    }

    #[test]
    fn close_run_finds_a_run_by_folder_name_or_branch() {
        let named = |name: &str, renamed: Option<&str>| RunName {
            name: Some(name.into()),
            renamed: renamed.map(String::from),
        };
        // Started on fix/a, now walked up its stack to fix/b; started on
        // feat/x, renamed "parser", now on fix/a.
        let (first, second) = (named("fix/a", None), named("feat/x", Some("parser")));
        let runs = [
            ("/r", &first, Some("fix/b")),
            ("/r.worktrees/x", &second, Some("fix/a")),
        ];
        let find = |wanted: &str| find_run(runs.iter().copied(), wanted);
        assert_eq!(find("/r.worktrees/x"), Some(1));
        // The name before the branch: it's what the user sees.
        assert_eq!(find("fix/a"), Some(0));
        assert_eq!(find("parser"), Some(1));
        // Still by the name it started with, after a rename.
        assert_eq!(find("feat/x"), Some(1));
        assert_eq!(find("fix/b"), Some(0));
        assert_eq!(find("main"), None);
    }

    #[test]
    fn delete_branch_takes_the_stack_s_merged_branches_but_forces_only_the_run_s_own() {
        let closing = ToClose {
            ws: 1,
            id: 2,
            path: "/w/b".into(),
            open: true,
            own: false,
            branch: Some("b".into()),
        };
        let wanted = Wanted {
            run: None,
            remove_worktree: true,
            delete_branch: true,
            force: true,
        };
        let stack = vec!["c".to_string(), "b".into(), "a".into()];
        let removing = removing_for_agent(&closing, &wanted, stack.clone());
        assert!(removing.worktree);
        let got: Vec<(&str, bool, bool)> = (removing.branches.iter())
            .map(|d| (d.name.as_str(), d.force, d.tell))
            .collect();
        assert_eq!(
            got,
            [("b", true, true), ("c", false, false), ("a", false, false)]
        );
        let only_worktree = Wanted {
            delete_branch: false,
            ..wanted
        };
        assert!(
            removing_for_agent(&closing, &only_worktree, stack)
                .branches
                .is_empty()
        );
    }

    /// As `tool_call` asks, within an update of the window's root: an answer
    /// that came before it was over would update the root again, which panics.
    #[gpui::test]
    fn a_close_with_nothing_to_check_goes_ahead_after_the_update_asking(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Asker(Option<Result<(), String>>);
        let target = Target::parse("local").unwrap();
        let daemon = Arc::new(Daemon { builds: Vec::new() });
        let host = cx.new(|cx| Host::unconnected(target, daemon, "me".into(), cx));
        let asker = cx.new(|_| Asker(None));
        asker.update(cx, |_, cx| {
            let this = cx.entity();
            let then: Checked =
                Box::new(move |result, cx| this.update(cx, |asker, _| asker.0 = Some(result)));
            check(host, None, None, then, cx);
        });
        assert_eq!(
            asker.read_with(cx, |asker, _| asker.0.clone()),
            Some(Ok(()))
        );
    }

    #[test]
    fn a_branch_goes_only_with_its_worktree() {
        let error = wanted(r#"{"delete_branch": true}"#).unwrap_err();
        assert!(error.contains("needs `remove_worktree`"), "{error}");
    }
}
