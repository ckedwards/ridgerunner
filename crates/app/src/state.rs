//! What the app keeps between launches: the workspaces, each with its runs,
//! and the places added before, for the add-workspace field. Runs keep their
//! ids, which name their sessions, so a launch attaches to the sessions
//! `ridged` kept.

use crate::workspace::Credentials;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Default)]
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

#[derive(Serialize, Deserialize)]
pub struct SavedRun {
    pub id: u32,
    pub path: String,
    /// In a container of its own, given these: brought up again at launch.
    #[serde(default)]
    pub container: Option<Credentials>,
}

/// `$XDG_STATE_HOME/ridgerunner/state.json`, or under `~/.local/state`; on
/// macOS, under `~/Library/Application Support/Ridgerunner`.
fn file() -> Option<PathBuf> {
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
    Some(dir.join("state.json"))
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
