//! The agent's `start_run`: a run in its workspace, in a new worktree on a
//! new branch or on one that exists, or in a worktree that exists, its agent
//! given a first prompt, made as the new-run dialog makes one but left
//! unshown. The prompt opens with the run that asked and why, so the new
//! agent, and the user reading its terminal, know an agent started it.

use super::*;
use crate::link::Hop;
use crate::state::AgentRuns;
use proto::ToolContent;
use serde_json::Value;

/// What `start_run` was asked for.
#[derive(Debug, PartialEq)]
struct Wanted {
    on: On,
    prompt: String,
    /// Why the calling agent split this work out, for the opening line.
    why: String,
}

/// The run that called `start_run`, as `runs` names it.
struct Caller {
    /// Its name in the run strip.
    name: String,
    /// Its branch now, when known.
    branch: Option<String>,
    /// Its pull request's number, when known.
    pull_request: Option<u64>,
}

/// Where the new run works.
#[derive(Debug, PartialEq)]
enum On {
    /// A new worktree on a new branch, from `from` or the run's own branch.
    New {
        branch: String,
        from: Option<String>,
    },
    /// A new worktree on a branch that exists, a local one or a remote's.
    Branch(String),
    /// A worktree that exists, by its folder.
    Worktree(String),
}

impl Root {
    /// Starts the run an agent asked for in its workspace, and answers once
    /// it has started, its container up in a devcontainer workspace.
    pub(super) fn start_run_for_agent(
        &mut self,
        host: Entity<Host>,
        call: &ToolCall,
        cx: &mut Context<Self>,
    ) {
        let id = call.call;
        let refuse = |cx: &mut Context<Self>, e: String| host.read(cx).answer_tool(id, Err(e));
        if self.agent_runs == AgentRuns::Off {
            return refuse(
                cx,
                "The user's settings don't let you start runs (Settings, \"Runs by the agent\"). \
                 Give the user the prompt to start the work themselves."
                    .into(),
            );
        }
        let Some((w, r)) = self.run_of(&call.session) else {
            return refuse(cx, "This agent's run isn't open in Ridgerunner.".into());
        };
        let wanted = match wanted(&call.arguments) {
            Ok(wanted) => wanted,
            Err(e) => return refuse(cx, e),
        };
        let ws = &self.workspaces[w];
        let ws_host = ws.host.read(cx);
        let run = &ws.runs[r];
        let caller = Caller {
            name: ws.run_name(run),
            branch: ws_host.branch(&run.path).map(String::from),
            pull_request: ws.pull_request(&run.path, cx).map(|pr| pr.number),
        };
        let prompt = opening(&caller, &wanted.why, &wanted.prompt);
        if plain_container(&ws_host.target) {
            return refuse(
                cx,
                "Your workspace is a container opened as it is, which has one run: \
                 Ridgerunner makes no worktrees inside it. Give the user the prompt to start \
                 the work elsewhere."
                    .into(),
            );
        }
        let (branch, from) = match wanted.on {
            On::New { branch, from } => {
                match from.or(ws_host.branch(&ws.runs[r].path).map(String::from)) {
                    Some(from) => (branch, Some(from)),
                    None => {
                        return refuse(
                            cx,
                            "Your run has no branch checked out, so `from` is needed: \
                             the branch to start the new one from."
                                .into(),
                        );
                    }
                }
            }
            On::Branch(branch) => (branch, None),
            On::Worktree(folder) => {
                let start = Start {
                    prompt: Some(prompt),
                    agent: ws.runs[r].kind,
                    quiet: true,
                    branch: None,
                };
                return self.start_run_in_worktree(host, id, w, folder, start, cx);
            }
        };
        let (ws_id, ws_name, ws_host, path) =
            (ws.id, ws.name.clone(), ws.host.clone(), ws.path.clone());
        // The same agent as the one that asked, which wrote the prompt.
        // A new branch names the run; a branch that exists may be a
        // remote's, so the run is named after the local one, once known.
        let start = Start {
            prompt: Some(prompt),
            agent: ws.runs[r].kind,
            quiet: true,
            branch: from.is_some().then(|| branch.clone()),
        };
        let latest = ws.has_lookout();
        if from.is_some() {
            self.keep_current(ws_id, true, cx);
        }
        let this = cx.entity().downgrade();
        ws_host.update(cx, |ws_host, cx| {
            ws_host.add_worktree(
                path,
                branch.clone(),
                from.clone(),
                latest,
                move |result, cx| {
                    let folder = match result {
                        Ok(folder) => folder,
                        Err(e) => {
                            let e = match &from {
                                Some(from) => format!(
                                    "Couldn't make a worktree for {branch} from {from}: {e}"
                                ),
                                None => format!("Couldn't make a worktree on {branch}: {e}"),
                            };
                            return host.read(cx).answer_tool(id, Err(e));
                        }
                    };
                    let what = match &from {
                        Some(from) => format!("on a new branch {branch} from {from}"),
                        None => format!("on the branch {branch}"),
                    };
                    let name = from.is_some().then_some(branch.as_str());
                    let started = started(&ws_name, &what, &folder, name);
                    let made = format!("The worktree for {branch} was made in {folder}");
                    let updated = this.update(cx, |root, cx| {
                        root.start_agent_run(
                            host.clone(),
                            id,
                            ws_id,
                            folder,
                            start,
                            started,
                            made,
                            cx,
                        )
                    });
                    if updated.is_err() {
                        let e = "Ridgerunner's window closed before the run started.";
                        host.read(cx).answer_tool(id, Err(e.into()));
                    }
                },
                cx,
            )
        });
    }

    /// Starts the run in a worktree of the workspace's repository that no
    /// run has open, once the repository's list shows it's one.
    fn start_run_in_worktree(
        &mut self,
        host: Entity<Host>,
        id: u64,
        w: usize,
        folder: String,
        start: Start,
        cx: &mut Context<Self>,
    ) {
        let ws = &self.workspaces[w];
        let folder = folder.trim_end_matches('/').to_string();
        let open = (ws.runs.iter().map(|r| &r.path))
            .chain(ws.pending.iter().map(|p| &p.path))
            .any(|p| *p == folder);
        if open {
            let e = format!("{folder} is open in a run already: `runs` lists them.");
            return host.read(cx).answer_tool(id, Err(e));
        }
        let (ws_id, ws_name, ws_host, path) =
            (ws.id, ws.name.clone(), ws.host.clone(), ws.path.clone());
        let this = cx.entity().downgrade();
        ws_host.update(cx, |ws_host, _| {
            ws_host.list_branches(path, move |result, cx| {
                let worktree = match &result {
                    Ok(b) => (b.worktrees.iter()).find(|t| t.path == folder && !t.main),
                    Err(_) => None,
                };
                let Some(worktree) = worktree else {
                    let e = match result {
                        Err(e) => format!("Couldn't list the repository's worktrees: {e}"),
                        Ok(_) => format!(
                            "{folder} isn't a worktree of your workspace's repository, other \
                             than its checkout: `git worktree list` lists them."
                        ),
                    };
                    return host.read(cx).answer_tool(id, Err(e));
                };
                let what = match &worktree.branch {
                    Some(branch) => format!("on the branch {branch}"),
                    None => "with no branch checked out".to_string(),
                };
                let started = started(&ws_name, &what, &folder, worktree.branch.as_deref());
                let made = format!("{folder} is a worktree");
                let _ = this.update(cx, |root, cx| {
                    root.start_agent_run(host, id, ws_id, folder, start, started, made, cx)
                });
            })
        });
    }

    /// Starts the run in `folder`, its container first in a devcontainer
    /// workspace, and answers with `started`, or with what failed after
    /// `made`.
    #[allow(clippy::too_many_arguments)]
    fn start_agent_run(
        &mut self,
        host: Entity<Host>,
        id: u64,
        ws_id: u64,
        folder: String,
        start: Start,
        started: String,
        made: String,
        cx: &mut Context<Self>,
    ) {
        let answer = move |cx: &mut App, result: Result<String, String>| {
            let result = result.map(|t| vec![ToolContent::Text(t)]);
            host.read(cx).answer_tool(id, result);
        };
        let credentials = self.container_defaults;
        let colors = Theme::get(cx).terminal;
        let devcontainer = self.workspace_by_id(ws_id).map(|ws| ws.devcontainer);
        match devcontainer {
            None => answer(
                cx,
                Err(format!(
                    "{made}, but its workspace closed before the run could start."
                )),
            ),
            Some(true) => self.container_run(
                ws_id,
                None,
                folder,
                credentials,
                start,
                cx,
                move |_, result, cx| {
                    let result = result.map(|()| started);
                    answer(
                        cx,
                        result
                            .map_err(|e| format!("{made}, but its container didn't come up: {e}")),
                    );
                },
            ),
            Some(false) => {
                if let Some(ws) = self.workspace_by_id(ws_id) {
                    let place = ws.plain(&folder);
                    ws.add_run(folder, place, start, colors, cx);
                }
                self.save(cx);
                cx.notify();
                answer(cx, Ok(started));
            }
        }
    }
}

/// The arguments of a `start_run` call, checked: one of `branch`,
/// `existing_branch` and `worktree`, a prompt and why.
fn wanted(arguments: &str) -> Result<Wanted, String> {
    let arguments: Value = serde_json::from_str(arguments).unwrap_or_default();
    let text = |key: &str| {
        (arguments[key].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let branch_name = |name: &str| match is_branch_name(name) {
        true => Ok(name.to_string()),
        false => Err(format!(
            "`{name}` can't be a branch's name here: use letters, digits and `-_./`, \
             not starting with `-`."
        )),
    };
    let on = match (text("branch"), text("existing_branch"), text("worktree")) {
        (Some(branch), None, None) => {
            let from = text("from");
            if let Some(from) =
                from.filter(|f| f.starts_with('-') || f.chars().any(char::is_whitespace))
            {
                return Err(format!("`{from}` isn't a branch to start from."));
            }
            On::New {
                branch: branch_name(branch)?,
                from: from.map(String::from),
            }
        }
        (None, Some(branch), None) => On::Branch(branch_name(branch)?),
        (None, None, Some(folder)) if folder.starts_with('/') => On::Worktree(folder.into()),
        (None, None, Some(folder)) => {
            return Err(format!(
                "`{folder}` isn't a worktree's full path: `git worktree list` gives them."
            ));
        }
        (None, None, None) => {
            return Err("Say where the run works: `branch`, a new branch's name; \
                 `existing_branch`, a branch that exists; or `worktree`, a worktree's folder."
                .into());
        }
        _ => {
            return Err("Give one of `branch`, `existing_branch` and `worktree`, not more.".into());
        }
    };
    if text("from").is_some() && !matches!(on, On::New { .. }) {
        return Err("`from` goes only with `branch`, a new branch.".into());
    }
    let prompt = text("prompt").ok_or(
        "`prompt` is missing: the new run's agent's first message, \
         which has to stand alone, as it has none of your conversation.",
    )?;
    let why = text("why").ok_or(
        "`why` is missing: a sentence on what you were doing and why this work goes in a run \
         of its own. The new run's agent is told it, with your run's name, so it and the user \
         know an agent started the run, and why.",
    )?;
    Ok(Wanted {
        on,
        prompt: prompt.into(),
        why: why.into(),
    })
}

/// The new agent's first message: who started its run, the agent in the
/// calling run and not the user, and why, then the calling agent's prompt.
/// Ridgerunner writes who, so it's never left out or wrong.
fn opening(caller: &Caller, why: &str, prompt: &str) -> String {
    let mut about = Vec::new();
    if let Some(branch) = caller.branch.as_ref().filter(|b| **b != caller.name) {
        about.push(format!("on the branch `{branch}`"));
    }
    if let Some(number) = caller.pull_request {
        about.push(format!("pull request #{number}"));
    }
    let about = match about.is_empty() {
        true => String::new(),
        false => format!(" ({})", about.join(", ")),
    };
    format!(
        "Started by: the agent in the run `{}`{about}, through `start_run`, not the user. \
         Why: {why}\n\n{prompt}",
        caller.name
    )
}

/// A name the new-run dialog's field would take, and git won't read as an
/// option. Git refuses the rest of what it can't take, such as `..`.
pub(super) fn is_branch_name(name: &str) -> bool {
    !name.starts_with('-') && (name.chars()).all(|c| c.is_alphanumeric() || "-_./".contains(c))
}

/// A workspace that is a container opened as it is: one run, no worktrees.
pub(super) fn plain_container(target: &Target) -> bool {
    matches!(target.hops.last(), Some(Hop::Container { .. }))
}

/// The answer to `start_run`: where the run started, and its `name` when
/// known, the branch it starts on.
fn started(workspace: &str, what: &str, folder: &str, name: Option<&str>) -> String {
    let named = match name {
        Some(name) => format!("It's named {name}, there and in `runs`; it keeps that name"),
        None => "It's named after the branch it starts on, there and in `runs`, and keeps \
                 that name"
            .to_string(),
    };
    format!(
        "Started a run in the workspace {workspace}, {what}, in the worktree {folder}. \
         Its agent has your prompt and is working on it. \
         The run is in the workspace's run strip, under its tab in Ridgerunner's title bar; \
         the user's screen stayed where it was. \
         {named} as its branch changes, unless the user renames it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_run_takes_a_branch_a_prompt_and_perhaps_a_base() {
        assert_eq!(
            wanted(
                r#"{"branch": " fix/next ", "prompt": "Fix the next bug.", "why": " Found it. "}"#
            ),
            Ok(Wanted {
                on: On::New {
                    branch: "fix/next".into(),
                    from: None,
                },
                prompt: "Fix the next bug.".into(),
                why: "Found it.".into(),
            })
        );
        let with_base = r#"{"branch": "b", "from": "origin/main", "prompt": "p", "why": "w"}"#;
        assert_eq!(
            wanted(with_base).unwrap().on,
            On::New {
                branch: "b".into(),
                from: Some("origin/main".into())
            }
        );
        // An empty base is the run's own branch.
        let empty_base = r#"{"branch": "b", "from": "", "prompt": "p", "why": "w"}"#;
        assert!(matches!(
            wanted(empty_base).unwrap().on,
            On::New { from: None, .. }
        ));
    }

    #[test]
    fn start_run_takes_a_branch_or_a_worktree_that_exists() {
        let on = |args: &str| wanted(args).unwrap().on;
        assert_eq!(
            on(r#"{"existing_branch": "origin/fix/a", "prompt": "p", "why": "w"}"#),
            On::Branch("origin/fix/a".into())
        );
        assert_eq!(
            on(r#"{"worktree": "/r.worktrees/a/", "prompt": "p", "why": "w"}"#),
            On::Worktree("/r.worktrees/a/".into())
        );
        let error = |args: &str| wanted(args).unwrap_err();
        assert!(error(r#"{"prompt": "p", "why": "w"}"#).contains("Say where the run works"));
        assert!(
            error(r#"{"branch": "a", "worktree": "/w", "prompt": "p", "why": "w"}"#)
                .contains("not more")
        );
        assert!(error(r#"{"worktree": "w", "prompt": "p", "why": "w"}"#).contains("full path"));
        assert!(
            error(r#"{"existing_branch": "-D", "prompt": "p", "why": "w"}"#)
                .contains("can't be a branch")
        );
        let from = r#"{"existing_branch": "a", "from": "main", "prompt": "p", "why": "w"}"#;
        assert!(error(from).contains("only with `branch`"));
    }

    #[test]
    fn start_run_refuses_what_it_cant_use() {
        let error = |args: &str| wanted(args).unwrap_err();
        assert!(error(r#"{"branch": "  ", "prompt": "p", "why": "w"}"#).contains("Say where"));
        assert!(error(r#"{"branch": "b"}"#).contains("`prompt` is missing"));
        assert!(error(r#"{"branch": "b", "prompt": " \n"}"#).contains("`prompt` is missing"));
        assert!(error(r#"{"branch": 3, "prompt": "p", "why": "w"}"#).contains("Say where"));
        // Nothing git would read as an option, nor what the dialog refuses.
        assert!(
            error(r#"{"branch": "-D", "prompt": "p", "why": "w"}"#).contains("can't be a branch")
        );
        assert!(
            error(r#"{"branch": "a b", "prompt": "p", "why": "w"}"#).contains("can't be a branch")
        );
        assert!(
            error(r#"{"branch": "a~1", "prompt": "p", "why": "w"}"#).contains("can't be a branch")
        );
        let option_base = r#"{"branch": "b", "from": "--orphan", "prompt": "p", "why": "w"}"#;
        assert!(error(option_base).contains("isn't a branch to start from"));
        assert!(error("not json").contains("Say where"));
        assert!(error(r#"{"branch": "b", "prompt": "p"}"#).contains("`why` is missing"));
        assert!(
            error(r#"{"branch": "b", "prompt": "p", "why": " "}"#).contains("`why` is missing")
        );
    }

    #[test]
    fn the_prompt_opens_with_the_run_that_started_it_and_why() {
        let caller = Caller {
            name: "fix/flaky".into(),
            branch: Some("fix/flaky".into()),
            pull_request: Some(82),
        };
        assert_eq!(
            opening(&caller, "The user asked for it there.", "Do the thing."),
            "Started by: the agent in the run `fix/flaky` (pull request #82), through \
             `start_run`, not the user. Why: The user asked for it there.\n\nDo the thing."
        );
        // Its branch when it has moved off the one that named it; nothing
        // in brackets when neither is known.
        let moved = Caller {
            branch: Some("fix/next".into()),
            pull_request: None,
            ..caller
        };
        let moved = opening(&moved, "w", "p");
        assert!(
            moved.starts_with(
                "Started by: the agent in the run `fix/flaky` (on the branch `fix/next`), "
            ),
            "{moved}"
        );
        let bare = Caller {
            name: "checkout".into(),
            branch: None,
            pull_request: None,
        };
        let bare = opening(&bare, "w", "p");
        assert!(
            bare.starts_with("Started by: the agent in the run `checkout`, "),
            "{bare}"
        );
    }

    #[test]
    fn the_answer_names_the_run() {
        let named = started("r", "on a new branch fix/a from main", "/w", Some("fix/a"));
        assert!(named.contains("It's named fix/a"), "{named}");
        let unnamed = started("r", "on the branch origin/b", "/w", None);
        assert!(
            unnamed.contains("named after the branch it starts on"),
            "{unnamed}"
        );
    }

    #[test]
    fn a_container_opened_as_it_is_starts_no_runs() {
        let here = Target { hops: Vec::new() };
        assert!(!plain_container(&here));
        let container = Target {
            hops: vec![Hop::Container {
                engine: "docker".into(),
                name: "web".into(),
                user: None,
            }],
        };
        assert!(plain_container(&container));
    }
}
