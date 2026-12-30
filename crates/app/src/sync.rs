//! Sync stack, a built-in of the Commands tab: what it runs, as a script for
//! `sh` run as a command, and what its end means. The plain way first: `gh
//! stack rebase`, or a fetch and `git rebase` for a branch in no stack. On a
//! conflict, a separate agent in the worktree resolves it, its steps shown
//! through `ridged steps`, and runs the project's checks on the result; then,
//! with Push after and the checks passing, `gh stack sync` or a push.

use crate::checks::{self, Check};
use crate::workspace::AgentKind;

/// The script's exit when the agent stopped and the rebase is left going:
/// for Hand to Claude, Abort and a shell.
pub const STOPPED: u32 = 76;

/// The variable the agent's prompt is given in, as the script is in
/// `commands::LINE_VARIABLE`: nothing to quote.
pub const PROMPT_VARIABLE: &str = "RIDGE_PROMPT";

/// The variable the agent's prompt for a clean rebase that broke the checks
/// is given in: the script puts it in `PROMPT_VARIABLE` for the agent.
pub const FIX_PROMPT_VARIABLE: &str = "RIDGE_FIX_PROMPT";

/// Sync stack's options, as it opens with them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// The whole stack, rather than up to this branch.
    pub whole: bool,
    pub push: bool,
    /// The project's checks are run after a clean rebase too, not only
    /// after a conflict.
    pub check_clean: bool,
    /// The model for a conflict, if not the run's agent's.
    pub model: Option<String>,
    /// Its menu of models is open.
    pub models_open: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            whole: true,
            push: true,
            check_clean: false,
            model: None,
            models_open: false,
        }
    }
}

/// What its options say it's needed for, if anything: "main moved · will
/// conflict in src/money.rs". `stack` is the stack's branches from the
/// bottom, none for a branch alone: what moved is what the first branch
/// behind goes into.
pub fn need(state: &proto::SyncState, stack: &[String]) -> Option<String> {
    let trunk = state.trunk.trim_start_matches("origin/");
    let mut parts = Vec::new();
    if let Some(first) = state.behind.first() {
        let below = match stack.iter().position(|b| b == first) {
            Some(i) if i > 0 => stack[i - 1].as_str(),
            _ => trunk,
        };
        parts.push(format!("{below} moved"));
    }
    let files: Vec<&str> = (state.conflicts.iter())
        .flat_map(|(_, files)| files.iter().map(String::as_str))
        .collect();
    if !files.is_empty() {
        parts.push(format!("will conflict in {}", files.join(", ")));
    }
    match state.unpushed.len() {
        _ if !state.behind.is_empty() => {}
        0 => {}
        1 => parts.push("1 branch to push".into()),
        n => parts.push(format!("{n} branches to push")),
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// What Sync stack does, as its options set it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The stack's branches from the bottom, or none for a branch in no
    /// stack.
    pub stack: Option<Vec<String>>,
    /// The branch checked out.
    pub branch: String,
    /// The branch the stack goes into, or the branch does.
    pub trunk: String,
    /// The whole stack, rather than up to this branch.
    pub whole: bool,
    pub push: bool,
    /// The checks are run after a clean rebase too.
    pub check_clean: bool,
    /// The agent for a conflict, the run's kind, and its model, if not its
    /// default.
    pub agent: AgentKind,
    pub model: Option<String>,
    /// The project's build, lint and test commands, which the agent runs
    /// once it has resolved the conflicts.
    pub checks: Vec<Check>,
}

impl Plan {
    /// Its name, in the list and its output.
    pub fn name(&self) -> &'static str {
        match self.stack {
            Some(_) => "Sync stack",
            None => "Sync branch",
        }
    }

    pub fn rebase(&self) -> String {
        match (&self.stack, self.whole) {
            (Some(_), true) => "gh stack rebase".into(),
            (Some(_), false) => "gh stack rebase --downstack".into(),
            (None, _) => format!(
                "git fetch origin {trunk} && git rebase origin/{trunk}",
                trunk = quote(&self.trunk)
            ),
        }
    }

    pub fn continue_rebase(&self) -> &'static str {
        match self.stack {
            Some(_) => "gh stack rebase --continue",
            None => "git rebase --continue",
        }
    }

    pub fn abort(&self) -> &'static str {
        match self.stack {
            Some(_) => "gh stack rebase --abort",
            None => "git rebase --abort",
        }
    }

    /// Whether its plain first step pushes too: `gh stack sync`, for the
    /// whole stack with Push after, unless a clean rebase is checked before
    /// the push.
    pub fn plain_pushes(&self) -> bool {
        self.stack.is_some() && self.whole && self.push && !self.checks_clean()
    }

    /// Whether the checks run after a clean rebase: asked for, with some to
    /// run.
    pub fn checks_clean(&self) -> bool {
        self.check_clean && !self.checks.is_empty()
    }

    /// The branch a clean rebase is checked on: the top of those it moves,
    /// which holds the others.
    fn checked_branch(&self) -> String {
        self.moved()
            .last()
            .cloned()
            .unwrap_or_else(|| self.branch.clone())
    }

    /// Its plain first step: `gh stack sync` when that pushes too, else the
    /// rebase.
    pub fn plain(&self) -> String {
        match self.plain_pushes() {
            true => "gh stack sync".into(),
            false => self.rebase(),
        }
    }

    /// How it pushes, after the rebase: with a lease, as a rebased branch
    /// needs. Not `gh stack sync`, whose own push doesn't force: after a
    /// rebase that moved a branch it fails, says so, and exits 0.
    pub fn push_command(&self) -> &'static str {
        match self.stack {
            Some(_) => "gh stack push",
            None => "git push --force-with-lease origin HEAD",
        }
    }

    /// The branches it may move, to say how to set them back.
    fn moved(&self) -> Vec<String> {
        match &self.stack {
            Some(branches) if self.whole => branches.clone(),
            Some(branches) => {
                let at = branches.iter().position(|b| *b == self.branch);
                branches[..=at.unwrap_or(branches.len() - 1)].to_vec()
            }
            None => vec![self.branch.clone()],
        }
    }

    /// How the agent carries a fix on a stack's lower branch up through the
    /// branches above it that this sync moves, run from the branch checked
    /// out: the rebase again, without fetching.
    fn carry_up(&self) -> String {
        format!("{} --no-trunk", self.rebase())
    }

    /// What each moved branch must hold once rebased, as (held, holder):
    /// the one below, and for a branch in no stack, its trunk as fetched.
    fn checks(&self) -> Vec<(String, String)> {
        let moved = self.moved();
        match &self.stack {
            Some(_) => moved
                .windows(2)
                .map(|w| (w[0].clone(), w[1].clone()))
                .collect(),
            None => vec![(format!("origin/{}", self.trunk), "HEAD".into())],
        }
    }
}

/// What the agent is asked: to resolve the rebase's conflicts and go on
/// until it's done; then to run the project's checks and fix what the rebase
/// broke; and to end with a report the app reads back, a line each.
pub fn prompt(plan: &Plan) -> String {
    let what = match &plan.stack {
        Some(_) => format!(
            "`{}` stopped on a conflict, rebasing the stack of `{}` onto `{}`",
            plan.rebase(),
            plan.branch,
            plan.trunk
        ),
        None => format!(
            "`git rebase` stopped on a conflict, rebasing `{}` onto `origin/{}`",
            plan.branch, plan.trunk
        ),
    };
    let resolve = format!(
        "{what}. Resolve each conflict, keeping what both sides meant: read the files and the \
         commits on each side as you need. Then `git add` the files and run `{cont}`, and again \
         for each conflict it stops on, until the rebase is done. Don't push, and don't abort \
         the rebase. If you can't resolve a conflict with confidence, stop and say why, leaving \
         the rebase as it is.",
        cont = plan.continue_rebase()
    );
    let check = check_section(
        plan,
        "Then check that the result builds and passes: each side was fine alone, but \
         together they may not be, as when one side adds a field to a struct the other side's \
         new code builds.",
        match plan.stack {
            Some(_) => {
                "Check each branch you resolved a conflict on, from the bottom of the stack: \
                 check it out (`git checkout <branch>`) and run"
            }
            None => "Run",
        },
    );
    format!(
        "{resolve}\n\n{check}\n\n{}",
        report(
            plan,
            "One line for each file you resolved, as `path: what you kept, and why`; "
        )
    )
}

/// What the agent is asked when a rebase went through with no conflict but
/// broke the project's checks: to fix what the rebase broke, and report as
/// after a conflict. The script adds the check that failed first.
pub fn fix_prompt(plan: &Plan) -> String {
    let what = match &plan.stack {
        Some(_) => format!(
            "`{}` rebased the stack of `{}` onto `{}`",
            plan.rebase(),
            plan.branch,
            plan.trunk
        ),
        None => format!(
            "`git rebase` rebased `{}` onto `origin/{}`",
            plan.branch, plan.trunk
        ),
    };
    let top = plan.checked_branch();
    let check = check_section(
        plan,
        &format!(
            "{what} with no conflict, but the project's checks fail on `{top}`: each side was \
             fine alone, but together they aren't, as when one side adds a field to a struct \
             the other side's new code builds."
        ),
        &match plan.stack {
            Some(_) => "Find the lowest branch it breaks on, from the bottom of the stack: \
                        check it out (`git checkout <branch>`) and run"
                .to_string(),
            None => "Run".to_string(),
        },
    );
    format!("{check} Don't push.\n\n{}", report(plan, ""))
}

/// The part of a prompt on the project's checks: `why` they're run, `run`
/// leading into their list, how to fix what fails and where the fix goes.
fn check_section(plan: &Plan, why: &str, run: &str) -> String {
    if plan.checks.is_empty() {
        return "The project has no build, lint or test commands that Ridgerunner knows of, so \
                the result can't be checked: say so in your report, as below."
            .to_string();
    }
    let fix_goes = match &plan.stack {
        Some(_) => format!(
            " For a fix on a branch below `{branch}`, then check out `{branch}` and run \
             `{carry}`, which carries it up the stack. End with `{branch}` checked out.",
            branch = plan.branch,
            carry = plan.carry_up()
        ),
        None => String::new(),
    };
    format!(
        "{why} {run} the project's checks:\n{list}\n{how} {inst}\n\n\
         Fix what the rebase broke: code that no longer fits the other side's changes. Don't \
         fix failures that were already there on either side before the rebase; report them. \
         Commit each fix on its own, after the rebased commits of the branch it breaks, as the \
         repository's commit rules say, so what the sync changed beyond the conflicts can be \
         seen apart.{fix_goes} Run the checks again until they pass, or until you can't fix \
         what fails with confidence.",
        list = checks::listed(&plan.checks),
        how = checks::HOW_TO_RUN,
        inst = checks::instructions(plan.agent),
    )
}

/// The report the agent ends with, which the app reads back: `first`, as
/// the line for each file resolved, then its fixes and checks.
fn report(plan: &Plan, first: &str) -> String {
    let rest = match plan.checks.is_empty() {
        true => "and last, `Not checked: why`.",
        false => {
            "one for each change beyond the conflicts, as `Fixed: path: what you changed, and \
             why`; and one for each check, as `Passed: command`, `Failed: command: what fails` \
             for what the rebase broke that you couldn't fix, or `Already failing: command: \
             what fails, and on which side`; or, if you couldn't run them, `Not checked: why`."
        }
    };
    format!(
        "At the end, write a report, a line for each thing in a short sentence, and nothing \
         else: no commands, branches or state, which are shown already. {first}{rest}"
    )
}

/// The separate agent's command line, its prompt in `PROMPT_VARIABLE`: it
/// may read, edit, and run git, `gh stack` and the project's checks, and
/// says what it does as a stream of events.
pub fn agent_command(plan: &Plan) -> String {
    let model = (plan.model.as_ref())
        .map(|m| format!(" --model {}", quote(m)))
        .unwrap_or_default();
    match plan.agent {
        // Waxwing's separate agent is Claude Code's (`AgentKind::separate`).
        AgentKind::Claude | AgentKind::Waxwing => format!(
            "claude -p \"${PROMPT_VARIABLE}\"{model} --output-format stream-json --verbose \
             --permission-mode acceptEdits --allowedTools 'Bash(git:*)' 'Bash(gh stack:*)' \
             {checks}Read Edit MultiEdit Write Grep Glob",
            checks = spaced(checks::claude_rules(&plan.checks)),
        ),
        AgentKind::Copilot => format!(
            "copilot -p \"${PROMPT_VARIABLE}\"{model} --output-format json \
             --allow-tool 'shell(git:*)' --allow-tool 'shell(gh stack)' {checks}--allow-tool \
             write",
            checks = spaced(checks::copilot_rules(&plan.checks)),
        ),
    }
}

/// Words with a space after them, or nothing.
pub fn spaced(words: String) -> String {
    match words.is_empty() {
        true => words,
        false => words + " ",
    }
}

/// The lines the script prints as it goes, which `progress` reads back for
/// its steps.
const UNDO: &str = "To undo, set each branch back:";
const STOPPED_AT: &str = "Stopped on a conflict at ";
const AGENT_STARTS: &str = "A separate agent resolves it: ";
const AGENT_FIXES: &str = "A separate agent fixes what the rebase broke: ";
const CHECK_STARTS: &str = "Running the check: ";
const CHECK_PASSED: &str = "The check passed: ";
const CHECK_FAILED: &str = "The check failed: ";
const AGENT_ENDED: &str = "The agent ended at ";
const LEFT_AT: &str = "Left mid-rebase at ";
const NOT_DONE: &str = "The rebase isn't done: ";
const NO_CONFLICT: &str = "It stopped, with no conflict to resolve.";
const CHECKS_STOP: &str = "Stopped after the rebase: ";
const STILL_FAIL: &str = "the checks still fail: ";
const UNREPORTED: &str = "the agent didn't say how the checks went";
const SYNCED: &str = "Synced.";

/// The script Sync stack runs, with `agent` as the agent's command line:
/// plain first, `gh stack sync` when it pushes the whole stack, else the
/// rebase; on a conflict, the agent; then the push, unless done.
pub fn script(plan: &Plan, agent: &str) -> String {
    let kind = match plan.agent {
        AgentKind::Claude | AgentKind::Waxwing => "claude",
        AgentKind::Copilot => "copilot",
    };
    let branches: Vec<String> = plan.moved().iter().map(|b| quote(b)).collect();
    // Where in the stack it stopped: "2 of 3".
    let position = match &plan.stack {
        Some(stack) if !stack.is_empty() => format!(
            "  for b in {}; do i=$((i + 1)); [ \"$b\" = \"$head\" ] && at=\", $i of {}\"; done\n",
            stack.iter().map(|b| quote(b)).collect::<Vec<_>>().join(" "),
            stack.len()
        ),
        _ => String::new(),
    };
    let checks: String = (plan.checks().iter())
        .map(|(held, holder)| {
            format!(
                "  if ! git merge-base --is-ancestor {h} {r} 2>/dev/null; then\n    \
                 step \"{NOT_DONE}{holder} doesn't hold {held}.\"; exit {STOPPED}\n  fi\n",
                h = quote(held),
                r = quote(holder),
            )
        })
        .collect();
    // The agent's last word on each check, from its report: the push goes
    // only with none still failing, and with some word on them at all.
    let verdict = match plan.checks.is_empty() {
        true => String::new(),
        false => format!(
            r#"  failing=$(awk '
    {{ sub(/^[[:space:]]*[-*]?[[:space:]]*/, ""); gsub(/[*`]/, "") }}
    /^(Passed|Failed|Already failing|Not checked):/ {{ said = 1 }}
    /^(Passed|Failed|Already failing): / {{
      label = $0; sub(/: .*/, "", label)
      command = $0; sub(/^[^:]*: /, "", command); sub(/: .*/, "", command)
      last[command] = label
    }}
    END {{
      for (c in last) if (last[c] == "Failed") list = list (list ? ", " : "") c
      if (list) print list; else if (!said) print "-"
    }}' "$said")
  if [ "$failing" = "-" ]; then
    step "{CHECKS_STOP}{UNREPORTED}."; exit {STOPPED}
  elif [ -n "$failing" ]; then
    step "{CHECKS_STOP}{STILL_FAIL}$failing."; exit {STOPPED}
  fi
"#
        ),
    };
    // `gh stack sync` backs out of a conflict: the rebase stops on it.
    let retry = match plan.plain_pushes() {
        true => format!(
            "if [ \"$code\" -ne 0 ] && ! mid_rebase; then\n  step '$ {rebase}'\n  {rebase}\n  code=$?\nfi\n",
            rebase = plan.rebase()
        ),
        false => String::new(),
    };
    let push = match plan.push {
        true => format!(
            "step '$ {cmd}'\n{cmd} || exit $?\n",
            cmd = plan.push_command()
        ),
        false => String::new(),
    };
    // After a clean rebase, the checks, if asked for, on the top branch it
    // moved, up to the first that fails; then the agent, for that one.
    let clean = match plan.checks_clean() {
        false => String::new(),
        true => {
            let top = plan.checked_branch();
            let (to_top, back) = match top == plan.branch {
                true => (String::new(), String::new()),
                false => (
                    format!("  git checkout -q {} || exit $?\n", quote(&top)),
                    format!("  git checkout -q {} || exit $?\n", quote(&plan.branch)),
                ),
            };
            let runs: String = (plan.checks.iter())
                .map(|check| {
                    let shown = check.shown();
                    format!(
                        "  if [ -z \"$failed\" ]; then\n    \
                         step {starts}\n    \
                         ( {shown} ) </dev/null\n    \
                         c=$?\n    \
                         if [ \"$c\" -eq 0 ]; then step {passed}\n    \
                         else step {failed_step}\", with exit $c.\"; failed={q}; fi\n  fi\n",
                        starts = quote(&format!("{CHECK_STARTS}{shown}")),
                        passed = quote(&format!("{CHECK_PASSED}{shown}")),
                        failed_step = quote(&format!("{CHECK_FAILED}{shown}")),
                        q = quote(&shown),
                    )
                })
                .collect();
            format!(
                "else\n{to_top}  failed=''\n{runs}{back}  if [ -n \"$failed\" ]; then\n    \
                 {PROMPT_VARIABLE}=\"${{{FIX_PROMPT_VARIABLE}:-}} The check that failed first: \\`$failed\\`.\"\n    \
                 export {PROMPT_VARIABLE}\n    \
                 run_agent '{AGENT_FIXES}'\n  fi\n"
            )
        }
    };
    format!(
        r#"set -u
export GIT_EDITOR=true GIT_SEQUENCE_EDITOR=true GH_PROMPT_DISABLED=1
step() {{ printf '\n\033[1m%s\033[0m\n' "$*"; }}
rebase_dir() {{
  for d in rebase-merge rebase-apply; do
    p=$(git rev-parse --git-path "$d")
    if [ -d "$p" ]; then printf '%s' "$p"; return 0; fi
  done
  return 1
}}
mid_rebase() {{ rebase_dir >/dev/null; }}
where_stopped() {{
  d=$(rebase_dir) || return 0
  head=$(cat "$d/head-name" 2>/dev/null); head=${{head#refs/heads/}}
  n=$(cat "$d/msgnum" "$d/next" 2>/dev/null | head -n 1)
  m=$(cat "$d/end" "$d/last" 2>/dev/null | head -n 1)
  at=""; i=0
{position}  printf '%s%s, commit %s of %s (%s)' "$head" "$at" "$n" "$m" \
    "$(git log -1 --format='%h "%s"' REBASE_HEAD 2>/dev/null)"
}}
conflicted() {{ git diff --name-only --diff-filter=U | tr '\n' ',' | sed 's/,$//; s/,/, /g'; }}
run_agent() {{
  step "$1{name}, at $(date +%H:%M:%S)."
  said=$(mktemp); trap 'rm -f "$said"' EXIT
  if [ -n "${{RIDGED:-}}" ]; then
    {agent} </dev/null | "$RIDGED" steps {kind} | tee "$said"
  else
    {agent} </dev/null | tee "$said"
  fi
  step "{AGENT_ENDED}$(date +%H:%M:%S)."
  if mid_rebase; then
    left=$(conflicted)
    step "{LEFT_AT}$(where_stopped); still conflicting: ${{left:-nothing}}."
    exit {STOPPED}
  fi
{checks}{verdict}}}
step '{UNDO}'
for b in {branches}; do
  printf '  git update-ref refs/heads/%s %s\n' "$b" "$(git rev-parse -q --verify "refs/heads/$b")"
done
step '$ {plain}'
{plain}
code=$?
{retry}if [ "$code" -ne 0 ]; then
  if ! mid_rebase; then
    step '{NO_CONFLICT}'; exit "$code"
  fi
  files=$(conflicted)
  step "{STOPPED_AT}$(where_stopped)${{files:+, in $files}}."
  run_agent '{AGENT_STARTS}'
{clean}fi
{push}step '{SYNCED}'
"#,
        branches = branches.join(" "),
        plain = plan.plain(),
        name = plan.agent.short(),
    )
}

/// How Sync stack went, read back from its output's step lines: what ran,
/// where it stopped, what the agent did and what's left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// The commands that set each moved branch back.
    pub undo: Vec<String>,
    /// The plain first step's command.
    pub plain: Option<String>,
    /// Where the rebase stopped on a conflict, and in which files.
    pub stopped_at: Option<(String, Vec<String>)>,
    pub agent: Option<AgentPart>,
    /// Where the rebase was left going, and the files still conflicting.
    pub left: Option<(String, Vec<String>)>,
    /// Why the rebase isn't done, with none going: the agent aborted it.
    pub not_done: Option<String>,
    /// Why it stopped with the rebase done: the checks that still fail, or
    /// none if the agent didn't say how they went.
    pub checks_stopped: Option<Vec<String>>,
    /// The checks run after a clean rebase, each passed, failed, or
    /// running, as none.
    pub clean_checks: Vec<(String, Option<bool>)>,
    /// It failed with no conflict to resolve.
    pub no_conflict: bool,
    /// The push's command, once started.
    pub push: Option<String>,
    pub synced: bool,
}

/// The separate agent's part, from its step lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentPart {
    /// Its name, Claude or Copilot.
    pub name: String,
    /// The model it said it started with.
    pub model: Option<String>,
    /// When it started and ended, as the host's clock said: 14:27:03.
    pub from: Option<String>,
    pub to: Option<String>,
    /// The tools it used, one a line: "Read src/money.rs", "$ cargo test".
    pub steps: Vec<String>,
    /// What it said, a paragraph each.
    pub said: Vec<String>,
    /// What it said, a line each.
    pub lines: Vec<String>,
    /// How it ended, by its own account: finished, or stopped and why.
    pub stopped: Option<String>,
    /// It was started for a clean rebase that broke the checks, not for a
    /// conflict.
    pub fixing: bool,
}

impl AgentPart {
    /// What it said last: what it resolved, or why it stopped.
    pub fn last_words(&self) -> Option<&str> {
        self.said
            .last()
            .map(String::as_str)
            .or(self.stopped.as_deref())
    }

    /// What it said it did with each file, one line each as its prompt
    /// asks: `path: what it kept, and why`. The last line for a file wins.
    pub fn resolutions(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (file, what) in self.lines.iter().filter_map(|l| file_line(l)) {
            out.retain(|(f, _)| *f != file);
            out.push((file, what));
        }
        out
    }

    /// What it said of each check, as its prompt asks: `Passed: command`,
    /// `Failed: command: what fails`. The last line for a command wins.
    pub fn checks(&self) -> Vec<(String, Checked)> {
        let mut out: Vec<(String, Checked)> = Vec::new();
        for line in &self.lines {
            let Some((label, rest)) = labeled(line) else {
                continue;
            };
            let (command, what) = command_and_what(&rest);
            let checked = match label {
                "Passed" => Checked::Passed,
                "Failed" => Checked::Failed(what),
                "Already failing" => Checked::AlreadyFailing(what),
                _ => continue,
            };
            out.retain(|(c, _)| *c != command);
            out.push((command, checked));
        }
        out
    }

    /// What it said it changed beyond the conflicts: `Fixed: path: what`.
    pub fn fixes(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for line in &self.lines {
            if let Some(("Fixed", rest)) = labeled(line)
                && let Some((file, what)) = file_line(&rest)
            {
                out.retain(|(f, _)| *f != file);
                out.push((file, what));
            }
        }
        out
    }

    /// Why it couldn't check the result, if it said so: `Not checked: why`.
    pub fn not_checked(&self) -> Option<String> {
        (self.lines.iter().rev())
            .filter_map(|l| labeled(l))
            .find(|(label, _)| *label == "Not checked")
            .map(|(_, why)| why)
    }

    /// Whether it has run a check: a command that isn't git's or `gh
    /// stack`'s, the only others it may run.
    pub fn checking(&self) -> bool {
        self.steps.iter().any(|s| is_check_step(s))
    }

    /// How long it took, from its clock times, in seconds.
    pub fn seconds(&self) -> Option<u32> {
        let from = clock_seconds(self.from.as_deref()?)?;
        let to = clock_seconds(self.to.as_deref()?)?;
        Some((to + 86_400 - from) % 86_400)
    }
}

/// How a check went, by the agent's account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checked {
    Passed,
    /// The rebase broke it and the agent couldn't fix it: what fails.
    Failed(String),
    /// It failed before the rebase too: what fails, and on which side.
    AlreadyFailing(String),
}

/// Whether a step of the agent's is a check it ran: a command, not git's or
/// `gh stack`'s.
pub fn is_check_step(step: &str) -> bool {
    step.strip_prefix("$ ").is_some_and(|command| {
        let first = command.split_whitespace().next().unwrap_or("");
        first != "git" && !command.starts_with("gh stack")
    })
}

/// A line of the agent's report that starts with one of its labels, as
/// `Passed: cargo test`: the label and the rest, perhaps as a list item or
/// in bold.
fn labeled(line: &str) -> Option<(&'static str, String)> {
    let line = line.trim().trim_start_matches(['-', '*', '•']).trim_start();
    let line = line.replace("**", "");
    [
        "Passed",
        "Failed",
        "Already failing",
        "Not checked",
        "Fixed",
    ]
    .into_iter()
    .find_map(|label| {
        let rest = line.strip_prefix(label)?.strip_prefix(':')?;
        Some((label, rest.trim().to_string()))
    })
}

/// `command: what` from a line's rest, the command perhaps as code.
fn command_and_what(rest: &str) -> (String, String) {
    if let Some(code) = rest.strip_prefix('`')
        && let Some((command, after)) = code.split_once('`')
    {
        let what = after.trim_start().trim_start_matches(':').trim();
        return (command.to_string(), what.to_string());
    }
    match rest.split_once(": ") {
        Some((command, what)) => (command.trim().to_string(), what.trim().to_string()),
        None => (rest.trim().to_string(), String::new()),
    }
}

/// A time of day, 14:27:03, as seconds since midnight.
pub fn clock_seconds(clock: &str) -> Option<u32> {
    let mut parts = clock.split(':').map(|p| p.parse::<u32>().ok());
    let (h, m, s) = (parts.next()??, parts.next()??, parts.next()??);
    Some(h * 3600 + m * 60 + s)
}

/// `path: what` from a line of the agent's, the path perhaps as code or
/// bold and the line perhaps a list item.
fn file_line(line: &str) -> Option<(String, String)> {
    let line = line.trim().trim_start_matches(['-', '*', '•']).trim_start();
    let (path, what) = line.split_once(':')?;
    let path = path.trim_matches(['`', '*']);
    let what = what.trim_start_matches(['`', '*']).trim();
    let looks_like_a_path = !path.is_empty()
        && !path.contains(char::is_whitespace)
        && (path.contains('/') || path.contains('.'));
    (looks_like_a_path && !what.is_empty()).then(|| (path.to_string(), what.to_string()))
}

fn files(list: &str) -> Vec<String> {
    (list.split(", "))
        .map(str::trim)
        .filter(|f| !f.is_empty() && *f != "nothing")
        .map(str::to_string)
        .collect()
}

/// Its output without the terminal's colors, as the script's own run shows
/// it; `ridged` keeps it so already.
fn plain_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        if c != '\r' {
            out.push(c);
        }
    }
    out
}

/// Reads Sync stack's output, so far or whole, into its steps.
pub fn progress(text: &str) -> Progress {
    let mut p = Progress::default();
    let mut in_undo = false;
    let mut paragraph: Vec<String> = Vec::new();
    let end_paragraph = |agent: &mut AgentPart, paragraph: &mut Vec<String>| {
        if !paragraph.is_empty() {
            agent.said.push(paragraph.join(" "));
            paragraph.clear();
        }
    };
    for line in plain_text(text).lines() {
        if line == UNDO {
            in_undo = true;
            continue;
        }
        if in_undo {
            match line.trim_start().strip_prefix("git update-ref ") {
                Some(_) => {
                    p.undo.push(line.trim().to_string());
                    continue;
                }
                None if line.trim().is_empty() => continue,
                None => in_undo = false,
            }
        }
        let agent_going = p.agent.as_ref().is_some_and(|a| a.to.is_none());
        if let Some(rest) = line.strip_prefix(AGENT_ENDED) {
            if let Some(agent) = &mut p.agent {
                end_paragraph(agent, &mut paragraph);
                agent.to = Some(rest.trim_end_matches('.').to_string());
            }
        } else if agent_going {
            let agent = p.agent.as_mut().expect("going");
            if let Some(model) = line.strip_prefix("Started, with ") {
                agent.model = Some(model.trim_end_matches('.').to_string());
            } else if line == "The agent finished." {
                end_paragraph(agent, &mut paragraph);
            } else if let Some(why) = line.strip_prefix("The agent stopped: ") {
                end_paragraph(agent, &mut paragraph);
                agent.stopped = Some(why.trim_end_matches('.').to_string());
            } else if line.starts_with("  ") && !line.trim().is_empty() {
                end_paragraph(agent, &mut paragraph);
                agent.steps.push(line.trim().to_string());
            } else if line.trim().is_empty() {
                end_paragraph(agent, &mut paragraph);
            } else {
                paragraph.push(line.trim().to_string());
                agent.lines.push(line.trim().to_string());
            }
        } else if let Some(command) = line.strip_prefix("$ ") {
            match (&p.plain, &p.agent, &p.stopped_at) {
                (None, _, _) => p.plain = Some(command.to_string()),
                // Its retry, with the rebase that stops on the conflict.
                (Some(_), None, None) if command.starts_with("gh stack rebase") => {}
                _ => p.push = Some(command.to_string()),
            }
        } else if let Some(rest) = line.strip_prefix(STOPPED_AT) {
            let rest = rest.trim_end_matches('.');
            let (at, list) = rest.rsplit_once(", in ").unwrap_or((rest, ""));
            p.stopped_at = Some((at.to_string(), files(list)));
        } else if let Some(command) = line.strip_prefix(CHECK_STARTS) {
            p.clean_checks.push((command.to_string(), None));
        } else if line.starts_with(CHECK_PASSED) {
            if let Some(last) = p.clean_checks.last_mut() {
                last.1 = Some(true);
            }
        } else if line.starts_with(CHECK_FAILED) {
            if let Some(last) = p.clean_checks.last_mut() {
                last.1 = Some(false);
            }
        } else if let Some((rest, fixing)) = (line.strip_prefix(AGENT_STARTS).map(|r| (r, false)))
            .or_else(|| line.strip_prefix(AGENT_FIXES).map(|r| (r, true)))
        {
            let rest = rest.trim_end_matches('.');
            let (name, from) = match rest.rsplit_once(", at ") {
                Some((name, from)) => (name, Some(from.to_string())),
                None => (rest, None),
            };
            p.agent = Some(AgentPart {
                name: name.to_string(),
                from,
                fixing,
                ..AgentPart::default()
            });
        } else if let Some(rest) = line.strip_prefix(LEFT_AT) {
            let rest = rest.trim_end_matches('.');
            let (at, list) = (rest.split_once("; still conflicting: ")).unwrap_or((rest, ""));
            p.left = Some((at.to_string(), files(list)));
        } else if let Some(rest) = line.strip_prefix(CHECKS_STOP) {
            let rest = rest.trim_end_matches('.');
            p.checks_stopped = Some(match rest.strip_prefix(STILL_FAIL) {
                Some(list) => files(list),
                None => Vec::new(),
            });
        } else if let Some(why) = line.strip_prefix(NOT_DONE) {
            p.not_done = Some(why.trim_end_matches('.').to_string());
        } else if line == NO_CONFLICT {
            p.no_conflict = true;
        } else if line == SYNCED {
            p.synced = true;
        }
    }
    if let Some(agent) = &mut p.agent {
        end_paragraph(agent, &mut paragraph);
    }
    p
}

/// What Hand to Claude sends the run's agent when Sync stack's agent
/// stopped: where the rebase is, what's resolved and what isn't, why it
/// stopped and its output, then how to finish or give up.
pub fn hand_over(plan: &Plan, progress: &Progress, model: Option<&str>, output: &str) -> String {
    let what = match &plan.stack {
        Some(_) => format!("this run's stack (`{}`)", plan.rebase()),
        None => format!("{} onto origin/{} (`git rebase`)", plan.branch, plan.trunk),
    };
    let agent = progress.agent.as_ref();
    let name = agent.map_or(plan.agent.short(), |a| a.name.as_str());
    let model = (agent.and_then(|a| a.model.as_deref()))
        .or(model)
        .map(|m| format!(" ({})", model_name(m)))
        .unwrap_or_default();
    let push = match plan.push {
        true => format!(" and push (`{}`)", plan.push_command()),
        false => String::new(),
    };
    if let Some(failing) = &progress.checks_stopped {
        let how = match failing.is_empty() {
            true => "didn't say how the project's checks went",
            false => "the project's checks still fail",
        };
        let opening = match agent.is_some_and(|a| a.fixing) {
            true => format!(
                "Ridgerunner: a rebase of {what} went through with no conflict, but broke the \
                 project's checks. A separate {name}{model} tried to fix it, but {how}."
            ),
            false => format!(
                "Ridgerunner: a rebase of {what} stopped on conflicts. A separate {name}{model} \
                 resolved them, but {how}."
            ),
        };
        let mut lines = vec![
            opening,
            String::new(),
            "The rebase is done, and nothing was pushed.".to_string(),
        ];
        let said = agent.map(AgentPart::checks).unwrap_or_default();
        for command in failing {
            let what = said.iter().find_map(|(c, checked)| match checked {
                Checked::Failed(what) if c == command && !what.is_empty() => Some(what.as_str()),
                _ => None,
            });
            lines.push(match what {
                Some(what) => format!("Still failing: `{command}`: {what}"),
                None => format!("Still failing: `{command}`."),
            });
        }
        if failing.is_empty()
            && let Some(words) = agent.and_then(AgentPart::last_words)
        {
            lines.push(format!("What it said last: {words}"));
        }
        lines.push(format!("Its transcript: {output}"));
        lines.push(String::new());
        let checks: Vec<String> = (plan.checks.iter())
            .map(|c| format!("`{}`", c.shown()))
            .collect();
        lines.push(format!(
            "Fix what the rebase broke until the checks pass ({}){push}, or tell me why it \
             shouldn't go ahead.",
            checks.join(", ")
        ));
        return lines.join("\n");
    }
    let mut lines = vec![
        format!(
            "Ridgerunner: a rebase of {what} stopped on conflicts, and a separate {name}{model} \
             couldn't finish it."
        ),
        String::new(),
    ];
    let conflicted: Vec<String> =
        (progress.stopped_at.as_ref()).map_or_else(Vec::new, |s| s.1.clone());
    match &progress.left {
        Some((at, still)) => {
            lines.push(format!("The worktree is mid-rebase at {at}."));
            let resolved: Vec<&str> = (conflicted.iter())
                .filter(|f| !still.contains(f))
                .map(String::as_str)
                .collect();
            if !resolved.is_empty() {
                lines.push(format!("Resolved and added: {}.", resolved.join(", ")));
            }
            if !still.is_empty() {
                lines.push(format!("Still conflicting: {}.", still.join(", ")));
            }
        }
        None => {
            if let Some(why) = &progress.not_done {
                lines.push(format!("No rebase is going: {why}."));
            }
            if let Some((at, files)) = &progress.stopped_at {
                lines.push(format!("It conflicted at {at}, in {}.", files.join(", ")));
            }
        }
    }
    if let Some(words) = agent.and_then(AgentPart::last_words) {
        lines.push(format!("Why it stopped: {words}"));
    }
    lines.push(format!("Its transcript: {output}"));
    lines.push(String::new());
    lines.push(match progress.left {
        Some(_) => format!(
            "Finish the rebase (`{}`){push} or abort it (`{}`), and tell me which and why.",
            plan.continue_rebase(),
            plan.abort()
        ),
        None => format!(
            "Redo the rebase (`{}`) and resolve it{push}, or tell me why it shouldn't go ahead.",
            plan.rebase()
        ),
    });
    lines.join("\n")
}

/// A model's name as people say it: `claude-opus-5-5` is Opus 5.5; others as
/// they are.
pub fn model_name(model: &str) -> String {
    let Some(rest) = model.strip_prefix("claude-") else {
        // Claude Code's short names, as its settings may give one.
        let (alias, context) = match model.split_once('[') {
            Some((alias, rest)) => (alias, rest.trim_end_matches(']').to_uppercase()),
            None => (model, String::new()),
        };
        if ["opus", "sonnet", "haiku"].contains(&alias) {
            let mut name = alias[..1].to_uppercase() + &alias[1..];
            if !context.is_empty() {
                name = format!("{name} {context}");
            }
            return name;
        }
        return model.to_string();
    };
    let mut parts = rest.split('-');
    let family = parts.next().unwrap_or("");
    let numbers: Vec<&str> = parts
        .take_while(|p| p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let mut name: String = family
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    name.push_str(&family[family.len().min(1)..]);
    match numbers.is_empty() {
        true => name,
        false => format!("{name} {}", numbers.join(".")),
    }
}

/// The models the agent for a conflict can have: the run's agent's first,
/// as `None`, then Claude's others by their short names.
pub fn model_choices(agent: AgentKind, run_model: Option<&str>) -> Vec<Option<String>> {
    let mut choices = vec![None];
    if agent == AgentKind::Claude {
        let family = run_model.map(model_name).unwrap_or_default().to_lowercase();
        for other in ["opus", "sonnet", "haiku"] {
            if !family.starts_with(other) {
                choices.push(Some(other.to_string()));
            }
        }
    }
    choices
}

/// A word for `sh`, quoted when it needs to be.
pub fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@+=".contains(c));
    match plain {
        true => word.to_string(),
        false => format!("'{}'", word.replace('\'', r"'\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn plan(stack: Option<&[&str]>, whole: bool, push: bool) -> Plan {
        Plan {
            stack: stack.map(|s| s.iter().map(|b| b.to_string()).collect()),
            branch: "feat-receipt".into(),
            trunk: "main".into(),
            whole,
            push,
            check_clean: false,
            agent: AgentKind::Claude,
            model: None,
            checks: Vec::new(),
        }
    }

    #[test]
    fn the_plain_way_is_gh_stack_for_a_stack_and_git_for_a_branch() {
        let stack = ["feat-cart", "feat-receipt", "feat-email"];
        let whole = plan(Some(&stack), true, true);
        assert_eq!(whole.rebase(), "gh stack rebase");
        assert_eq!(whole.push_command(), "gh stack push");
        assert_eq!(whole.continue_rebase(), "gh stack rebase --continue");
        assert_eq!(whole.moved(), stack);
        let mine = plan(Some(&stack), false, true);
        assert_eq!(mine.rebase(), "gh stack rebase --downstack");
        assert_eq!(mine.push_command(), "gh stack push");
        assert_eq!(mine.moved(), ["feat-cart", "feat-receipt"]);
        assert_eq!(mine.checks(), [("feat-cart".into(), "feat-receipt".into())]);
        let alone = plan(None, true, true);
        assert_eq!(alone.name(), "Sync branch");
        assert_eq!(
            alone.rebase(),
            "git fetch origin main && git rebase origin/main"
        );
        assert_eq!(
            alone.push_command(),
            "git push --force-with-lease origin HEAD"
        );
        assert_eq!(alone.checks(), [("origin/main".into(), "HEAD".into())]);
    }

    #[test]
    fn without_push_after_nothing_is_pushed() {
        let script = script(&plan(None, true, false), "true");
        assert!(!script.contains("git push"), "{script}");
        assert!(!script.contains("git push"));
        assert!(
            super::script(&plan(None, true, true), "true").contains("git push --force-with-lease")
        );
    }

    #[test]
    fn the_agent_gets_its_model_only_when_one_is_chosen() {
        let mut p = plan(None, true, true);
        assert!(!agent_command(&p).contains("--model"));
        p.model = Some("sonnet".into());
        assert!(agent_command(&p).contains("--model sonnet --output-format stream-json"));
        p.agent = AgentKind::Copilot;
        assert!(
            agent_command(&p)
                .starts_with("copilot -p \"$RIDGE_PROMPT\" --model sonnet --output-format json")
        );
    }

    #[test]
    fn its_options_say_what_it_would_do() {
        let mut state = proto::SyncState {
            trunk: "origin/main".into(),
            ..Default::default()
        };
        let stack = ["a".to_string(), "b".to_string()];
        assert_eq!(need(&state, &stack), None);
        state.unpushed = vec!["a".into()];
        assert_eq!(need(&state, &stack).unwrap(), "1 branch to push");
        state.behind = vec!["a".into(), "b".into()];
        state.conflicts = vec![("a".into(), vec!["cart.rs".into(), "total.rs".into()])];
        assert_eq!(
            need(&state, &stack).unwrap(),
            "main moved · will conflict in cart.rs, total.rs"
        );
        state.behind = vec!["b".into()];
        state.conflicts.clear();
        assert_eq!(need(&state, &stack).unwrap(), "a moved");
    }

    #[test]
    fn models_are_named_as_people_say_them() {
        assert_eq!(model_name("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_name("claude-sonnet-4-5-20250929"), "Sonnet 4.5");
        assert_eq!(model_name("claude-haiku-5-5"), "Haiku 5.5");
        assert_eq!(model_name("gpt-6-luna"), "gpt-6-luna");
        assert_eq!(model_name("opus[1m]"), "Opus 1M");
        assert_eq!(model_name("sonnet"), "Sonnet");
        assert_eq!(
            model_choices(AgentKind::Claude, Some("claude-opus-5-5")),
            [None, Some("sonnet".into()), Some("haiku".into())]
        );
        assert_eq!(
            model_choices(AgentKind::Copilot, Some("gpt-6-luna")),
            [None]
        );
    }

    /// Sync stack's output as `ridged` keeps it, for a stack whose agent
    /// resolved one file and gave up on the other.
    const STOPPED_OUTPUT: &str = "
To undo, set each branch back:
  git update-ref refs/heads/a 1111
  git update-ref refs/heads/feat-receipt 2222

$ gh stack sync
error: rebase of feat-receipt conflicts

$ gh stack rebase
CONFLICT (content): Merge conflict in src/money.rs

Stopped on a conflict at feat-receipt, 2 of 2, commit 3 of 5 (3e1c9a0 \"Total the receipt in cents\"), in src/money.rs, src/receipt.rs.

A separate agent resolves it: Claude, at 14:27:03.
Started, with claude-opus-5-5.
  Read src/money.rs
  Edited src/money.rs
  $ cargo test receipt

The branches disagree on rounding:
that's a choice, not a merge.

The agent finished.

The agent ended at 14:30:08.

Left mid-rebase at feat-receipt, 2 of 2, commit 3 of 5 (3e1c9a0 \"Total the receipt in cents\"); still conflicting: src/receipt.rs.
";

    #[test]
    fn its_output_reads_back_as_its_steps() {
        let p = progress(STOPPED_OUTPUT);
        assert_eq!(p.undo.len(), 2);
        assert_eq!(p.plain.as_deref(), Some("gh stack sync"));
        assert_eq!(p.push, None);
        let (at, files) = p.stopped_at.clone().unwrap();
        assert_eq!(
            at,
            "feat-receipt, 2 of 2, commit 3 of 5 (3e1c9a0 \"Total the receipt in cents\")"
        );
        assert_eq!(files, ["src/money.rs", "src/receipt.rs"]);
        let agent = p.agent.clone().unwrap();
        assert_eq!(agent.name, "Claude");
        assert_eq!(agent.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(
            agent.steps,
            [
                "Read src/money.rs",
                "Edited src/money.rs",
                "$ cargo test receipt"
            ]
        );
        assert_eq!(
            agent.last_words(),
            Some("The branches disagree on rounding: that's a choice, not a merge.")
        );
        assert_eq!(agent.seconds(), Some(185));
        assert_eq!(p.left.unwrap().1, ["src/receipt.rs"]);
        assert!(!p.synced);
    }

    #[test]
    fn hand_over_says_where_it_is_and_how_to_finish_or_give_up() {
        let plan = plan(Some(&["a", "feat-receipt"]), true, true);
        let message = hand_over(&plan, &progress(STOPPED_OUTPUT), None, "/s/1.log");
        let expected = "Ridgerunner: a rebase of this run's stack (`gh stack rebase`) stopped on \
             conflicts, and a separate Claude (Opus 5.5) couldn't finish it.

The worktree is mid-rebase at feat-receipt, 2 of 2, commit 3 of 5 (3e1c9a0 \"Total the receipt in cents\").
Resolved and added: src/money.rs.
Still conflicting: src/receipt.rs.
Why it stopped: The branches disagree on rounding: that's a choice, not a merge.
Its transcript: /s/1.log

Finish the rebase (`gh stack rebase --continue`) and push (`gh stack push`) or abort it \
             (`gh stack rebase --abort`), and tell me which and why.";
        assert_eq!(message, expected);
    }

    #[test]
    fn the_whole_stack_with_push_after_starts_with_gh_stack_sync() {
        let stack = ["a", "feat-receipt"];
        let both = plan(Some(&stack), true, true);
        assert_eq!(both.plain(), "gh stack sync");
        let script = script(&both, "true");
        assert!(script.contains("step '$ gh stack sync'"), "{script}");
        assert!(script.contains("step '$ gh stack rebase'"), "{script}");
        assert!(script.contains(", $i of 2"), "{script}");
        // Its own push fails after a rebase, and it still exits 0.
        let push = script.find("step '$ gh stack push'\ngh stack push || exit $?");
        assert!(push > script.find("step '$ gh stack sync'"), "{script}");
        assert_eq!(plan(Some(&stack), true, false).plain(), "gh stack rebase");
        assert_eq!(
            plan(Some(&stack), false, true).plain(),
            "gh stack rebase --downstack"
        );
    }

    // The script run in real repositories, for a branch in no stack, with
    // stand-ins for the agent: `gh stack` isn't needed for git's way.

    struct Repos {
        top: PathBuf,
    }

    impl Repos {
        /// A remote with `main`, and a clone on `feat-receipt`, which
        /// changed `cart.rs`; `main` then changes it as `upstream` says.
        fn new(name: &str, upstream: &str) -> Self {
            let top =
                std::env::temp_dir().join(format!("ridge-sync-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&top);
            std::fs::create_dir_all(&top).unwrap();
            let repos = Repos { top };
            repos.git(
                &["init", "-q", "--bare", "-b", "main", "origin.git"],
                &repos.top,
            );
            repos.git(&["clone", "-q", "origin.git", "work"], &repos.top);
            repos.write("cart.rs", "total = 1\n");
            repos.git(&["add", "."], &repos.work());
            repos.git(&["commit", "-qm", "first"], &repos.work());
            repos.git(&["push", "-q", "origin", "HEAD:main"], &repos.work());
            repos.git(&["checkout", "-qb", "feat-receipt"], &repos.work());
            repos.write("cart.rs", "total = 2\n");
            repos.git(&["commit", "-qam", "receipt"], &repos.work());
            repos.git(&["clone", "-q", "origin.git", "other"], &repos.top);
            let other = repos.top.join("other");
            std::fs::write(
                other.join(upstream.split_once('=').unwrap().0),
                upstream.split_once('=').unwrap().1,
            )
            .unwrap();
            repos.git(&["add", "."], &other);
            repos.git(&["commit", "-qm", "main moved"], &other);
            repos.git(&["push", "-q", "origin", "HEAD:main"], &other);
            repos
        }

        fn work(&self) -> PathBuf {
            self.top.join("work")
        }

        fn write(&self, file: &str, text: &str) {
            std::fs::write(self.work().join(file), text).unwrap();
        }

        fn git(&self, args: &[&str], dir: &Path) -> String {
            let out = Command::new("git")
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        /// Runs Sync branch with `agent` for the agent, as the Commands tab
        /// does: its exit and output.
        fn sync(&self, agent: &str) -> (Option<i32>, String) {
            self.sync_plan(&plan(None, true, true), agent)
        }

        fn sync_plan(&self, plan: &Plan, agent: &str) -> (Option<i32>, String) {
            let out = Command::new("sh")
                .args(["-c", &format!("exec {}", crate::commands::RUN_LINE)])
                .env(crate::commands::LINE_VARIABLE, script(plan, agent))
                .env(PROMPT_VARIABLE, prompt(plan))
                .env(FIX_PROMPT_VARIABLE, fix_prompt(plan))
                .env_remove("RIDGED")
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@t")
                .current_dir(self.work())
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr);
            (out.status.code(), text)
        }

        fn mid_rebase(&self) -> bool {
            self.work().join(".git/rebase-merge").exists()
                || self.work().join(".git/rebase-apply").exists()
        }

        /// The branch holds main as fetched, and the remote has it.
        fn synced(&self) -> bool {
            let held = Command::new("git")
                .args(["merge-base", "--is-ancestor", "origin/main", "HEAD"])
                .current_dir(self.work())
                .status()
                .unwrap()
                .success();
            let remote = self.git(
                &["ls-remote", "origin", "refs/heads/feat-receipt"],
                &self.work(),
            );
            held && remote.starts_with(&self.git(&["rev-parse", "HEAD"], &self.work()))
        }
    }

    impl Drop for Repos {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.top);
        }
    }

    /// An agent that takes the branch's side of each conflict and goes on.
    const RESOLVES: &str =
        "sh -c 'git checkout --theirs -- . && git add -A && git rebase --continue'";

    #[test]
    fn with_no_conflict_it_rebases_and_pushes_without_the_agent() {
        let repos = Repos::new("clean", "readme.md=hello\n");
        let (code, out) = repos.sync("echo the agent ran; exit 1");
        assert_eq!(code, Some(0), "{out}");
        assert!(!out.contains("the agent ran"), "{out}");
        assert!(
            out.contains("git update-ref refs/heads/feat-receipt "),
            "{out}"
        );
        assert!(repos.synced(), "{out}");
        let p = progress(&out);
        assert!(
            p.synced && p.agent.is_none() && p.stopped_at.is_none(),
            "{p:?}"
        );
        assert_eq!(
            p.push.as_deref(),
            Some("git push --force-with-lease origin HEAD")
        );
    }

    #[test]
    fn on_a_conflict_the_agent_resolves_it_and_it_pushes() {
        let repos = Repos::new("resolved", "cart.rs=total = 3\n");
        let (code, out) = repos.sync(RESOLVES);
        assert_eq!(code, Some(0), "{out}");
        let p = progress(&out);
        let (at, files) = p.stopped_at.clone().expect("stopped");
        assert!(at.starts_with("feat-receipt, commit 1 of 1 ("), "{at}");
        assert!(at.ends_with(" \"receipt\")"), "{at}");
        assert_eq!(files, ["cart.rs"]);
        let agent = p.agent.clone().expect("agent");
        assert_eq!(agent.name, "Claude");
        assert!(agent.seconds().is_some(), "{agent:?}");
        assert!(p.synced && p.push.is_some(), "{p:?}");
        assert!(repos.synced(), "{out}");
        assert_eq!(
            std::fs::read_to_string(repos.work().join("cart.rs")).unwrap(),
            "total = 2\n"
        );
    }

    #[test]
    fn an_agent_that_gives_up_leaves_the_rebase_going_for_hand_over() {
        let repos = Repos::new("stopped", "cart.rs=total = 3\n");
        let (code, out) = repos.sync("echo I can not tell which total is right");
        assert_eq!(code, Some(STOPPED as i32), "{out}");
        assert!(repos.mid_rebase());
        assert!(!repos.synced());
        let p = progress(&out);
        assert_eq!(
            (p.agent.as_ref()).and_then(AgentPart::last_words),
            Some("I can not tell which total is right")
        );
        let (at, still) = p.left.clone().expect("left");
        assert!(at.starts_with("feat-receipt, commit 1 of 1"), "{at}");
        assert_eq!(still, ["cart.rs"]);
        assert!(!p.synced);
    }

    #[test]
    fn an_agent_that_aborts_is_caught_and_nothing_is_pushed() {
        let repos = Repos::new("aborted", "cart.rs=total = 3\n");
        let (code, out) = repos.sync("git rebase --abort");
        assert_eq!(code, Some(STOPPED as i32), "{out}");
        assert!(progress(&out).not_done.is_some(), "{out}");
        assert!(!repos.synced());
    }

    #[test]
    fn a_failure_that_isnt_a_conflict_ends_it_without_the_agent() {
        let repos = Repos::new("offline", "readme.md=hello\n");
        repos.git(
            &["remote", "set-url", "origin", "/nowhere/at/all.git"],
            &repos.work(),
        );
        let (code, out) = repos.sync("echo the agent ran");
        assert!(
            code.is_some_and(|c| c != 0 && c != STOPPED as i32),
            "{code:?} {out}"
        );
        assert!(progress(&out).no_conflict, "{out}");
        assert!(!out.contains("the agent ran"), "{out}");
    }

    #[test]
    fn its_last_lines_say_what_it_did_with_each_file() {
        let out = "A separate agent resolves it: Claude, at 14:27:03.
  Read docs/design.md
Both sides added rows.

- `docs/design.md`: kept both sides' rows, master's first.
**crates/app/src/window.rs**: kept master's ids, and added `Id::ToggleCommands`.
docs/design.md: kept both sides' rows, in date order.
Note: this isn't a path.
The agent finished.
";
        let agent = progress(out).agent.unwrap();
        assert_eq!(
            agent.resolutions(),
            [
                (
                    "crates/app/src/window.rs".to_string(),
                    "kept master's ids, and added `Id::ToggleCommands`.".to_string()
                ),
                (
                    "docs/design.md".to_string(),
                    "kept both sides' rows, in date order.".to_string()
                ),
            ]
        );
    }

    fn cargo_checks() -> Vec<Check> {
        ["cargo build", "cargo clippy", "cargo test"]
            .map(|line| Check {
                line: line.into(),
                folder: None,
                env: Vec::new(),
            })
            .to_vec()
    }

    fn checked_plan(stack: Option<&[&str]>) -> Plan {
        Plan {
            checks: cargo_checks(),
            ..plan(stack, true, true)
        }
    }

    #[test]
    fn the_prompt_names_the_checks_to_run_after_resolving() {
        let prompt = prompt(&checked_plan(None));
        assert!(
            prompt.contains(
                "the project's checks:\n- `cargo build`\n- `cargo clippy`\n- `cargo test`\nRun \
                 each exactly as written"
            ),
            "{prompt}"
        );
        assert!(prompt.contains("Fix what the rebase broke"), "{prompt}");
        assert!(prompt.contains("`Failed: command: what fails`"), "{prompt}");
        assert!(prompt.contains("`Fixed: path: what you changed, and why`"));
        assert!(prompt.contains("CLAUDE.md, AGENTS.md"));
        assert!(!prompt.contains("Check each branch"), "a branch alone");
        let stack = super::prompt(&checked_plan(Some(&["a", "feat-receipt"])));
        assert!(stack.contains("Check each branch you resolved a conflict on, from the bottom"));
        assert!(stack.contains("run `gh stack rebase --no-trunk`, which carries it up"));
        let mut copilot = checked_plan(None);
        copilot.agent = AgentKind::Copilot;
        assert!(super::prompt(&copilot).contains(".github/copilot-instructions.md"));
        let none = super::prompt(&plan(None, true, true));
        assert!(none.contains("no build, lint or test commands"), "{none}");
        assert!(none.contains("`Not checked: why`"), "{none}");
        assert!(!none.contains("Passed: command"), "{none}");
    }

    #[test]
    fn the_agent_may_run_exactly_the_checks() {
        let claude = agent_command(&checked_plan(None));
        assert!(
            claude.ends_with(
                "--allowedTools 'Bash(git:*)' 'Bash(gh stack:*)' 'Bash(cargo build:*)' \
                 'Bash(cargo clippy:*)' 'Bash(cargo test:*)' Read Edit MultiEdit Write Grep Glob"
            ),
            "{claude}"
        );
        assert!(!claude.contains("'Bash'") && !claude.contains("Bash(cargo:*)"));
        assert!(
            agent_command(&plan(None, true, true))
                .contains("'Bash(gh stack:*)' Read Edit MultiEdit Write Grep Glob")
        );
        let mut copilot = checked_plan(None);
        copilot.agent = AgentKind::Copilot;
        assert!(agent_command(&copilot).ends_with(
            "--allow-tool 'shell(gh stack)' --allow-tool 'shell(cargo build)' --allow-tool \
             'shell(cargo clippy)' --allow-tool 'shell(cargo test)' --allow-tool write"
        ));
    }

    #[test]
    fn its_report_says_what_was_checked_and_fixed() {
        let out = "A separate agent resolves it: Claude, at 14:27:03.
  Read crates/app/src/proto.rs
  $ git rebase --continue
  $ cargo build
  $ cargo build

- `crates/proto/src/lib.rs`: kept both sides' fields.
- **Fixed:** `crates/app/src/fixes.rs`: added `auto_merge: false` to the pull request it builds.
Failed: cargo build: missing field `auto_merge`.
Passed: `cargo build`
Passed: cargo clippy
Already failing: `cargo test`: `link::tests::retries` fails on master too.
The agent finished.
";
        let p = progress(out);
        let agent = p.agent.unwrap();
        assert!(agent.checking());
        assert_eq!(
            agent.resolutions(),
            [(
                "crates/proto/src/lib.rs".to_string(),
                "kept both sides' fields.".to_string()
            )]
        );
        assert_eq!(
            agent.fixes(),
            [(
                "crates/app/src/fixes.rs".to_string(),
                "added `auto_merge: false` to the pull request it builds.".to_string()
            )]
        );
        assert_eq!(
            agent.checks(),
            [
                ("cargo build".to_string(), Checked::Passed),
                ("cargo clippy".to_string(), Checked::Passed),
                (
                    "cargo test".to_string(),
                    Checked::AlreadyFailing("`link::tests::retries` fails on master too.".into())
                ),
            ]
        );
        assert_eq!(agent.not_checked(), None);
        let unchecked = progress(
            "A separate agent resolves it: Claude, at 14:27:03.
  $ git add cart.rs
cart.rs: kept both totals.
Not checked: no build, lint or test commands were given.
",
        )
        .agent
        .unwrap();
        assert!(!unchecked.checking() && unchecked.checks().is_empty());
        assert_eq!(
            unchecked.not_checked().as_deref(),
            Some("no build, lint or test commands were given.")
        );
    }

    #[test]
    fn hand_over_after_failing_checks_says_the_rebase_is_done_and_what_fails() {
        let out = "A separate agent resolves it: Claude, at 14:27:03.
cart.rs: kept both totals.
Failed: `cargo test`: `receipt_total` expects cents.
The agent finished.
The agent ended at 14:30:08.
Stopped after the rebase: the checks still fail: cargo test.
";
        let p = progress(out);
        assert_eq!(p.checks_stopped, Some(vec!["cargo test".to_string()]));
        let message = hand_over(&checked_plan(None), &p, None, "/s/1.log");
        assert_eq!(
            message,
            "Ridgerunner: a rebase of feat-receipt onto origin/main (`git rebase`) stopped on \
             conflicts. A separate Claude resolved them, but the project's checks still fail.

The rebase is done, and nothing was pushed.
Still failing: `cargo test`: `receipt_total` expects cents.
Its transcript: /s/1.log

Fix what the rebase broke until the checks pass (`cargo build`, `cargo clippy`, `cargo \
             test`) and push (`git push --force-with-lease origin HEAD`), or tell me why it \
             shouldn't go ahead."
        );
        let quiet = progress("Stopped after the rebase: the agent didn't say how the checks went.");
        assert_eq!(quiet.checks_stopped, Some(Vec::new()));
    }

    /// An agent that takes the branch's side, as `RESOLVES`, then reports
    /// `report`.
    fn resolves_and_says(report: &str) -> String {
        format!(
            "sh -c 'git checkout --theirs -- . && git add -A && git rebase --continue && printf \"%s\\n\" \"$0\"' {}",
            quote(report)
        )
    }

    #[test]
    fn with_its_checks_passing_it_pushes() {
        let repos = Repos::new("checks-pass", "cart.rs=total = 3\n");
        let report = "cart.rs: kept the branch's total.\nPassed: cargo build\n- **Passed:** `cargo clippy`\nAlready failing: cargo test: it failed on main too.";
        let (code, out) = repos.sync_plan(&checked_plan(None), &resolves_and_says(report));
        assert_eq!(code, Some(0), "{out}");
        assert!(repos.synced(), "{out}");
        let p = progress(&out);
        assert!(p.synced && p.checks_stopped.is_none(), "{p:?}");
        assert_eq!(p.agent.unwrap().checks().len(), 3);
    }

    #[test]
    fn with_a_check_still_failing_it_stops_without_the_push() {
        let repos = Repos::new("checks-fail", "cart.rs=total = 3\n");
        let report = "Failed: cargo build: missing field.\nPassed: cargo build\nFailed: `cargo test`: 2 tests fail.";
        let (code, out) = repos.sync_plan(&checked_plan(None), &resolves_and_says(report));
        assert_eq!(code, Some(STOPPED as i32), "{out}");
        assert!(!repos.mid_rebase(), "the rebase is done");
        assert!(!repos.synced(), "{out}");
        let p = progress(&out);
        assert_eq!(
            p.checks_stopped,
            Some(vec!["cargo test".to_string()]),
            "{out}"
        );
        assert!(p.push.is_none() && !p.synced);
    }

    #[test]
    fn with_no_word_on_its_checks_it_stops_without_the_push() {
        let repos = Repos::new("checks-quiet", "cart.rs=total = 3\n");
        let (code, out) = repos.sync_plan(&checked_plan(None), RESOLVES);
        assert_eq!(code, Some(STOPPED as i32), "{out}");
        assert!(!repos.synced(), "{out}");
        assert_eq!(progress(&out).checks_stopped, Some(Vec::new()), "{out}");
        // With none to run, it can't wait for a word on them.
        let repos = Repos::new("checks-none", "cart.rs=total = 3\n");
        let (code, out) = repos.sync(&resolves_and_says("Not checked: none were given."));
        assert_eq!(code, Some(0), "{out}");
        assert!(repos.synced(), "{out}");
    }

    /// A plan that checks a clean rebase too, with `lines` for its checks.
    fn clean_plan(stack: Option<&[&str]>, lines: &[&str]) -> Plan {
        Plan {
            check_clean: true,
            checks: (lines.iter())
                .map(|line| Check {
                    line: line.to_string(),
                    folder: None,
                    env: Vec::new(),
                })
                .collect(),
            ..plan(stack, true, true)
        }
    }

    #[test]
    fn checking_a_clean_rebase_rebases_before_it_pushes() {
        let stack = ["a", "feat-receipt", "feat-email"];
        let checked = clean_plan(Some(&stack), &["cargo build"]);
        assert!(!checked.plain_pushes());
        assert_eq!(checked.plain(), "gh stack rebase");
        assert_eq!(checked.checked_branch(), "feat-email");
        let script = script(&checked, "true");
        let at = |s: &str| script.find(s).unwrap_or_else(|| panic!("{s}: {script}"));
        assert!(at("git checkout -q feat-email") < at("( cargo build )"));
        assert!(at("( cargo build )") < at("git checkout -q feat-receipt"));
        assert!(at("git checkout -q feat-receipt") < at("step '$ gh stack push'"));
        // With none to run, it's as if not asked.
        let none = clean_plan(Some(&stack), &[]);
        assert!(none.plain_pushes() && !super::script(&none, "true").contains(CHECK_STARTS));
        let fix = fix_prompt(&checked);
        assert!(
            fix.starts_with(
                "`gh stack rebase` rebased the stack of `feat-receipt` onto `main` with no \
                 conflict, but the project's checks fail on `feat-email`"
            ),
            "{fix}"
        );
        assert!(fix.contains("Find the lowest branch it breaks on"), "{fix}");
        assert!(fix.contains("- `cargo build`") && fix.contains("Don't push."));
        assert!(fix.contains("`Failed: command: what fails`") && !fix.contains("you resolved"));
    }

    #[test]
    fn a_clean_rebase_is_checked_only_when_asked() {
        let repos = Repos::new("clean-unchecked", "readme.md=hello\n");
        let mut plan = clean_plan(None, &["echo the check ran"]);
        plan.check_clean = false;
        let (code, out) = repos.sync_plan(&plan, "echo the agent ran; exit 1");
        assert_eq!(code, Some(0), "{out}");
        assert!(
            !out.contains("the check ran") && !out.contains(CHECK_STARTS),
            "{out}"
        );
        assert!(progress(&out).clean_checks.is_empty());
    }

    #[test]
    fn a_clean_rebase_with_its_checks_passing_pushes_without_the_agent() {
        let repos = Repos::new("clean-pass", "readme.md=hello\n");
        let plan = clean_plan(None, &["true", "test -f readme.md"]);
        let (code, out) = repos.sync_plan(&plan, "echo the agent ran; exit 1");
        assert_eq!(code, Some(0), "{out}");
        assert!(repos.synced(), "{out}");
        assert!(!out.contains("the agent ran"), "{out}");
        let p = progress(&out);
        assert_eq!(
            p.clean_checks,
            [
                ("true".to_string(), Some(true)),
                ("test -f readme.md".to_string(), Some(true))
            ]
        );
        assert!(
            p.agent.is_none() && p.synced && p.stopped_at.is_none(),
            "{p:?}"
        );
    }

    /// A stand-in agent that says `report` if its prompt names `false` as
    /// the check that failed first.
    fn told_false_failed(report: &str) -> String {
        format!(
            "sh -c 'case \"$RIDGE_PROMPT\" in *\"failed first: \\`false\\`.\"*) printf \"%s\\n\" \"$0\";; *) echo not told;; esac' {}",
            quote(report)
        )
    }

    #[test]
    fn a_clean_rebase_that_breaks_a_check_goes_to_the_agent() {
        let repos = Repos::new("clean-fixed", "readme.md=hello\n");
        let plan = clean_plan(None, &["true", "false", "echo never run"]);
        let (code, out) = repos.sync_plan(
            &plan,
            &told_false_failed("Fixed: cart.rs: x.\nPassed: false"),
        );
        assert_eq!(code, Some(0), "{out}");
        assert!(repos.synced(), "{out}");
        assert!(
            !out.contains("never run"),
            "it stops at the first that fails: {out}"
        );
        let p = progress(&out);
        assert_eq!(
            p.clean_checks,
            [
                ("true".to_string(), Some(true)),
                ("false".to_string(), Some(false))
            ]
        );
        let agent = p.agent.unwrap();
        assert!(agent.fixing, "{out}");
        assert_eq!(agent.checks(), [("false".to_string(), Checked::Passed)]);
        assert_eq!(agent.fixes().len(), 1);
    }

    #[test]
    fn a_clean_rebase_the_agent_cant_fix_stops_without_the_push() {
        let repos = Repos::new("clean-broken", "readme.md=hello\n");
        let plan = clean_plan(None, &["false"]);
        let (code, out) = repos.sync_plan(&plan, &told_false_failed("Failed: false: it fails."));
        assert_eq!(code, Some(STOPPED as i32), "{out}");
        assert!(!repos.synced(), "{out}");
        let p = progress(&out);
        assert_eq!(p.checks_stopped, Some(vec!["false".to_string()]), "{out}");
        let message = hand_over(&plan, &p, None, "/s/1.log");
        assert!(
            message.contains("went through with no conflict, but broke the project's checks"),
            "{message}"
        );
        assert!(
            message.contains("Still failing: `false`: it fails."),
            "{message}"
        );
    }
}
