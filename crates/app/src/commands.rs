//! The Commands tab's list, made from the repository's `.ridgerunner.yaml`,
//! the user's own file for the repository in `~/.config/ridgerunner/repos/`,
//! and the commands found in the project's files; what the tab says of a
//! command that ran; and what a run keeps of its tab. The tab is drawn, and
//! its commands started, in `window::commands`.

use proto::{CommandEntry, ProjectFiles};
use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};
use std::fmt;
use std::marker::PhantomData;
use std::path::PathBuf;

/// The repository's file of commands, at its top.
pub const REPOSITORY_FILE: &str = ".ridgerunner.yaml";

/// Where a command comes from: the list's groups, in their order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Sync stack, and the commands it starts, as Abort the rebase.
    BuiltIn,
    Repository,
    /// The user's file of that name.
    Yours(String),
    /// Found in the project file at that path from the top.
    Found(String),
}

impl Source {
    /// Its group's name, before where its commands come from.
    pub fn title(&self) -> &'static str {
        match self {
            Source::Repository => "From the repository",
            Source::Yours(_) => "Yours",
            Source::Found(_) => "Found",
            Source::BuiltIn => "Built in",
        }
    }

    /// Its group's heading.
    pub fn heading(&self) -> String {
        match self {
            Source::BuiltIn => "Built in".into(),
            Source::Repository => "From the repository".into(),
            Source::Yours(_) => "Yours".into(),
            Source::Found(file) => format!("Found in {file}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// Unique in the list: the key in its file, or `<tool>:<name>` for one
    /// found, as `npm:lint`, after its folder for one a folder down.
    pub key: String,
    pub name: String,
    /// The command line, for the user's login shell.
    pub run: String,
    /// Where it runs, from the worktree's top.
    pub folder: Option<String>,
    pub env: Vec<(String, String)>,
    /// Stays up until stopped, as a dev server: not ended when another
    /// starts.
    pub long_running: bool,
    /// Checked free before it starts and given as `$PORT`.
    pub port: Option<u16>,
    /// A taken `port` moves on to the next free one.
    pub next_free_port: bool,
    pub source: Source,
}

/// The list: its commands in their groups' order, what was wrong with the
/// files, and the built-ins hidden.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub commands: Vec<Command>,
    pub problems: Vec<String>,
    /// `hide:`'s keys, for the built-ins: `builtin:sync`.
    pub hidden: Vec<String>,
    /// Found commands `hide:` left out, by the file they were found in, for
    /// its group's heading: (`web/package.json`, `lint`).
    pub hidden_found: Vec<(String, String)>,
}

impl List {
    pub fn get(&self, key: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.key == key)
    }
}

/// Which of the agent's sidebar's tabs a run shows.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Pane {
    #[default]
    Agent,
    Commands,
}

/// A run's Commands tab.
#[derive(Default)]
pub struct Panel {
    /// The list, once read.
    pub list: Option<List>,
    /// Why the project's files couldn't be read.
    pub error: Option<String>,
    /// The run's commands, running and ended, as `ridged` keeps them.
    pub history: Vec<CommandEntry>,
    /// The command whose output is shown, by its session.
    pub shown: Option<String>,
    /// The shown ended command's output, by its session.
    pub ended: Option<(String, gpui::Entity<term::TerminalView>)>,
    /// A command not started, as its port is taken.
    pub blocked: Option<Blocked>,
    /// A command to start with its port once the session holding it, being
    /// stopped, has ended.
    pub waiting: Option<(Command, u16, String)>,
    /// What Sync stack would do, as `ridged` last found.
    pub sync: Option<proto::SyncState>,
    /// Sync stack's options, open in a popover under its row.
    pub sync_options: Option<crate::sync::Options>,
    /// The model the run's agent has, for the agent of a conflict.
    pub agent_model: Option<String>,
    /// What Sync stack last ran.
    pub sync_plan: Option<crate::sync::Plan>,
    /// Hand to Claude's message, waiting on the agent's turn to end.
    pub hand_over: Option<String>,
    /// Sync stack's output, by its session: read by the second while it
    /// runs, for its steps.
    pub sync_text: Option<(String, String)>,
    /// Sync stack's whole output is shown under its steps.
    pub sync_raw: bool,
    /// Where Sync stack's steps and card are scrolled to, for their
    /// scrollbar.
    pub sync_scroll: gpui::ScrollHandle,
    /// Fix CI's or Address review comments' options, open in a popover
    /// under its row.
    pub fix: Option<crate::fixes::Options>,
    /// The pull request's failing checks with their logs, asked as Fix CI's
    /// options open.
    pub failed_checks: Option<Result<Vec<proto::FailedCheck>, String>>,
    /// How many of the pull request's review threads aren't resolved.
    pub threads: Option<u32>,
    /// When the tab was last looked at, in seconds since the epoch: a
    /// failure since is marked on it.
    pub seen: u64,
    /// The ▾ list of earlier ones is open.
    pub menu: bool,
    /// Where the list of commands is scrolled to, for its scrollbar.
    pub list_scroll: gpui::ScrollHandle,
    /// Where the ▾ list is scrolled to, for its scrollbar.
    pub menu_scroll: gpui::ScrollHandle,
    /// Its commands asked of `ridged` since the run was opened.
    pub loaded: bool,
    /// Its list read, and its worktree watched for changes to it.
    pub listing: bool,
}

impl Panel {
    pub fn entry(&self, session: &str) -> Option<&CommandEntry> {
        self.history.iter().find(|e| e.session == session)
    }

    pub fn running(&self) -> impl Iterator<Item = &CommandEntry> {
        self.history.iter().filter(|e| e.running)
    }

    /// A command failed since the tab was looked at.
    pub fn failed_unseen(&self) -> bool {
        (self.history.iter()).any(|e| failed(e) && e.ended.is_some_and(|at| at >= self.seen))
    }
}

/// A command whose port is taken, and the command of the app's that has it.
#[derive(Clone, Debug)]
pub struct Blocked {
    pub key: String,
    pub port: u16,
    pub by: Option<String>,
    /// When it was found taken, in seconds since the epoch.
    pub at: u64,
}

/// A file of commands.
#[derive(Deserialize, Default, Debug)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    commands: Ordered<Spec>,
    #[serde(default)]
    hide: Vec<String>,
    /// The repositories a user's file is for.
    #[serde(rename = "match", default)]
    matching: Option<Match>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Spec {
    name: Option<String>,
    run: String,
    folder: Option<String>,
    #[serde(default)]
    env: Ordered<Scalar>,
    #[serde(default)]
    long_running: bool,
    port: Option<u16>,
    #[serde(default)]
    next_free_port: bool,
}

/// Which repositories a user's file is for: by a remote's URL, in any
/// protocol, or the path of the repository's main checkout, which takes in
/// its worktrees wherever they are; `*` matches any run of characters.
#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
struct Match {
    remote: Option<String>,
    path: Option<String>,
}

/// An environment variable's value, which YAML may read as a number.
#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum Scalar {
    Text(String),
    Whole(i64),
    Number(f64),
    Truth(bool),
}

impl Scalar {
    fn text(&self) -> String {
        match self {
            Scalar::Text(s) => s.clone(),
            Scalar::Whole(n) => n.to_string(),
            Scalar::Number(n) => n.to_string(),
            Scalar::Truth(b) => b.to_string(),
        }
    }
}

/// A map read in its order.
#[derive(Debug)]
struct Ordered<T>(Vec<(String, T)>);

impl<T> Default for Ordered<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = Ordered<T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a map")
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(Ordered(Vec::new()))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Ordered(entries))
            }
        }
        deserializer.deserialize_any(Entries(PhantomData))
    }
}

/// A file of commands read, or what's wrong with it, as one line.
pub fn parse(text: &str) -> Result<Config, String> {
    match serde_saphyr::from_str::<Option<Config>>(text) {
        Ok(config) => Ok(config.unwrap_or_default()),
        Err(e) => Err(e
            .to_string()
            .lines()
            .next()
            .unwrap_or("not YAML")
            .to_string()),
    }
}

/// The user's files of commands: `$XDG_CONFIG_HOME/ridgerunner/repos/`, or
/// `~/.config/ridgerunner/repos/`, each by its name.
pub fn user_files() -> Vec<(String, String)> {
    let Some(dir) = user_dir() else {
        return Vec::new();
    };
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, String)> = read
        .flatten()
        .filter(|e| {
            let path = e.path();
            path.extension().is_some_and(|x| x == "yaml" || x == "yml")
        })
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            Some((name, std::fs::read_to_string(e.path()).ok()?))
        })
        .collect();
    files.sort();
    files
}

pub fn user_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("repos"))
}

/// The user's own files for the app: `$XDG_CONFIG_HOME/ridgerunner/`, or
/// `~/.config/ridgerunner/`.
pub fn config_dir() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("ridgerunner"))
}

/// The list for a worktree: the repository's commands, then the user's from
/// the files whose `match:` takes one of the project's remotes, or one of
/// `places` (the workspace's folder and the run's worktree) or the
/// repository's main checkout, which all its worktrees share; then those
/// found. The
/// repository's command wins over the user's of the same key, and `hide:`
/// takes found commands and built-ins out.
pub fn list(project: &ProjectFiles, user_files: &[(String, String)], places: &[&str]) -> List {
    let mut list = List::default();
    let mut hidden = Vec::new();
    if let Some(text) = &project.config {
        match parse(text) {
            Ok(config) => {
                hidden.extend(config.hide.iter().cloned());
                add(&mut list, config, Source::Repository);
            }
            Err(e) => list.problems.push(format!("{REPOSITORY_FILE}: {e}")),
        }
    }
    for (name, text) in user_files {
        let config = match parse(text) {
            Ok(config) => config,
            Err(e) => {
                list.problems.push(format!("{name}: {e}"));
                continue;
            }
        };
        let Some(matching) = &config.matching else {
            list.problems.push(format!("{name}: no match: at its top"));
            continue;
        };
        let checkout = project.checkout.as_deref().into_iter();
        let places: Vec<&str> = places.iter().copied().chain(checkout).collect();
        if !matches(matching, &project.remotes, &places) {
            continue;
        }
        hidden.extend(config.hide.iter().cloned());
        add(&mut list, config, Source::Yours(name.clone()));
    }
    for command in discover(&project.files) {
        if hidden.contains(&command.key) {
            if let Source::Found(file) = &command.source {
                let name = command.key.rsplit_once(':').map_or("", |(_, n)| n);
                list.hidden_found.push((file.clone(), name.to_string()));
            }
        } else if list.get(&command.key).is_none() {
            list.commands.push(command);
        }
    }
    list.hidden = hidden
        .into_iter()
        .filter(|k| k.starts_with("builtin:"))
        .collect();
    list
}

/// A file's commands, those of keys already in the list set aside.
fn add(list: &mut List, config: Config, source: Source) {
    for (key, spec) in config.commands.0 {
        if list.get(&key).is_some() {
            continue;
        }
        if spec.run.trim().is_empty() {
            list.problems.push(format!("{key}: its run: is empty"));
            continue;
        }
        let folder = (spec.folder)
            .map(|f| f.trim_matches('/').to_string())
            .filter(|f| !f.is_empty() && f != ".");
        list.commands.push(Command {
            name: spec.name.unwrap_or_else(|| key.clone()),
            key,
            run: spec.run,
            folder,
            env: spec.env.0.into_iter().map(|(k, v)| (k, v.text())).collect(),
            long_running: spec.long_running,
            port: spec.port,
            next_free_port: spec.next_free_port,
            source: source.clone(),
        });
    }
}

fn matches(matching: &Match, remotes: &[String], places: &[&str]) -> bool {
    let remote = (matching.remote.as_deref()).is_some_and(|pattern| {
        let pattern = normal_remote(pattern);
        remotes.iter().any(|r| glob(&pattern, &normal_remote(r)))
    });
    let path = (matching.path.as_deref()).is_some_and(|pattern| {
        let pattern = pattern.trim_end_matches('/');
        places
            .iter()
            .any(|p| glob(pattern, p.trim_end_matches('/')))
    });
    remote || path
}

/// A remote's URL as `host/owner/name`, whatever its protocol:
/// `git@github.com:me/shop.git`, `https://github.com/me/shop` and
/// `ssh://git@github.com/me/shop.git` are all `github.com/me/shop`.
fn normal_remote(url: &str) -> String {
    let url = url.trim();
    let (rest, scp) = match url.split_once("://") {
        Some((_, rest)) => (rest, false),
        None => (url, true),
    };
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    let rest = match scp {
        true => rest.replacen(':', "/", 1),
        false => rest.to_string(),
    };
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    match rest.split_once('/') {
        Some((host, path)) => {
            // A port on the host isn't part of which repository it is.
            let host = host.split(':').next().unwrap_or(host);
            format!("{}/{path}", host.to_lowercase())
        }
        None => rest.to_lowercase(),
    }
}

/// Whether `text` is all of `pattern`, where `*` matches any run.
fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !text.starts_with(first) || text.len() < first.len() + last.len() || !text.ends_with(last) {
        return false;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// The commands found in the project's files, each file's in its order:
/// `package.json` scripts, with the package manager its lockfile names;
/// `Cargo.toml`'s build, test and clippy; `Makefile` and `justfile`
/// targets; `mise` tasks.
pub fn discover(files: &[(String, String)]) -> Vec<Command> {
    let has = |path: &str| files.iter().any(|(p, _)| p == path);
    let top_cargo = has("Cargo.toml");
    let mut commands = Vec::new();
    for (path, text) in files {
        let (folder, file) = match path.rsplit_once('/') {
            Some((folder, file)) => (Some(folder.to_string()), file),
            None => (None, path.as_str()),
        };
        let in_folder = |name: &str| match &folder {
            Some(f) => format!("{f}/{name}"),
            None => name.to_string(),
        };
        let found: Vec<(&str, String, String)> = match file {
            "package.json" => {
                let manager = package_manager(text, |lock| {
                    has(&in_folder(lock)) || (folder.is_some() && has(lock))
                });
                scripts(text)
                    .into_iter()
                    .map(|s| ("npm", format!("{manager} run {s}"), s))
                    .collect()
            }
            // A crate a folder down is the top's workspace's, but for a
            // project with no Cargo.toml at its top.
            "Cargo.toml" if folder.is_none() || !top_cargo => ["build", "test", "clippy"]
                .into_iter()
                .map(|c| ("cargo", format!("cargo {c}"), c.to_string()))
                .collect(),
            "Makefile" | "makefile" | "GNUmakefile" => (make_targets(text).into_iter())
                .map(|t| ("make", format!("make {t}"), t))
                .collect(),
            "justfile" | "Justfile" | ".justfile" => (just_recipes(text).into_iter())
                .map(|r| ("just", format!("just {r}"), r))
                .collect(),
            "mise.toml" | ".mise.toml" => (mise_tasks(text).into_iter())
                .map(|t| ("mise", format!("mise run {t}"), t))
                .collect(),
            _ => Vec::new(),
        };
        for (tool, run, name) in found {
            let key = match &folder {
                Some(f) => format!("{f}/{tool}:{name}"),
                None => format!("{tool}:{name}"),
            };
            if commands.iter().any(|c: &Command| c.key == key) {
                continue;
            }
            // Named by its line, as it's typed: `cargo build`, `pnpm run dev`.
            let _ = name;
            commands.push(Command {
                key,
                name: run.clone(),
                run,
                folder: folder.clone(),
                env: Vec::new(),
                long_running: false,
                port: None,
                next_free_port: false,
                source: Source::Found(path.clone()),
            });
        }
    }
    commands
}

#[derive(Deserialize)]
struct Package {
    #[serde(default)]
    scripts: Ordered<serde_json::Value>,
    #[serde(rename = "packageManager")]
    package_manager: Option<String>,
}

fn scripts(text: &str) -> Vec<String> {
    let Ok(package) = serde_json::from_str::<Package>(text) else {
        return Vec::new();
    };
    (package.scripts.0.into_iter())
        .filter(|(_, v)| v.is_string())
        .map(|(k, _)| k)
        .collect()
}

/// The package manager a `package.json` takes: its `packageManager`, else
/// the one whose lockfile `has_lock` finds, else npm.
fn package_manager(text: &str, has_lock: impl Fn(&str) -> bool) -> &'static str {
    const MANAGERS: [&str; 4] = ["pnpm", "yarn", "bun", "npm"];
    let named = serde_json::from_str::<Package>(text)
        .ok()
        .and_then(|p| p.package_manager);
    if let Some(named) = named {
        let name = named.split('@').next().unwrap_or("");
        if let Some(m) = MANAGERS.iter().find(|m| **m == name) {
            return m;
        }
    }
    let locks = [
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lockb", "bun"),
        ("bun.lock", "bun"),
        ("package-lock.json", "npm"),
    ];
    (locks.iter())
        .find(|(lock, _)| has_lock(lock))
        .map_or("npm", |(_, m)| m)
}

/// A Makefile's targets, at the start of a line: not its special ones, as
/// `.PHONY`, its patterns or those named by variables.
fn make_targets(text: &str) -> Vec<String> {
    let mut targets = Vec::new();
    for line in text.lines() {
        if line.starts_with(['\t', ' ', '#']) {
            continue;
        }
        let Some((names, rest)) = line.split_once(':') else {
            continue;
        };
        // `x := 1`, `x ::= 1`, and `a: b = c`, a variable for one target.
        if rest.starts_with('=')
            || rest.starts_with(":=")
            || names.contains('=')
            || rest.contains('=')
        {
            continue;
        }
        for name in names.split_whitespace() {
            let plain = name
                .chars()
                .all(|c| c.is_alphanumeric() || "_-./".contains(c));
            if plain && !name.starts_with('.') && !targets.iter().any(|t| t == name) {
                targets.push(name.to_string());
            }
        }
    }
    targets
}

/// A justfile's recipes, but the private: those starting `_` or marked
/// `[private]`.
fn just_recipes(text: &str) -> Vec<String> {
    let mut recipes = Vec::new();
    let mut private = false;
    for line in text.lines() {
        if line.starts_with([' ', '\t', '#']) || line.trim().is_empty() {
            continue;
        }
        if line.starts_with('[') {
            private |= line.contains("private");
            continue;
        }
        let first = line.split_whitespace().next().unwrap_or("");
        if ["set", "alias", "export", "import", "mod"].contains(&first) {
            private = false;
            continue;
        }
        let name = line.trim_start_matches('@');
        let end = name
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(name.len());
        let (name, rest) = name.split_at(end);
        let rest = rest.trim_start();
        // A recipe's header: its name, its parameters, then a lone `:`.
        let header =
            !name.is_empty() && (rest.find(':')).is_some_and(|at| !rest[at..].starts_with(":="));
        if header && !name.starts_with('_') && !private && !recipes.iter().any(|r| r == name) {
            recipes.push(name.to_string());
        }
        private = false;
    }
    recipes
}

/// mise's tasks: `[tasks.<name>]` tables and the keys of `[tasks]`.
fn mise_tasks(text: &str) -> Vec<String> {
    let unquote = |s: &str| s.trim().trim_matches('"').trim_matches('\'').to_string();
    let mut tasks: Vec<String> = Vec::new();
    let mut in_tasks = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(table) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_tasks = table.trim() == "tasks";
            if let Some(name) = table.trim().strip_prefix("tasks.") {
                let name = unquote(name);
                if !tasks.contains(&name) {
                    tasks.push(name);
                }
            }
            continue;
        }
        if in_tasks
            && let Some((name, _)) = line.split_once('=')
            && !line.starts_with('#')
        {
            let name = unquote(name);
            if !name.is_empty() && !name.contains('.') && !tasks.contains(&name) {
                tasks.push(name);
            }
        }
    }
    tasks
}

/// Whether a command that ran failed: it ended of itself with an exit code
/// other than 0.
pub fn failed(entry: &CommandEntry) -> bool {
    entry.ended.is_some() && !entry.stopped && entry.code.is_some_and(|c| c != 0)
}

/// A command's last attempt, if it failed: what its row says, and when.
pub fn last_failure<'a>(entries: &'a [CommandEntry], key: &str) -> Option<&'a CommandEntry> {
    (entries.iter())
        .filter(|e| e.key == key && !e.running)
        .max_by_key(|e| e.started)
        .filter(|e| failed(e))
}

/// What Ask Claude sends the run's agent for a command that ended with an
/// error code: the command, the code and where its output is. None for one
/// without an error code.
pub fn ask_message(entry: &CommandEntry) -> Option<String> {
    let code = entry.code.filter(|_| failed(entry))?;
    Some(format!(
        "`{}` exited with code {code}. Its output: {}",
        entry.line, entry.output
    ))
}

/// What Ask sends Waxwing, whose tools reach only the worktree, so not the
/// output's file: the command, the code and the end of its output, `output`.
pub fn ask_message_with_output(entry: &CommandEntry, output: &str) -> Option<String> {
    let code = entry.code.filter(|_| failed(entry))?;
    let lines: Vec<&str> = output.trim_end().lines().collect();
    let from = lines.len().saturating_sub(ASKED_LINES);
    let cut = match from {
        0 => String::new(),
        n => format!(" (its last {ASKED_LINES} lines; {n} before them)"),
    };
    Some(format!(
        "`{}` exited with code {code}. Its output{cut}:\n\n```\n{}\n```",
        entry.line,
        lines[from..].join("\n")
    ))
}

/// How much of a command's output Ask gives Waxwing.
const ASKED_LINES: usize = 80;

/// How a command ended, for its row and its output's header: `exit 101`,
/// `stopped`, `ended`.
pub fn how_it_ended(entry: &CommandEntry) -> String {
    match (entry.stopped, entry.code) {
        _ if entry.running => "running".into(),
        (true, _) => "stopped".into(),
        (false, Some(0)) => "done".into(),
        // Sync stack's agent stopped, with the rebase left going, or done
        // with the checks failing, for Hand to Claude.
        (false, Some(crate::sync::STOPPED)) if entry.key == "builtin:sync" => {
            "agent stopped".into()
        }
        (false, Some(crate::sync::KEPT)) if entry.key == "builtin:sync" => "stopped".into(),
        (false, Some(code)) => format!("exit {code}"),
        (false, None) => "ended".into(),
    }
}

/// A length of time as the output's header says it: `38 s`, `1 min 12 s`,
/// `1 h 3 min`.
pub fn length(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => match seconds % 60 {
            0 => format!("{} min", seconds / 60),
            s => format!("{} min {s} s", seconds / 60),
        },
        _ => match seconds % 3600 / 60 {
            0 => format!("{} h", seconds / 3600),
            m => format!("{} h {m} min", seconds / 3600),
        },
    }
}

/// The time of day of `epoch` seconds here: `14:02`.
pub fn clock(epoch: u64) -> String {
    let time = epoch as libc::time_t;
    // SAFETY: localtime_r writes only into `tm`, which outlives the call.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        return String::new();
    }
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

/// The time of day at `epoch`, here, in seconds since midnight.
pub fn day_seconds(epoch: u64) -> Option<u32> {
    let time = epoch as libc::time_t;
    // SAFETY: localtime_r writes only into `tm`, which outlives the call.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        return None;
    }
    Some((tm.tm_hour * 3600 + tm.tm_min * 60 + tm.tm_sec) as u32)
}

/// How a command stands, as a mark: running, done, failed or stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Running,
    Done,
    Failed,
    Stopped,
}

pub fn mark(entry: &CommandEntry) -> Mark {
    match entry {
        e if e.running => Mark::Running,
        e if e.stopped => Mark::Stopped,
        e if failed(e) => Mark::Failed,
        _ => Mark::Done,
    }
}

/// What the output's header says beside a command's name: `running · 12 s`,
/// `up · 12 min · port 5173` for one that stays up, `exit 101 · 38 s ·
/// 14:02` once it's ended. `asked` is the port its config gives, to say
/// when it was given another.
pub fn header_meta(entry: &CommandEntry, stays_up: bool, asked: Option<u16>, now: u64) -> String {
    let ran = entry.ended.unwrap_or(now).saturating_sub(entry.started);
    if entry.running {
        let mut meta = match stays_up || entry.port.is_some() {
            true => format!("up · {}", length(ran)),
            false => format!("running · {}", length(ran)),
        };
        match (entry.port, asked) {
            (Some(port), Some(asked)) if port != asked => {
                meta.push_str(&format!(" · port {port}, as {asked} was taken"))
            }
            (Some(port), _) => meta.push_str(&format!(" · port {port}")),
            _ => {}
        }
        return meta;
    }
    match entry.stopped {
        true => format!("stopped after {} · {}", length(ran), clock(entry.started)),
        false => format!(
            "{} · {} · {}",
            match entry.code {
                Some(code) => format!("exit {code}"),
                None => "ended".into(),
            },
            length(ran),
            clock(entry.started)
        ),
    }
}

/// What the ▾ list says at a command's right: `up · 12 min` while it runs,
/// else when it started, how long it took and how it ended: `14:02 · 38 s ·
/// exit 101`, `12:40 · stopped after 1 h 3 min`.
pub fn earlier_meta(entry: &CommandEntry, stays_up: bool, now: u64) -> String {
    let ran = entry.ended.unwrap_or(now).saturating_sub(entry.started);
    let start = clock(entry.started);
    match mark(entry) {
        Mark::Running if stays_up || entry.port.is_some() => format!("up · {}", length(ran)),
        Mark::Running => format!("running · {}", length(ran)),
        Mark::Stopped => format!("{start} · stopped after {}", length(ran)),
        Mark::Failed => format!("{start} · {} · {}", length(ran), how_it_ended(entry)),
        Mark::Done => format!("{start} · {}", length(ran)),
    }
}

/// A command's line as it's shown at the top of its output: `$PORT` as the
/// port it was given.
pub fn shown_line(run: &str, port: Option<u16>) -> String {
    match port {
        Some(port) => run
            .replace("${PORT}", &port.to_string())
            .replace("$PORT", &port.to_string()),
        None => run.to_string(),
    }
}

/// The variable the shown line is given in, for the line run to print it.
pub const SHOWN_VARIABLE: &str = "RIDGE_SHOWN";

/// What prints the shown line, dim, before a command's own line runs.
pub fn with_shown_line(line: &str) -> String {
    format!("printf '\\033[2m$ %s\\033[0m\\n' \"${SHOWN_VARIABLE}\"; {line}")
}

/// Kept text as it was shown live: its first line, the shown line, dim.
pub fn dim_shown_line(text: &str) -> String {
    match text.split_once('\n') {
        Some((first, rest)) if first.starts_with("$ ") => format!("\x1b[2m{first}\x1b[0m\n{rest}"),
        None if text.starts_with("$ ") => format!("\x1b[2m{text}\x1b[0m"),
        _ => text.to_string(),
    }
}

/// What New .ridgerunner.yaml puts in the file: a command of each kind,
/// to change.
pub const SAMPLE_FILE: &str =
    "# Commands for Ridgerunner's Commands tab, for everyone who clones this.
commands:
  dev:
    name: Start dev server
    run: npm run dev -- --port $PORT
    long_running: true       # stays up until stopped; not ended by other commands
    port: 5173               # checked free before it starts, and passed as $PORT
    next_free_port: true     # taken: 5174, 5175… instead
  test:
    name: Run the tests
    run: npm test
    # folder: web            # from the repository's top; else the worktree's top
    # env:
    #   DATABASE_URL: postgres://localhost/dev

# hide:                      # found commands to leave out of the list
#   - npm:lint
";

/// Seconds since the epoch.
pub fn now() -> u64 {
    (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)).map_or(0, |d| d.as_secs())
}

/// The variable a command's line is given in, and what runs it: `sh`, as
/// npm and make run theirs, so `&&`, pipes and `$PORT` work. The login shell
/// `ridged` starts, whichever it is, `exec`s this with nothing to quote.
pub const LINE_VARIABLE: &str = "RIDGE_COMMAND";
pub const RUN_LINE: &str = "sh -c \"$RIDGE_COMMAND\"";

/// A command's line in its folder, from the worktree's top: a folder that
/// isn't there fails it, rather than its running elsewhere.
pub fn in_folder(folder: Option<&str>, run: &str) -> String {
    match folder {
        Some(folder) => format!("cd -- '{}' && {run}", folder.replace('\'', r"'\''")),
        None => run.to_string(),
    }
}

/// How long ago `then`, in seconds since the epoch, was at `now`.
pub fn ago(then: u64, now: u64) -> String {
    match now.saturating_sub(then) {
        0..60 => "just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s @ 3600..86400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86400),
    }
}

/// Those running first, then the newest by when each was started: the
/// output's list of earlier ones.
pub fn in_order(entries: &mut [CommandEntry]) {
    entries
        .sort_by(|a, b| (b.running, b.started, &b.output).cmp(&(a.running, a.started, &a.output)));
}

/// The commands to stop when `starting` starts: the others running that
/// don't stay up, and itself, started again.
pub fn ended_by<'a>(
    starting: &Command,
    running: impl IntoIterator<Item = (&'a str, bool)>,
) -> Vec<&'a str> {
    (running.into_iter())
        .filter(|(key, long_running)| *key == starting.key || !long_running)
        .map(|(key, _)| key)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
commands:
  dev:
    name: Start dev server
    run: just dev $PORT
    long_running: true       # stays up until stopped
    port: 5173
    next_free_port: true
  seed:
    name: Seed database
    run: cargo run -p seed -- --fresh
    folder: backend/
    env:
      DATABASE_URL: postgres://localhost/shop_dev
      WORKERS: 4
hide:
  - npm:lint
  - builtin:sync
"#;

    fn project(config: Option<&str>, files: &[(&str, &str)]) -> ProjectFiles {
        ProjectFiles {
            config: config.map(str::to_string),
            files: (files.iter())
                .map(|(p, t)| (p.to_string(), t.to_string()))
                .collect(),
            remotes: vec!["git@github.com:ckedwards/shop.git".into()],
            checkout: None,
        }
    }

    #[test]
    fn the_repositorys_file_gives_its_commands_in_order() {
        let list = list(&project(Some(SAMPLE), &[]), &[], &["/srv/shop"]);
        assert_eq!(list.problems, Vec::<String>::new());
        let [dev, seed] = &list.commands[..] else {
            panic!("{:?}", list.commands)
        };
        assert_eq!(
            (dev.key.as_str(), dev.name.as_str(), dev.run.as_str()),
            ("dev", "Start dev server", "just dev $PORT")
        );
        assert!(dev.long_running && dev.next_free_port);
        assert_eq!(dev.port, Some(5173));
        assert_eq!(seed.folder.as_deref(), Some("backend"));
        assert_eq!(
            seed.env,
            [
                (
                    "DATABASE_URL".into(),
                    "postgres://localhost/shop_dev".into()
                ),
                ("WORKERS".into(), "4".into())
            ]
        );
        assert_eq!(seed.source, Source::Repository);
        assert_eq!(list.hidden, ["builtin:sync"]);
    }

    #[test]
    fn a_command_without_a_name_is_called_by_its_key() {
        let list = list(
            &project(Some("commands:\n  lint:\n    run: cargo clippy\n"), &[]),
            &[],
            &[],
        );
        assert_eq!(list.commands[0].name, "lint");
    }

    #[test]
    fn a_broken_file_says_whats_wrong_and_the_rest_still_comes() {
        let files = [("package.json", r#"{"scripts":{"dev":"vite"}}"#)];
        let list = list(
            &project(Some("commands:\n  dev:\n    runn: x\n"), &files),
            &[],
            &[],
        );
        assert_eq!(list.problems.len(), 1, "{:?}", list.problems);
        assert!(
            list.problems[0].starts_with(".ridgerunner.yaml: "),
            "{:?}",
            list.problems
        );
        assert!(list.problems[0].contains("runn"), "{:?}", list.problems);
        assert_eq!(list.commands[0].key, "npm:dev");
    }

    #[test]
    fn an_empty_file_has_no_commands_and_no_problems() {
        for text in ["", "# nothing yet\n", "commands:\n"] {
            let list = list(&project(Some(text), &[]), &[], &[]);
            assert_eq!(
                (list.commands.len(), list.problems.len()),
                (0, 0),
                "{text:?}"
            );
        }
    }

    const YOURS: &str = r#"
match:
  remote: github.com/ckedwards/shop
commands:
  dev:
    run: npm run dev
  tunnel:
    name: Open tunnel
    run: cloudflared tunnel run shop
hide:
  - just:release
"#;

    #[test]
    fn your_file_adds_commands_and_the_repositorys_wins_a_key_both_have() {
        let files = [("justfile", "release:\n\techo\nbuild:\n\techo\n")];
        let yours = [("shop.yaml".to_string(), YOURS.to_string())];
        let list = list(&project(Some(SAMPLE), &files), &yours, &["/srv/shop"]);
        let keys: Vec<_> = list.commands.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["dev", "seed", "tunnel", "just:build"]);
        assert_eq!(list.get("dev").unwrap().run, "just dev $PORT");
        assert_eq!(
            list.get("tunnel").unwrap().source,
            Source::Yours("shop.yaml".into())
        );
    }

    #[test]
    fn your_file_is_matched_by_a_remote_in_any_protocol_or_a_path() {
        let file = |m: &str| {
            vec![(
                "f.yaml".to_string(),
                format!("match:\n  {m}\ncommands:\n  x:\n    run: x\n"),
            )]
        };
        let p = project(None, &[]);
        let has = |m: &str, places: &[&str]| !list(&p, &file(m), places).commands.is_empty();
        assert!(has("remote: https://github.com/ckedwards/shop", &[]));
        assert!(has("remote: ssh://git@GitHub.com/ckedwards/shop.git", &[]));
        assert!(has("remote: github.com/ckedwards/*", &[]));
        assert!(!has("remote: github.com/ckedwards/shopping", &[]));
        assert!(has(
            "path: /srv/shop",
            &["/srv/shop", "/srv/shop.worktrees/feat"]
        ));
        assert!(has("path: /srv/*", &["/srv/shop/"]));
        assert!(!has("path: /srv/api", &["/srv/shop"]));
        // A run in a worktree of /srv/shop, opened as a workspace of its own.
        let worktree = ProjectFiles {
            checkout: Some("/srv/shop".into()),
            ..project(None, &[])
        };
        let yours = file("path: /srv/shop");
        let found = list(
            &worktree,
            &yours,
            &["/elsewhere/shop-feat", "/elsewhere/shop-feat"],
        );
        assert_eq!(found.commands.len(), 1);
    }

    #[test]
    fn your_file_without_a_match_says_so() {
        let yours = [(
            "loose.yaml".to_string(),
            "commands:\n  x:\n    run: x\n".to_string(),
        )];
        let list = list(&project(None, &[]), &yours, &[]);
        assert_eq!(list.problems, ["loose.yaml: no match: at its top"]);
        assert!(list.commands.is_empty());
    }

    #[test]
    fn hide_takes_found_commands_out() {
        let files = [(
            "package.json",
            r#"{"scripts":{"dev":"vite","lint":"eslint ."}}"#,
        )];
        let list = list(&project(Some(SAMPLE), &files), &[], &[]);
        assert!(list.get("npm:lint").is_none());
        assert!(list.get("npm:dev").is_some());
    }

    #[test]
    fn scripts_run_with_the_package_manager_the_lockfile_names() {
        let files = |extra: &[(&str, &str)]| {
            let mut f = vec![(
                "web/package.json".to_string(),
                r#"{"scripts":{"dev":"vite","build":"vite build","n":1}}"#.to_string(),
            )];
            f.extend(extra.iter().map(|(p, t)| (p.to_string(), t.to_string())));
            discover(&f)
        };
        let found = files(&[("web/pnpm-lock.yaml", "")]);
        assert_eq!(
            found
                .iter()
                .map(|c| (c.key.as_str(), c.run.as_str()))
                .collect::<Vec<_>>(),
            [
                ("web/npm:dev", "pnpm run dev"),
                ("web/npm:build", "pnpm run build")
            ]
        );
        assert_eq!(found[0].folder.as_deref(), Some("web"));
        assert_eq!(found[0].source, Source::Found("web/package.json".into()));
        assert_eq!(files(&[("yarn.lock", "")])[0].run, "yarn run dev");
        assert_eq!(files(&[])[0].run, "npm run dev");
        let named = discover(&[(
            "package.json".into(),
            r#"{"packageManager":"bun@1.2.0","scripts":{"t":"x"}}"#.into(),
        )]);
        assert_eq!(named[0].run, "bun run t");
    }

    #[test]
    fn cargo_gives_build_test_and_clippy_once_for_a_workspace() {
        let found = discover(&[
            ("Cargo.toml".into(), "[workspace]".into()),
            ("crates/Cargo.toml".into(), "[package]".into()),
        ]);
        let runs: Vec<_> = found.iter().map(|c| c.run.as_str()).collect();
        assert_eq!(runs, ["cargo build", "cargo test", "cargo clippy"]);
        let below = discover(&[("api/Cargo.toml".into(), "[package]".into())]);
        assert_eq!(below[0].key, "api/cargo:build");
    }

    #[test]
    fn a_found_group_says_what_hide_left_out() {
        let package = r#"{"scripts": {"dev": "vite", "lint": "eslint ."}}"#;
        let list = list(
            &project(
                Some("hide:\n  - web/npm:lint\n"),
                &[("web/package.json", package)],
            ),
            &[],
            &[],
        );
        let names: Vec<_> = list.commands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["npm run dev"]);
        assert_eq!(
            list.hidden_found,
            [("web/package.json".to_string(), "lint".to_string())]
        );
    }

    #[test]
    fn the_sample_file_reads_as_two_commands() {
        let list = list(&project(Some(SAMPLE_FILE), &[]), &[], &[]);
        assert_eq!(list.problems, Vec::<String>::new());
        let keys: Vec<_> = list.commands.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["dev", "test"]);
    }

    #[test]
    fn a_found_command_is_named_by_its_line() {
        let found = discover(&[("Cargo.toml".into(), "[package]".into())]);
        let names: Vec<_> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["cargo build", "cargo test", "cargo clippy"]);
    }

    #[test]
    fn lengths_and_clock_times_read_as_said() {
        assert_eq!(length(38), "38 s");
        assert_eq!(length(72), "1 min 12 s");
        assert_eq!(length(720), "12 min");
        assert_eq!(length(3780), "1 h 3 min");
        assert_eq!(length(7200), "2 h");
        let at = clock(1_800_000_000);
        assert_eq!((at.len(), &at[2..3]), (5, ":"), "{at}");
    }

    #[test]
    fn the_header_and_the_list_say_how_each_stands() {
        let failed = entry("test", 1000, Some(101), false, false);
        let at = clock(1000);
        assert_eq!(mark(&failed), Mark::Failed);
        assert_eq!(
            header_meta(&failed, false, None, 2000),
            format!("exit 101 · 5 s · {at}")
        );
        assert_eq!(
            earlier_meta(&failed, false, 2000),
            format!("{at} · 5 s · exit 101")
        );
        let done = entry("build", 1000, Some(0), false, false);
        assert_eq!(earlier_meta(&done, false, 2000), format!("{at} · 5 s"));
        let stopped = entry("dev", 1000, None, true, false);
        assert_eq!(mark(&stopped), Mark::Stopped);
        assert_eq!(
            earlier_meta(&stopped, true, 2000),
            format!("{at} · stopped after 5 s")
        );
        let mut server = entry("dev", 1000, None, false, true);
        assert_eq!(header_meta(&server, false, None, 1012), "running · 12 s");
        server.port = Some(5173);
        assert_eq!(
            header_meta(&server, true, Some(5173), 1720),
            "up · 12 min · port 5173"
        );
        server.port = Some(5174);
        assert_eq!(
            header_meta(&server, true, Some(5173), 1060),
            "up · 1 min · port 5174, as 5173 was taken"
        );
        assert_eq!(earlier_meta(&server, true, 1720), "up · 12 min");
    }

    #[test]
    fn the_line_shown_has_its_port() {
        assert_eq!(shown_line("just dev $PORT", Some(5173)), "just dev 5173");
        assert_eq!(
            shown_line("vite --port ${PORT}", Some(5174)),
            "vite --port 5174"
        );
        assert_eq!(shown_line("cargo test", None), "cargo test");
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(with_shown_line("echo ran"))
            .env(SHOWN_VARIABLE, "just dev 5173")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "\x1b[2m$ just dev 5173\x1b[0m\nran\n"
        );
    }

    #[test]
    fn make_targets_leave_out_special_ones_and_variables() {
        let text = ".PHONY: all test\nCC := gcc\nall: build\n\techo\nbuild test: deps\n%.o: %.c\n$(OUT): x\nclean:\n\trm\nx: y = 1\n";
        assert_eq!(make_targets(text), ["all", "build", "test", "clean"]);
    }

    #[test]
    fn just_recipes_leave_out_private_ones_and_settings() {
        let text = "set shell := [\"bash\"]\nversion := \"1\"\n# Runs it\ndev port=\"5173\":\n    vite --port {{port}}\n_helper:\n    true\n[private]\nhidden:\n    true\n@test *args: build\n    cargo test\nalias t := test\n";
        assert_eq!(just_recipes(text), ["dev", "test"]);
    }

    #[test]
    fn mise_tasks_come_from_both_ways_of_writing_them() {
        let text = "[tools]\nnode = \"22\"\n[tasks]\nlint = \"eslint .\"\n\"fmt\" = \"prettier -w .\"\n[tasks.build]\nrun = \"vite build\"\n[tasks.\"db:seed\"]\nrun = \"x\"\n";
        assert_eq!(mise_tasks(text), ["lint", "fmt", "build", "db:seed"]);
    }

    fn entry(
        key: &str,
        started: u64,
        code: Option<u32>,
        stopped: bool,
        running: bool,
    ) -> CommandEntry {
        CommandEntry {
            session: format!("ws#1/cmd-{started}"),
            key: key.into(),
            name: key.into(),
            line: "cargo test".into(),
            port: None,
            started,
            ended: (!running).then_some(started + 5),
            code,
            stopped,
            running,
            output: format!("/state/{started}.log"),
        }
    }

    #[test]
    fn a_row_says_failed_only_when_its_last_attempt_failed() {
        let entries = [
            entry("test", 10, Some(101), false, false),
            entry("test", 20, Some(0), false, false),
            entry("lint", 10, Some(1), false, false),
            entry("dev", 10, None, true, false),
            entry("build", 10, Some(2), false, false),
            entry("build", 30, None, false, true),
        ];
        assert!(last_failure(&entries, "test").is_none());
        assert_eq!(last_failure(&entries, "lint").unwrap().code, Some(1));
        assert!(
            last_failure(&entries, "dev").is_none(),
            "stopped isn't failed"
        );
        assert_eq!(
            last_failure(&entries, "build").unwrap().code,
            Some(2),
            "running isn't an attempt yet"
        );
    }

    #[test]
    fn ask_claude_sends_the_command_its_code_and_its_output() {
        let failed = entry("test", 10, Some(101), false, false);
        assert_eq!(
            ask_message(&failed).unwrap(),
            "`cargo test` exited with code 101. Its output: /state/10.log"
        );
        assert!(ask_message(&entry("test", 10, Some(0), false, false)).is_none());
        assert!(ask_message(&entry("test", 10, None, false, false)).is_none());
        assert!(ask_message(&entry("test", 10, Some(130), true, false)).is_none());
    }

    #[test]
    fn ask_waxwing_sends_the_end_of_the_output_itself() {
        let failed = entry("test", 10, Some(101), false, false);
        assert_eq!(
            ask_message_with_output(&failed, "running 2 tests\nFAILED a\n").unwrap(),
            "`cargo test` exited with code 101. Its output:\n\n```\nrunning 2 tests\nFAILED a\n```"
        );
        let long: String = (1..=100).map(|n| format!("line {n}\n")).collect();
        let message = ask_message_with_output(&failed, &long).unwrap();
        assert!(message.contains("(its last 80 lines; 20 before them):\n\n```\nline 21\n"));
        assert!(message.ends_with("line 100\n```"));
        let ok = entry("test", 10, Some(0), false, false);
        assert!(ask_message_with_output(&ok, "fine").is_none());
    }

    #[test]
    fn earlier_ones_list_those_running_then_the_newest_started() {
        let mut entries = vec![
            entry("a", 10, Some(0), false, false),
            entry("dev", 5, None, false, true),
            entry("b", 30, Some(0), false, false),
        ];
        in_order(&mut entries);
        let keys: Vec<_> = entries.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["dev", "b", "a"]);
    }

    #[test]
    fn starting_a_command_ends_the_others_but_those_that_stay_up() {
        let list = list(&project(Some(SAMPLE), &[]), &[], &[]);
        let seed = list.get("seed").unwrap();
        let running = [("dev", true), ("npm:test", false), ("seed", false)];
        assert_eq!(ended_by(seed, running), ["npm:test", "seed"]);
        let dev = list.get("dev").unwrap();
        assert_eq!(ended_by(dev, running), ["dev", "npm:test", "seed"]);
    }

    #[test]
    fn a_line_is_given_to_the_shell_whole() {
        for login in ["sh", "bash", "fish", "zsh"] {
            let out = std::process::Command::new(login)
                .args(["-c", &format!("exec {RUN_LINE}")])
                .env(
                    LINE_VARIABLE,
                    "echo a && echo 'b c' | tr b B; echo \"$PORT\"",
                )
                .env("PORT", "5173")
                .output();
            // A shell not installed here isn't tried.
            let Ok(out) = out else { continue };
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                "a\nB c\n5173\n",
                "{login}"
            );
        }
    }

    #[test]
    fn a_command_runs_in_its_folder_or_not_at_all() {
        assert_eq!(in_folder(None, "make"), "make");
        assert_eq!(
            in_folder(Some("back end"), "make"),
            "cd -- 'back end' && make"
        );
        let dir = std::env::temp_dir();
        let run = |line: &str| {
            std::process::Command::new("sh")
                .args(["-c", &format!("exec {RUN_LINE}")])
                .env(LINE_VARIABLE, line)
                .current_dir(&dir)
                .output()
                .unwrap()
        };
        assert!(
            !run(&in_folder(Some("no-such-folder-here"), "true"))
                .status
                .success()
        );
    }

    #[test]
    fn a_failure_is_marked_on_the_tab_until_its_looked_at() {
        let mut panel = Panel {
            history: vec![entry("test", 100, Some(1), false, false)],
            ..Panel::default()
        };
        assert!(panel.failed_unseen());
        panel.seen = 200;
        assert!(!panel.failed_unseen());
    }

    #[test]
    fn how_it_ended_reads_as_the_row_says() {
        assert_eq!(how_it_ended(&entry("t", 1, Some(0), false, false)), "done");
        assert_eq!(
            how_it_ended(&entry("t", 1, Some(101), false, false)),
            "exit 101"
        );
        assert_eq!(
            how_it_ended(&entry("t", 1, Some(130), true, false)),
            "stopped"
        );
        assert_eq!(how_it_ended(&entry("t", 1, None, false, false)), "ended");
        assert_eq!(
            how_it_ended(&entry("builtin:sync", 1, Some(76), false, false)),
            "agent stopped"
        );
        assert_eq!(
            how_it_ended(&entry("t", 1, Some(76), false, false)),
            "exit 76"
        );
        assert_eq!(ago(100, 220), "2 min ago");
    }
}
