//! What the app keeps between launches: the workspaces, each with its runs,
//! and the places added before, for the add-workspace field. Runs keep their
//! ids, which name their sessions, so a launch attaches to the sessions
//! `ridged` kept.

use crate::split::Sizes;
use crate::theme::Pair;
use crate::workspace::Credentials;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize)]
pub struct State {
    pub workspaces: Vec<SavedWorkspace>,
    pub active: usize,
    /// Places added before, most recent first, as typed in the field.
    pub recent: Vec<String>,
    /// What closing a run does with its worktree, when remembered: remove it
    /// (true) or keep it.
    #[serde(default)]
    pub close_removes_worktree: Option<bool>,
    /// Sounds for runs that need you or finish; on unless turned off here,
    /// until settings can.
    #[serde(default = "on")]
    pub sounds: bool,
    /// Which pair of themes.
    #[serde(default)]
    pub theme: Pair,
    /// Which of the pair: the system's, or one chosen.
    #[serde(default)]
    pub appearance: Appearance,
    /// Lines each new terminal keeps.
    #[serde(default = "scrollback")]
    pub scrollback: u32,
    /// What a new worktree's container gets of the host's, to start.
    #[serde(default)]
    pub container: Credentials,
    /// The panes' sizes, where dragged.
    #[serde(default)]
    pub sizes: Sizes,
    /// How the agent is shown.
    #[serde(default)]
    pub agent: AgentPane,
}

/// As at a first launch: what the settings start from.
impl Default for State {
    fn default() -> Self {
        Self {
            workspaces: Vec::new(),
            active: 0,
            recent: Vec::new(),
            close_removes_worktree: None,
            sounds: true,
            theme: Pair::House,
            appearance: Appearance::System,
            scrollback: scrollback(),
            container: Credentials::default(),
            sizes: Sizes::default(),
            agent: AgentPane::Sidebar,
        }
    }
}

/// How the agent is shown: collapsed, a sidebar beside the tabs, or filling
/// the run.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum AgentPane {
    Collapsed,
    #[default]
    Sidebar,
    Wide,
}

/// Light or dark: the system's, or one chosen.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// The scrollback the settings offer.
pub const SCROLLBACKS: [u32; 4] = [5_000, 10_000, 50_000, 100_000];

fn scrollback() -> u32 {
    10_000
}

fn on() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
pub struct SavedWorkspace {
    /// As [`crate::link::Target`] reads it.
    pub target: String,
    pub path: String,
    /// Opened in its devcontainer.
    #[serde(default)]
    pub devcontainer: bool,
    pub runs: Vec<SavedRun>,
    pub active_run: usize,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct SavedRun {
    pub id: u32,
    pub path: String,
    /// In a container of its own, given these: brought up again at launch.
    #[serde(default)]
    pub container: Option<Credentials>,
    /// The agent's conversation, resumed when `ridged` has lost the agent.
    #[serde(default)]
    pub conversation: Option<String>,
    /// The tabs after the files tab, in order.
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active_tab: usize,
    #[serde(default)]
    pub showing_changes: bool,
    /// The files open in the files tab, the one shown, and whether its tree
    /// has every file.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub all_files: bool,
    /// When it was last on screen, in seconds since the epoch.
    #[serde(default)]
    pub seen: Option<u64>,
    /// Where its terminals start, when not `path`: the folder it began in,
    /// after it followed its agent into another worktree. The agent's
    /// conversation is kept by the folder it began in.
    #[serde(default)]
    pub cwd: Option<String>,
}

/// A tab after the files tab, with the name it was given.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedTab {
    #[serde(flatten)]
    pub tab: SavedKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SavedKind {
    /// A shell, by the number that names its session.
    Shell(u32),
    /// A file, by its path in the run's folder.
    File(String),
    /// A browser page, by its URL.
    Page(String),
}

/// A moment, as seconds since the epoch, to keep in the file.
pub fn to_epoch(at: std::time::Instant) -> u64 {
    let ago = at.elapsed();
    let now = std::time::SystemTime::now();
    (now - ago)
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A moment kept in the file, back as an `Instant`; one in the future, as
/// a changed clock makes, is now.
pub fn from_epoch(secs: u64) -> std::time::Instant {
    let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    let ago = std::time::SystemTime::now()
        .duration_since(then)
        .unwrap_or_default();
    let now = std::time::Instant::now();
    now.checked_sub(ago).unwrap_or(now)
}

/// `$XDG_STATE_HOME/ridgerunner/state.json`, or under `~/.local/state`; on
/// macOS, under `~/Library/Application Support/Ridgerunner`.
fn file() -> Option<PathBuf> {
    Some(dir()?.join("state.json"))
}

/// Where the app keeps what it can make again: `$XDG_CACHE_HOME/ridgerunner`,
/// or under `~/.cache`; on macOS, `~/Library/Caches/Ridgerunner`.
pub fn cache_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Caches/Ridgerunner"));
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".cache")))?;
    Some(cache.join("ridgerunner"))
}

/// Where the browser keeps its profile: cookies and storage, so a sign-in
/// survives a restart. `$XDG_DATA_HOME/ridgerunner/browser`, or under
/// `~/.local/share`; on macOS, beside the state.
pub fn browser_profile() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return Some(dir()?.join("browser"));
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".local/share")))?;
    Some(data.join("ridgerunner/browser"))
}

/// Where the app keeps what it keeps.
fn dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir = if cfg!(target_os = "macos") {
        home?.join("Library/Application Support/Ridgerunner")
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home.map(|h| h.join(".local/state")))?
            .join("ridgerunner")
    };
    Some(dir)
}

/// A buffer's edits not saved, kept across a quit: its text, and the file
/// it is based on.
#[derive(Serialize, Deserialize)]
pub struct Unsaved {
    pub base: proto::FileText,
    pub text: String,
}

/// Each buffer's file, in `unsaved/` by its key's digest: a key is a host
/// and a path on it.
fn unsaved_file(key: &str) -> Option<PathBuf> {
    let name = format!("{:016x}.json", proto::digest(key.as_bytes()));
    Some(dir()?.join("unsaved").join(name))
}

/// Keeps a buffer's edits, written beside and renamed over, so a crash
/// leaves the old ones or the new.
pub fn keep_unsaved(key: &str, unsaved: &Unsaved) {
    let Some(file) = unsaved_file(key) else {
        return;
    };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(file.parent().unwrap())?;
        let temp = file.with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec(unsaved)?)?;
        std::fs::rename(&temp, &file)
    };
    if let Err(e) = write() {
        eprintln!("ridge: can't keep unsaved edits in {}: {e}", file.display());
    }
}

pub fn unsaved(key: &str) -> Option<Unsaved> {
    let bytes = std::fs::read(unsaved_file(key)?).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn has_unsaved(key: &str) -> bool {
    unsaved_file(key).is_some_and(|f| f.exists())
}

/// Forgets a buffer's edits: saved, reloaded over, or closed unsaved.
pub fn forget_unsaved(key: &str) {
    if let Some(file) = unsaved_file(key) {
        let _ = std::fs::remove_file(file);
    }
}

/// The key a buffer's edits are kept under.
pub fn unsaved_key(target: &str, path: &str) -> String {
    format!("{target}\0{path}")
}

/// The saved state, or an empty one: a file that won't read is reported
/// and left for the next save to replace.
pub fn load() -> State {
    let Some(file) = file() else {
        return State::default();
    };
    match std::fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            eprintln!(
                "ridge: {} doesn't read, starting afresh: {e}",
                file.display()
            );
            State::default()
        }),
        Err(_) => State::default(),
    }
}

/// Written to a temporary file, then renamed over the old, so a crash never
/// leaves half a file.
pub fn save(state: &State) {
    let Some(file) = file() else { return };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(file.parent().unwrap())?;
        let temporary = file.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(state)?)?;
        std::fs::rename(&temporary, &file)
    };
    if let Err(e) = write() {
        eprintln!("ridge: can't save {}: {e}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn moments_keep_to_the_second() {
        let at = Instant::now() - Duration::from_secs(90);
        let back = from_epoch(to_epoch(at));
        let off = back.max(at) - back.min(at);
        assert!(off <= Duration::from_secs(1), "{off:?}");
    }

    #[test]
    fn a_moment_in_the_future_is_now() {
        let later = to_epoch(Instant::now()) + 3600;
        assert!(from_epoch(later) <= Instant::now());
    }

    #[test]
    fn a_first_launch_starts_from_the_settings_defaults() {
        let empty: State =
            serde_json::from_str(r#"{"workspaces":[],"active":0,"recent":[]}"#).unwrap();
        for state in [empty, State::default()] {
            assert!(state.sounds);
            assert_eq!(state.scrollback, 10_000);
            assert_eq!(state.theme, Pair::House);
            assert_eq!(state.appearance, Appearance::System);
            assert_eq!(state.container, Credentials::default());
            assert_eq!(state.close_removes_worktree, None);
            assert_eq!(state.agent, AgentPane::Sidebar);
        }
    }

    #[test]
    fn the_agent_pane_is_kept_by_name() {
        let state = State {
            agent: AgentPane::Wide,
            ..State::default()
        };
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains(r#""agent":"wide""#));
        let back: State = serde_json::from_str(&json).unwrap();
        assert_eq!(back.agent, AgentPane::Wide);
    }

    #[test]
    fn a_tab_keeps_its_name_and_one_without_writes_none() {
        let tabs = vec![
            SavedTab {
                tab: SavedKind::Shell(2),
                name: Some("server".into()),
            },
            SavedTab {
                tab: SavedKind::File("src/main.rs".into()),
                name: None,
            },
        ];
        let json = serde_json::to_string(&tabs).unwrap();
        // A tab without a name is written as it was before names.
        assert_eq!(
            json,
            r#"[{"shell":2,"name":"server"},{"file":"src/main.rs"}]"#
        );
        let back: Vec<SavedTab> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, tabs);
    }
}
