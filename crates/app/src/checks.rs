//! The project's checks, for the app's separate agents (Sync stack's, Fix
//! CI's and Address review comments'): its build, lint and test commands,
//! picked from the Commands tab's list, which the agent is told to run and
//! is allowed to, and no other command but its own.

use crate::commands::Command;
use crate::sync::quote;
use crate::workspace::AgentKind;

/// A command that checks the project, as the Commands tab has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// The command line, as typed.
    pub line: String,
    /// Where it runs, from the worktree's top.
    pub folder: Option<String>,
    pub env: Vec<(String, String)>,
}

impl Check {
    /// The command with its variables, as the agent types it in its folder:
    /// `DATABASE_URL=postgres://localhost/shop cargo test`.
    fn command(&self) -> String {
        let env: Vec<String> = (self.env.iter())
            .map(|(k, v)| format!("{k}={}", quote(v)))
            .collect();
        match env.is_empty() {
            true => self.line.clone(),
            false => format!("{} {}", env.join(" "), self.line),
        }
    }

    /// As the agent runs it, from the worktree's top: `cd web && npm run
    /// test`.
    pub fn shown(&self) -> String {
        match &self.folder {
            Some(folder) => format!("cd {} && {}", quote(folder), self.command()),
            None => self.command(),
        }
    }
}

/// What a command is for, by its name: building, linting or testing, in the
/// order they're run, the quickest to fail first.
fn kind(name: &str) -> Option<u8> {
    match name {
        "build" | "compile" | "check" | "typecheck" | "type-check" => Some(0),
        "lint" | "clippy" => Some(1),
        "test" | "tests" => Some(2),
        _ => None,
    }
}

/// The project's checks from the Commands tab's list: those named for
/// building, linting or testing, by their key (`test`, `cargo:clippy`,
/// `web/npm:lint`). One of each kind for each folder, the first in the
/// list's order, so the repository's `test` wins over a `cargo test` found;
/// none that stays up or takes a port, as a dev server.
pub fn find(commands: &[Command]) -> Vec<Check> {
    let mut found: Vec<(u8, Check)> = Vec::new();
    for command in commands {
        let name = command
            .key
            .rsplit_once(':')
            .map_or(&*command.key, |(_, n)| n);
        let Some(kind) = kind(name) else { continue };
        if command.long_running || command.port.is_some() {
            continue;
        }
        if (found.iter()).any(|(k, c)| *k == kind && c.folder == command.folder) {
            continue;
        }
        found.push((
            kind,
            Check {
                line: command.run.trim().to_string(),
                folder: command.folder.clone(),
                env: command.env.clone(),
            },
        ));
    }
    found.sort_by_key(|(kind, _)| *kind);
    found.into_iter().map(|(_, c)| c).collect()
}

/// Claude Code's `--allowedTools` for the checks, each quoted for `sh`:
/// each command, with what follows it, and `cd` into its folder.
pub fn claude_rules(checks: &[Check]) -> String {
    let mut rules: Vec<String> = Vec::new();
    for check in checks {
        let cd = (check.folder.as_ref()).map(|f| format!("Bash(cd {f})"));
        for rule in cd
            .into_iter()
            .chain([format!("Bash({}:*)", check.command())])
        {
            if !rules.contains(&rule) {
                rules.push(rule);
            }
        }
    }
    let rules: Vec<String> = rules.iter().map(|r| quote(r)).collect();
    rules.join(" ")
}

/// Copilot's `--allow-tool`s for the checks, each quoted for `sh`. Its
/// rules name a tool and its first subcommand, no more: `shell(cargo
/// clippy)` covers `cargo clippy --workspace -- -D warnings`.
pub fn copilot_rules(checks: &[Check]) -> String {
    let mut rules: Vec<String> = Vec::new();
    for check in checks {
        let mut words = check.line.split_whitespace();
        let Some(tool) = words.next() else { continue };
        let rule = match words.next() {
            Some(sub) if !sub.starts_with('-') => format!("shell({tool} {sub})"),
            _ => format!("shell({tool})"),
        };
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    (rules.iter())
        .map(|r| format!("--allow-tool {}", quote(r)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The checks as the agent's prompt lists them, a line each.
pub fn listed(checks: &[Check]) -> String {
    (checks.iter())
        .map(|c| format!("- `{}`", c.shown()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// How the agent is to run them: as written, so they're allowed.
pub const HOW_TO_RUN: &str = "Run each exactly as written, one at a time, with nothing piped, \
     redirected or added: of the project's commands, only these are allowed, as written.";

/// What the agent is told of the repository's own instructions, which
/// Claude Code reads of itself and Copilot is pointed at.
pub fn instructions(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Claude | AgentKind::Waxwing => {
            "Follow the repository's own instructions (CLAUDE.md, AGENTS.md) for its commit \
             rules."
        }
        AgentKind::Copilot => {
            "Read the repository's own instructions first, where it has them (AGENTS.md, \
             CLAUDE.md, .github/copilot-instructions.md, CONTRIBUTING.md), and follow them for \
             its commit rules."
        }
    }
}

/// What an agent that commits and pushes is told of the checks, as Fix CI's
/// and Address review comments' are: to get them passing before it commits
/// and pushes, or to say it couldn't, and why, and not push. `separate` is
/// the separate agent's kind, allowed only the checks; the run's agent has
/// its own settings.
pub fn before_pushing(checks: &[Check], separate: Option<AgentKind>) -> String {
    if checks.is_empty() {
        return "The project has no build, lint or test commands that Ridgerunner knows of: if \
                you can't check your change another way, say so at the end."
            .to_string();
    }
    let how = match separate {
        Some(agent) => format!(" {HOW_TO_RUN} {}", instructions(agent)),
        None => String::new(),
    };
    format!(
        "Before you commit and push, run the project's checks and get them passing:\n{}\n{how}\n\n\
         If they still fail and you can't fix that with confidence, or you can't run them, \
         don't push: say plainly what fails, or why you couldn't run them. Don't fix failures \
         that have nothing to do with your change; say what they are. At the end, say which \
         checks passed.",
        listed(checks)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Source;

    fn command(key: &str, run: &str, folder: Option<&str>) -> Command {
        Command {
            key: key.into(),
            name: run.into(),
            run: run.into(),
            folder: folder.map(str::to_string),
            env: Vec::new(),
            long_running: false,
            port: None,
            next_free_port: false,
            source: Source::Found("Cargo.toml".into()),
        }
    }

    #[test]
    fn the_checks_are_the_build_lint_and_test_commands_one_of_each() {
        let mut dev = command("dev", "just dev $PORT", None);
        dev.long_running = true;
        let mut serve = command("just:test", "just test", None);
        serve.port = Some(3000);
        let mut db = command("test", "cargo test --workspace", None);
        db.env = vec![(
            "DATABASE_URL".into(),
            "postgres://localhost/shop dev".into(),
        )];
        let checks = find(&[
            db,
            dev,
            command("seed", "cargo run -p seed", None),
            command("cargo:build", "cargo build", None),
            command("cargo:test", "cargo test", None),
            command("cargo:clippy", "cargo clippy", None),
            serve,
            command("web/npm:test", "pnpm run test", Some("web")),
            command("web/npm:lint", "pnpm run lint", Some("web")),
        ]);
        let shown: Vec<String> = checks.iter().map(Check::shown).collect();
        assert_eq!(
            shown,
            [
                "cargo build",
                "cargo clippy",
                "cd web && pnpm run lint",
                "DATABASE_URL='postgres://localhost/shop dev' cargo test --workspace",
                "cd web && pnpm run test",
            ]
        );
        assert_eq!(
            claude_rules(&checks),
            "'Bash(cargo build:*)' 'Bash(cargo clippy:*)' 'Bash(cd web)' \
             'Bash(pnpm run lint:*)' \
             'Bash(DATABASE_URL='\\''postgres://localhost/shop dev'\\'' cargo test --workspace:*)' \
             'Bash(pnpm run test:*)'"
        );
        assert_eq!(
            copilot_rules(&checks),
            "--allow-tool 'shell(cargo build)' --allow-tool 'shell(cargo clippy)' \
             --allow-tool 'shell(pnpm run)' --allow-tool 'shell(cargo test)'"
        );
        assert!(find(&[command("seed", "cargo run -p seed", None)]).is_empty());
    }
}
