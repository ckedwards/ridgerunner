//! Fix CI and Address review comments, built-ins of the Commands tab: what
//! the agent that takes one is asked, and, when a separate agent takes it,
//! the command that agent runs as, its steps shown through `ridged steps`.

use crate::sync::{PROMPT_VARIABLE, quote};
use crate::workspace::AgentKind;
use proto::{FailedCheck, PullRequest};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Ci,
    Review,
}

impl Task {
    pub fn key(self) -> &'static str {
        match self {
            Task::Ci => "builtin:ci",
            Task::Review => "builtin:review",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Task::Ci => "Fix CI",
            Task::Review => "Address review comments",
        }
    }
}

/// A task's options, open in a popover under its row: who takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub task: Task,
    /// A separate agent in the worktree, rather than the run's.
    pub separate: bool,
    /// The separate agent's model, if not the run's agent's.
    pub model: Option<String>,
    /// Its menu of models is open.
    pub models_open: bool,
}

impl Options {
    pub fn new(task: Task) -> Self {
        Self {
            task,
            separate: false,
            model: None,
            models_open: false,
        }
    }
}

/// What the agent is asked to fix the failing checks: their names, and the
/// last lines of each one's log, or its page where there's none.
pub fn ci_message(pr: &PullRequest, checks: &[FailedCheck]) -> String {
    let mut message = format!(
        "The checks of pull request #{} ({}) fail. The last lines of each failing job's log:\n",
        pr.number, pr.url
    );
    for check in checks {
        let name = match check.workflow.as_str() {
            "" => check.name.clone(),
            workflow => format!("{workflow} / {}", check.name),
        };
        match check.log.trim() {
            "" => message.push_str(&format!(
                "\n{name}: no log to show; its page is {}\n",
                check.link
            )),
            log => message.push_str(&format!("\n{name}:\n```\n{log}\n```\n")),
        }
    }
    message.push_str(
        "\nFind why they fail and fix it in this worktree, reproducing it where you can. Then \
         commit the fix and push, so the checks run again. At the end, say in a few lines what \
         was wrong and what you changed.",
    );
    message
}

/// What the agent is asked to address the review threads that aren't
/// resolved: how many, and how to read them with `gh`, as they aren't shown
/// in the app.
pub fn review_message(pr: &PullRequest, threads: u32) -> String {
    let (owner, name) = repository(&pr.url).unwrap_or(("OWNER", "REPO"));
    let count = match threads {
        1 => "1 review thread that isn't".to_string(),
        n => format!("{n} review threads that aren't"),
    };
    format!(
        "Pull request #{number} ({url}) has {count} resolved. Read them, with the code each is \
         on, with:\n\n\
         gh api graphql -f query='query($owner: String!, $name: String!, $number: Int!) {{ \
         repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ \
         reviewThreads(first: 100) {{ nodes {{ isResolved path line comments(first: 50) {{ \
         nodes {{ author {{ login }} body }} }} }} }} }} }} }}' -f owner={owner} -f name={name} \
         -F number={number}\n\n\
         Address each unresolved one in the code, then commit and push. Don't reply to them or \
         resolve them: that stays on GitHub's page. At the end, say for each what you changed, \
         or why you changed nothing.",
        number = pr.number,
        url = pr.url,
    )
}

/// A pull request's repository, from its page: `https://github.com/o/r/pull/7`
/// is (o, r).
fn repository(url: &str) -> Option<(&str, &str)> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let mut parts = rest.split('/').skip(1);
    let (owner, name) = (parts.next()?, parts.next()?);
    (parts.next()? == "pull").then_some((owner, name))
}

/// The separate agent's command line, its prompt in `PROMPT_VARIABLE`: it
/// may read and edit, run git, and read the checks and threads with `gh`.
/// What else it may run, as a build, is what the user's own settings for
/// the agent allow.
pub fn agent_command(agent: AgentKind, model: Option<&str>) -> String {
    let model = model
        .map(|m| format!(" --model {}", quote(m)))
        .unwrap_or_default();
    match agent {
        AgentKind::Claude => format!(
            "claude -p \"${PROMPT_VARIABLE}\"{model} --output-format stream-json --verbose \
             --permission-mode acceptEdits --allowedTools 'Bash(git:*)' \
             'Bash(gh run view:*)' 'Bash(gh pr checks:*)' 'Bash(gh pr view:*)' \
             'Bash(gh api graphql:*)' Read Edit MultiEdit Write Grep Glob"
        ),
        AgentKind::Copilot => format!(
            "copilot -p \"${PROMPT_VARIABLE}\"{model} --output-format json \
             --allow-tool 'shell(git:*)' --allow-tool 'shell(gh run)' \
             --allow-tool 'shell(gh api)' --allow-tool write"
        ),
    }
}

/// The script a separate agent runs as: `command`, its stream of events
/// made steps by `ridged steps`, ending as the agent does.
pub fn script(agent: AgentKind, command: &str) -> String {
    let kind = match agent {
        AgentKind::Claude => "claude",
        AgentKind::Copilot => "copilot",
    };
    // The agent's exit comes out on 3, past the pipe, which would end as
    // its last program does.
    format!(
        r#"if [ -z "${{RIDGED:-}}" ]; then
  {command} </dev/null
  exit $?
fi
exec 4>&1
code=$( {{ {{ ( {command} ) </dev/null 3>&- 4>&-; echo $? >&3; }} | "$RIDGED" steps {kind} >&4 3>&- 4>&-; }} 3>&1 )
exit "${{code:-1}}"
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr() -> PullRequest {
        PullRequest {
            number: 45,
            title: "t".into(),
            url: "https://github.com/o/r/pull/45".into(),
            state: "OPEN".into(),
            draft: false,
            review: None,
            checks: (1, 2, 0),
            base: "master".into(),
            auto_merge: None,
        }
    }

    #[test]
    fn fix_ci_gives_each_failing_check_with_its_log() {
        let checks = [
            FailedCheck {
                name: "Build and test".into(),
                workflow: "CI".into(),
                link: "https://github.com/o/r/actions/runs/1/job/2".into(),
                log: "error: it broke".into(),
            },
            FailedCheck {
                name: "ext".into(),
                workflow: String::new(),
                link: "https://ci.example/1".into(),
                log: String::new(),
            },
        ];
        let message = ci_message(&pr(), &checks);
        assert!(
            message.starts_with(
                "The checks of pull request #45 (https://github.com/o/r/pull/45) fail."
            )
        );
        assert!(message.contains("\nCI / Build and test:\n```\nerror: it broke\n```\n"));
        assert!(message.contains("\next: no log to show; its page is https://ci.example/1\n"));
        assert!(message.contains("commit the fix and push"));
    }

    #[test]
    fn review_comments_are_read_with_gh_and_left_on_github() {
        let message = review_message(&pr(), 3);
        assert!(message.starts_with("Pull request #45 (https://github.com/o/r/pull/45) has 3 review threads that aren't resolved."));
        assert!(message.contains("-f owner=o -f name=r -F number=45"));
        assert!(message.contains("Don't reply to them or resolve them"));
        assert!(review_message(&pr(), 1).contains("has 1 review thread that isn't resolved."));
        assert_eq!(
            repository("https://github.com/o/r/pull/45"),
            Some(("o", "r"))
        );
        assert_eq!(repository("https://github.com/o/r"), None);
    }

    #[test]
    fn a_separate_agent_may_edit_and_read_github_but_not_merge() {
        let claude = agent_command(AgentKind::Claude, Some("claude-sonnet-5-5"));
        assert!(claude.starts_with("claude -p \"$RIDGE_PROMPT\" --model claude-sonnet-5-5 "));
        assert!(claude.contains("'Bash(gh run view:*)'"));
        assert!(!claude.contains("'Bash(gh:*)'"), "no gh pr merge");
        let copilot = agent_command(AgentKind::Copilot, None);
        assert!(copilot.starts_with("copilot -p \"$RIDGE_PROMPT\" --output-format json "));
        assert!(!copilot.contains("shell(gh pr)"), "no gh pr merge");
    }

    /// The script ends as its agent does, through `ridged steps` and
    /// without it, here a stand-in agent and a stand-in `ridged`.
    #[test]
    fn the_script_ends_as_its_agent_does() {
        let dir = std::env::temp_dir().join(format!("fixes-script-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ridged = dir.join("ridged");
        std::fs::write(
            &ridged,
            "#!/bin/sh\n[ \"$1\" = steps ] || exit 9\nsed 's/^/step: /'\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ridged, std::fs::Permissions::from_mode(0o755)).unwrap();
        let run = |agent: &str, with_ridged: bool| {
            let mut sh = std::process::Command::new("sh");
            sh.arg("-c")
                .arg(script(AgentKind::Claude, agent))
                .env_remove("RIDGED");
            if with_ridged {
                sh.env("RIDGED", &ridged);
            }
            let out = sh.output().unwrap();
            (
                out.status.code(),
                String::from_utf8_lossy(&out.stdout).into_owned(),
            )
        };
        assert_eq!(run("echo fixed", true), (Some(0), "step: fixed\n".into()));
        assert_eq!(
            run("{ echo gave up; exit 3; }", true),
            (Some(3), "step: gave up\n".into())
        );
        assert_eq!(
            run("{ echo gave up; exit 3; }", false),
            (Some(3), "gave up\n".into())
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
