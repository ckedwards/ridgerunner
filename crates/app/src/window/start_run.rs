//! The agent's `start_run`: a run in a new worktree of its workspace, its
//! agent given a first prompt, made as the new-run dialog makes one but
//! left unshown.

use super::*;
use crate::link::Hop;
use proto::ToolContent;
use serde_json::Value;

/// What `start_run` was asked for.
#[derive(Debug, PartialEq)]
struct Wanted {
    branch: String,
    /// The branch to start from, when not the run's own.
    from: Option<String>,
    prompt: String,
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
        let Some((w, r)) = self.run_of(&call.session) else {
            return refuse(cx, "This agent's run isn't open in Ridgerunner.".into());
        };
        let wanted = match wanted(&call.arguments) {
            Ok(wanted) => wanted,
            Err(e) => return refuse(cx, e),
        };
        let ws = &self.workspaces[w];
        let ws_host = ws.host.read(cx);
        if plain_container(&ws_host.target) {
            return refuse(
                cx,
                "Your workspace is a container opened as it is, which has one run: \
                 Ridgerunner makes no worktrees inside it. Give the user the prompt to start \
                 the work elsewhere."
                    .into(),
            );
        }
        let from = match wanted
            .from
            .or(ws_host.branch(&ws.runs[r].path).map(String::from))
        {
            Some(from) => from,
            None => {
                return refuse(
                    cx,
                    "Your run has no branch checked out, so `from` is needed: \
                     the branch to start the new one from."
                        .into(),
                );
            }
        };
        let (ws_id, ws_name, ws_host, path) =
            (ws.id, ws.name.clone(), ws.host.clone(), ws.path.clone());
        let devcontainer = ws.devcontainer;
        // The same agent as the one that asked, which wrote the prompt.
        let agent = ws.runs[r].kind;
        let credentials = self.container_defaults;
        let colors = Theme::get(cx).terminal;
        let branch = wanted.branch;
        let start = Start {
            prompt: Some(wanted.prompt),
            agent,
            quiet: true,
        };
        let this = cx.entity().downgrade();
        ws_host.update(cx, |ws_host, cx| {
            ws_host.add_worktree(
                path,
                branch.clone(),
                from.clone(),
                move |result, cx| {
                    let answer = move |cx: &mut App, result: Result<String, String>| {
                        let result = result.map(|t| vec![ToolContent::Text(t)]);
                        host.read(cx).answer_tool(id, result);
                    };
                    let folder = match result {
                        Ok(folder) => folder,
                        Err(e) => {
                            let e =
                                format!("Couldn't make a worktree for {branch} from {from}: {e}");
                            return answer(cx, Err(e));
                        }
                    };
                    let started = started(&ws_name, &branch, &from, &folder);
                    let gone = answer.clone();
                    let updated = this.update(cx, |root, cx| {
                        if devcontainer {
                            let made = format!(
                                "The worktree for {branch} was made in {folder}, \
                                 but its container didn't come up"
                            );
                            return root.container_run(
                                ws_id,
                                None,
                                folder.clone(),
                                credentials,
                                start,
                                cx,
                                move |_, result, cx| {
                                    let result = result.map(|()| started);
                                    answer(cx, result.map_err(|e| format!("{made}: {e}")));
                                },
                            );
                        }
                        let result = match root.workspace_by_id(ws_id) {
                            Some(ws) => {
                                let place = ws.plain(&folder);
                                ws.add_run(folder.clone(), place, start, colors, cx);
                                root.save(cx);
                                cx.notify();
                                Ok(started)
                            }
                            None => Err(format!(
                                "The worktree for {branch} was made in {folder}, \
                                 but its workspace closed before the run could start."
                            )),
                        };
                        answer(cx, result);
                    });
                    if updated.is_err() {
                        gone(
                            cx,
                            Err("Ridgerunner's window closed before the run started.".into()),
                        );
                    }
                },
                cx,
            )
        });
    }
}

/// The arguments of a `start_run` call, checked.
fn wanted(arguments: &str) -> Result<Wanted, String> {
    let arguments: Value = serde_json::from_str(arguments).unwrap_or_default();
    let text = |key: &str| {
        (arguments[key].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let branch = text("branch").ok_or("`branch` is missing: the new branch's name.")?;
    if !is_branch_name(branch) {
        return Err(format!(
            "`{branch}` can't be a branch's name here: use letters, digits and `-_./`, \
             not starting with `-`."
        ));
    }
    let from = text("from");
    if let Some(from) = from.filter(|f| f.starts_with('-') || f.chars().any(char::is_whitespace)) {
        return Err(format!("`{from}` isn't a branch to start from."));
    }
    let prompt = text("prompt").ok_or(
        "`prompt` is missing: the new run's agent's first message, \
         which has to stand alone, as it has none of your conversation.",
    )?;
    Ok(Wanted {
        branch: branch.into(),
        from: from.map(String::from),
        prompt: prompt.into(),
    })
}

/// A name the new-run dialog's field would take, and git won't read as an
/// option. Git refuses the rest of what it can't take, such as `..`.
fn is_branch_name(name: &str) -> bool {
    !name.starts_with('-') && (name.chars()).all(|c| c.is_alphanumeric() || "-_./".contains(c))
}

/// A workspace that is a container opened as it is: one run, no worktrees.
fn plain_container(target: &Target) -> bool {
    matches!(target.hops.last(), Some(Hop::Container { .. }))
}

/// The answer to a run started: where it is, so the agent can tell the user.
fn started(workspace: &str, branch: &str, from: &str, folder: &str) -> String {
    format!(
        "Started a run in the workspace {workspace}, on a new branch {branch} from {from}, \
         in the worktree {folder}. Its agent has your prompt and is working on it. \
         The run is in the workspace's run strip, under its tab in Ridgerunner's title bar; \
         the user's screen stayed where it was."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_run_takes_a_branch_a_prompt_and_perhaps_a_base() {
        assert_eq!(
            wanted(r#"{"branch": " fix/next ", "prompt": "Fix the next bug."}"#),
            Ok(Wanted {
                branch: "fix/next".into(),
                from: None,
                prompt: "Fix the next bug.".into(),
            })
        );
        let with_base = r#"{"branch": "b", "from": "origin/main", "prompt": "p"}"#;
        assert_eq!(
            wanted(with_base).unwrap().from.as_deref(),
            Some("origin/main")
        );
        // An empty base is the run's own branch.
        let empty_base = r#"{"branch": "b", "from": "", "prompt": "p"}"#;
        assert_eq!(wanted(empty_base).unwrap().from, None);
    }

    #[test]
    fn start_run_refuses_what_it_cant_use() {
        let error = |args: &str| wanted(args).unwrap_err();
        assert!(error(r#"{"prompt": "p"}"#).contains("`branch` is missing"));
        assert!(error(r#"{"branch": "  ", "prompt": "p"}"#).contains("`branch` is missing"));
        assert!(error(r#"{"branch": "b"}"#).contains("`prompt` is missing"));
        assert!(error(r#"{"branch": "b", "prompt": " \n"}"#).contains("`prompt` is missing"));
        assert!(error(r#"{"branch": 3, "prompt": "p"}"#).contains("`branch` is missing"));
        // Nothing git would read as an option, nor what the dialog refuses.
        assert!(error(r#"{"branch": "-D", "prompt": "p"}"#).contains("can't be a branch"));
        assert!(error(r#"{"branch": "a b", "prompt": "p"}"#).contains("can't be a branch"));
        assert!(error(r#"{"branch": "a~1", "prompt": "p"}"#).contains("can't be a branch"));
        let option_base = r#"{"branch": "b", "from": "--orphan", "prompt": "p"}"#;
        assert!(error(option_base).contains("isn't a branch to start from"));
        assert!(error("not json").contains("`branch` is missing"));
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
