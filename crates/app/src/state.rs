//! What the app keeps between launches: the workspaces, each with its runs,
//! and the places added before, for the add-workspace field. Runs keep their
//! ids, which name their sessions, so a launch attaches to the sessions
//! `ridged` kept.

use crate::split::Sizes;
use crate::theme::Pair;
use crate::workspace::{Credentials, RunName};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// `workspaces` and the fields that say what a workspace or a run is have no
/// default on purpose: one renamed then fails to read rather than reading as
/// empty, so what it held is kept, not lost.
#[derive(Serialize, Deserialize)]
pub struct State {
    /// This app's id, which its sessions in `ridged` are kept with, so that
    /// another app, such as a dev build with a state of its own, is never
    /// shown them or ends them from another build's server.
    #[serde(default = "new_app_id")]
    pub app: String,
    pub workspaces: Vec<Kept<SavedWorkspace>>,
    #[serde(default)]
    pub active: usize,
    /// Places added before, most recent first, as typed in the field.
    #[serde(default)]
    pub recent: Vec<String>,
    /// Close a run without asking when everything that can go is safe to:
    /// its worktree clean, its branches merged.
    #[serde(default)]
    pub close_quietly: bool,
    /// How far the agent's tools reach into the workspace's runs.
    #[serde(default)]
    pub agent_runs: AgentRuns,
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
    /// The agent a new run starts with; none until the first launch's
    /// question is answered.
    #[serde(default)]
    pub default_agent: Option<crate::workspace::AgentKind>,
    /// Keyboard shortcuts changed in Settings, by the shortcut's id, each
    /// with its keys in GPUI's spelling; the rest are on their defaults.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, Vec<String>>,
    /// Sign the pane in to a site that refuses it with the user's own
    /// browser's session, through the Ridgerunner extension. Off unless
    /// turned on.
    #[serde(default)]
    pub cookie_handoff: bool,
    /// Waxwing's opened tool calls show what the model sent and got,
    /// whole and as they are. Off unless turned on.
    #[serde(default)]
    pub waxwing_raw: bool,
    /// The lookout pulls what lands on its default branch by itself. Off
    /// unless turned on: the user pulls.
    #[serde(default)]
    pub auto_pull: bool,
    /// The sites whose pages that load as a 404 offer no handoff, from the
    /// strip's "Don't show again"; Settings' Reset empties it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub handoff_quiet: BTreeSet<String>,
    /// Where a handoff signs in for pages whose sign-in request doesn't
    /// say: the start of the pages' address, to the page to sign in from.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub handoff_starts: BTreeMap<String, String>,
}

fn new_app_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// What the agent may do to the workspace's runs, through `start_run` and
/// `close_run`: Claude Code asks before each call either way.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentRuns {
    Off,
    Start,
    #[default]
    StartAndClose,
}

/// As at a first launch: what the settings start from.
impl Default for State {
    fn default() -> Self {
        Self {
            app: new_app_id(),
            workspaces: Vec::new(),
            active: 0,
            recent: Vec::new(),
            close_quietly: false,
            agent_runs: AgentRuns::default(),
            sounds: true,
            theme: Pair::House,
            appearance: Appearance::System,
            scrollback: scrollback(),
            container: Credentials::default(),
            sizes: Sizes::default(),
            agent: AgentPane::Sidebar,
            default_agent: None,
            shortcuts: BTreeMap::new(),
            cookie_handoff: false,
            waxwing_raw: false,
            auto_pull: false,
            handoff_quiet: BTreeSet::new(),
            handoff_starts: BTreeMap::new(),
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
    /// How work goes in it, once known.
    #[serde(default)]
    pub flow: Option<crate::workspace::Flow>,
    /// Its lookout was unlocked by the user.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlocked: bool,
    pub runs: Vec<SavedRun>,
    #[serde(default)]
    pub active_run: usize,
}

/// A saved piece as read, or as it was in the file when it didn't read, with
/// why: kept so the next save writes it back rather than dropping it.
pub enum Kept<T> {
    Read(T),
    Unread(serde_json::Value, String),
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Kept<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        Ok(match T::deserialize(&value) {
            Ok(read) => Kept::Read(read),
            Err(e) => Kept::Unread(value, e.to_string()),
        })
    }
}

impl<T: Serialize> Serialize for Kept<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Kept::Read(read) => read.serialize(s),
            Kept::Unread(value, _) => value.serialize(s),
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct SavedRun {
    pub id: u32,
    /// Its name, and the user's for it. A run saved without one is named at
    /// launch after the branch it's on.
    #[serde(flatten)]
    pub name: RunName,
    pub path: String,
    /// In a container of its own, given these: brought up again at launch.
    #[serde(default)]
    pub container: Option<Credentials>,
    /// The agent's conversation, resumed when `ridged` has lost the agent.
    #[serde(default)]
    pub conversation: Option<String>,
    /// Which agent it has.
    #[serde(default)]
    pub agent: crate::workspace::AgentKind,
    /// The tabs on its bench, in order.
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    /// The highest number a tab of it has had: the next gets one more.
    #[serde(default)]
    pub last_tab: u32,
    #[serde(default)]
    pub active_tab: usize,
    /// Which of its views was shown.
    #[serde(default)]
    pub view: crate::workspace::View,
    /// The files open in Files, the one shown there, and the one shown in
    /// Changes.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub change: Option<String>,
    /// When it was last on screen, in seconds since the epoch.
    #[serde(default)]
    pub seen: Option<u64>,
    /// Where its terminals start, when not `path`: the folder it began in,
    /// after it followed its agent into another worktree. The agent's
    /// conversation is kept by the folder it began in.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Set to close itself once its pull requests are merged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub close_when_merged: bool,
    /// Why it didn't, when its pull requests merged but closing then would
    /// have lost something: shown until the run is next shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
}

impl SavedRun {
    /// A run in `path` that hasn't started: opened as a saved one is, so its
    /// agent starts when it's first shown.
    pub fn unstarted(
        id: u32,
        path: String,
        agent: crate::workspace::AgentKind,
        view: crate::workspace::View,
    ) -> Self {
        Self {
            id,
            name: RunName::default(),
            path,
            container: None,
            conversation: None,
            agent,
            tabs: Vec::new(),
            last_tab: 0,
            active_tab: 0,
            view,
            files: Vec::new(),
            file: None,
            change: None,
            seen: None,
            cwd: None,
            close_when_merged: false,
            stopped: None,
        }
    }
}

/// A tab on a run's bench, with the name it was given and the number the
/// agent's tools know it by.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedTab {
    #[serde(flatten)]
    pub tab: SavedKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SavedKind {
    /// A shell, by the number that names its session.
    Shell(u32),
    /// A shell moved here from the run `run`, whose number still names its
    /// session with its own.
    MovedShell { run: u32, n: u32 },
    /// A file, by its path in the run's folder.
    File(String),
    /// A scratchpad, by its number in the run; its text is kept with the
    /// unsaved edits, by [`scratch_key`].
    Scratch(u32),
    /// A browser page, with where it was.
    Page(SavedPage),
    /// A page in the agent's own profile, with where it was: loaded again,
    /// in a new profile, when shown or at the agent's next call.
    Agent(SavedPage),
}

/// A page tab: its address, and how the user left it. Read from a bare
/// address too, as pages were kept before.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(from = "PageForm")]
pub struct SavedPage {
    pub url: String,
    /// Its last title, shown until it loads again.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Ladybird's zoom, where it isn't 100%.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub zoom: f64,
    /// Where it was scrolled to, in CSS pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<[f64; 2]>,
    /// The size forced on it, in CSS pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[u32; 2]>,
    /// Whether the user let the agent use it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent: bool,
    /// Whether its sound is muted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// In the agent's profile, whether the user has muted or unmuted it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute_set: bool,
    /// Whether the agent opened it, for the user to see.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_agent: bool,
}

impl SavedPage {
    pub fn at(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: String::new(),
            zoom: 1.,
            scroll: None,
            size: None,
            agent: false,
            muted: false,
            mute_set: false,
            by_agent: false,
        }
    }
}

fn one() -> f64 {
    1.
}

fn is_one(zoom: &f64) -> bool {
    *zoom == 1.
}

/// A page as the file has it: a bare address, or with the rest.
#[derive(Deserialize)]
#[serde(untagged)]
enum PageForm {
    Url(String),
    Full {
        url: String,
        #[serde(default)]
        title: String,
        #[serde(default = "one")]
        zoom: f64,
        #[serde(default)]
        scroll: Option<[f64; 2]>,
        #[serde(default)]
        size: Option<[u32; 2]>,
        #[serde(default)]
        agent: bool,
        #[serde(default)]
        muted: bool,
        #[serde(default)]
        mute_set: bool,
        #[serde(default)]
        by_agent: bool,
    },
}

impl From<PageForm> for SavedPage {
    fn from(form: PageForm) -> Self {
        match form {
            PageForm::Url(url) => SavedPage::at(url),
            PageForm::Full {
                url,
                title,
                zoom,
                scroll,
                size,
                agent,
                muted,
                mute_set,
                by_agent,
            } => SavedPage {
                url,
                title,
                zoom,
                scroll,
                size,
                agent,
                muted,
                mute_set,
                by_agent,
            },
        }
    }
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

/// Where the Ridgerunner extension's files and its helper are put while the
/// cookie handoff is on, so the browsers' manifests and an unpacked
/// extension keep their paths across an update: beside the browser profile.
pub fn extension_dir() -> Option<PathBuf> {
    Some(browser_profile()?.with_file_name("extension"))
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

/// Keeps a buffer's edits under another key, `to`, in place of any there: a
/// scratchpad moved to another run.
pub fn move_unsaved(from: &str, to: &str) {
    if let (Some(from), Some(to)) = (unsaved_file(from), unsaved_file(to))
        && let Err(e) = move_over(&from, &to)
    {
        eprintln!("ridge: can't move unsaved edits to {}: {e}", to.display());
    }
}

/// Moves the file at `from`, if there is one, to `to`, over any there: with
/// none to move, `to` goes, as it's not what was moved.
fn move_over(from: &Path, to: &Path) -> std::io::Result<()> {
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    match std::fs::rename(from, to) {
        Err(e) if gone(&e) => std::fs::remove_file(to).or_else(|e| match gone(&e) {
            true => Ok(()),
            false => Err(e),
        }),
        moved => moved,
    }
}

/// The key a buffer's edits are kept under.
pub fn unsaved_key(target: &str, path: &str) -> String {
    format!("{target}\0{path}")
}

/// The key a scratchpad's text is kept under: the scratchpad numbered `n`
/// in the run `run` of the workspace at `workspace` on `target`. No file's
/// path has a nul in it, so it's never a file's key.
pub fn scratch_key(target: &str, workspace: &str, run: u32, n: u32) -> String {
    unsaved_key(target, &format!("scratch\0{workspace}\0{run}\0{n}"))
}

/// The state file: read once at launch, then written whenever what's kept
/// changes.
pub struct Store {
    file: Option<PathBuf>,
    /// What was last written, so the same state isn't written again.
    written: Option<Vec<u8>>,
    /// The file didn't read and couldn't be moved aside: it's left alone
    /// rather than written over.
    frozen: bool,
}

impl Store {
    /// The state file where the app keeps it.
    pub fn open() -> Self {
        Self::at(file())
    }

    fn at(file: Option<PathBuf>) -> Self {
        Self {
            file,
            written: None,
            frozen: false,
        }
    }

    /// The saved state, or an empty one, with what went wrong to tell the
    /// user. A file that doesn't read is moved aside, as
    /// `state.json.bad-<seconds since the epoch>`, before anything is written
    /// over it.
    pub fn load(&mut self) -> (State, Option<String>) {
        let Some(file) = self.file.clone() else {
            return (State::default(), None);
        };
        let why = match std::fs::read(&file) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(state) => return (state, None),
                Err(e) => e.to_string(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (State::default(), None);
            }
            Err(e) => e.to_string(),
        };
        let aside = aside(&file);
        let notice = match std::fs::rename(&file, &aside) {
            Ok(()) => format!(
                "{} didn't read ({why}), so the app started without it. It's kept as {}.",
                file.display(),
                aside.display()
            ),
            Err(e) => {
                self.frozen = true;
                format!(
                    "{} didn't read ({why}) and couldn't be moved aside ({e}), so the app \
                     started without it and won't save over it.",
                    file.display()
                )
            }
        };
        eprintln!("ridge: {notice}");
        (State::default(), Some(notice))
    }

    /// Writes the state, unless it's what was last written. Written to a
    /// temporary file, then renamed over the old, so a crash never leaves
    /// half a file.
    pub fn save(&mut self, state: &State) {
        let Some(file) = self.file.as_ref().filter(|_| !self.frozen) else {
            return;
        };
        let bytes = match serde_json::to_vec_pretty(state) {
            Ok(bytes) => bytes,
            Err(e) => return eprintln!("ridge: can't save {}: {e}", file.display()),
        };
        if self.written.as_ref() == Some(&bytes) {
            return;
        }
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(file.parent().unwrap())?;
            let temporary = file.with_extension("json.tmp");
            std::fs::write(&temporary, &bytes)?;
            std::fs::rename(&temporary, file)
        };
        match write() {
            Ok(()) => self.written = Some(bytes),
            Err(e) => eprintln!("ridge: can't save {}: {e}", file.display()),
        }
    }
}

/// Where a state file that didn't read is moved: beside it, named for now.
fn aside(file: &Path) -> PathBuf {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".bad-{now}"));
    file.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_run_keeps_its_name_and_the_users_across_a_restart() {
        let run: SavedRun = serde_json::from_str(r#"{"id": 2, "path": "/w"}"#).unwrap();
        let mut name = run.name.clone();
        name.learn(Some("fix/a"));
        name.rename("parser");
        let saved = SavedRun { name, ..run };
        let json = serde_json::to_value(&saved).unwrap();
        assert_eq!(json["name"], "fix/a");
        assert_eq!(json["renamed"], "parser");
        let back: SavedRun = serde_json::from_value(json).unwrap();
        assert_eq!(back.name, saved.name);
        assert_eq!(back.name.shown(), Some("parser"));
    }

    #[test]
    fn a_run_saved_without_a_name_is_named_after_its_branch() {
        let run: SavedRun = serde_json::from_str(r#"{"id": 2, "path": "/w"}"#).unwrap();
        assert_eq!(run.name, RunName::default());
        // As the workspace names it once the branch is known at launch.
        let mut name = run.name;
        assert!(name.learn(Some("feat/x")));
        assert_eq!(name.shown(), Some("feat/x"));
        // Nothing written for what it hasn't got.
        let unnamed: SavedRun = serde_json::from_str(r#"{"id": 3, "path": "/v"}"#).unwrap();
        let json = serde_json::to_value(&unnamed).unwrap();
        assert!(json.get("name").is_none() && json.get("renamed").is_none());
    }

    #[test]
    fn a_page_reads_from_a_bare_address_as_before() {
        let tab: SavedTab = serde_json::from_str(r#"{"page":"https://a.b/"}"#).unwrap();
        assert_eq!(tab.tab, SavedKind::Page(SavedPage::at("https://a.b/")));
    }

    #[test]
    fn a_page_saved_with_no_title_still_reads() {
        let json = r#"{"page":{"url":"https://a.b/","zoom":1.5}}"#;
        let tab: SavedTab = serde_json::from_str(json).unwrap();
        let page = SavedPage {
            zoom: 1.5,
            ..SavedPage::at("https://a.b/")
        };
        assert_eq!(tab.tab, SavedKind::Page(page));
    }

    #[test]
    fn a_page_keeps_how_it_was_left_and_only_what_isnt_a_default() {
        let page = SavedPage {
            url: "http://localhost:5173/".into(),
            title: "Shop".into(),
            zoom: 1.25,
            scroll: Some([0., 840.]),
            size: Some([390, 844]),
            agent: true,
            muted: true,
            mute_set: true,
            by_agent: true,
        };
        let tab = SavedTab {
            tab: SavedKind::Page(page.clone()),
            name: None,
            number: None,
        };
        let json = serde_json::to_string(&tab).unwrap();
        assert_eq!(serde_json::from_str::<SavedTab>(&json).unwrap(), tab);
        let plain = serde_json::to_string(&SavedKind::Agent(SavedPage::at("about:blank"))).unwrap();
        assert_eq!(plain, r#"{"agent":{"url":"about:blank"}}"#);
    }

    #[test]
    fn changed_shortcuts_come_back_and_none_are_written_until_one_is() {
        let mut state = State::default();
        let json = serde_json::to_string(&state).unwrap();
        assert!(!json.contains("shortcuts"), "{json}");
        state
            .shortcuts
            .insert("next-run".into(), vec!["ctrl-alt-pagedown".into()]);
        let json = serde_json::to_string(&state).unwrap();
        let back: State = serde_json::from_str(&json).unwrap();
        assert_eq!(back.shortcuts, state.shortcuts);
    }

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
            assert!(!state.close_quietly);
            assert_eq!(state.agent_runs, AgentRuns::StartAndClose);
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
    fn unsaved_edits_move_over_what_was_there() {
        let dir = std::env::temp_dir().join(format!("ridge-moved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::write(&from, "new").unwrap();
        std::fs::write(&to, "old").unwrap();
        move_over(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        // Nothing to move, as an empty scratchpad: what was there isn't its.
        move_over(&from, &to).unwrap();
        assert!(!to.exists());
        move_over(&from, &to).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_shell_moved_from_another_run_is_kept_by_that_runs_number() {
        let tab = SavedTab {
            tab: SavedKind::MovedShell { run: 3, n: 2 },
            name: None,
            number: None,
        };
        let json = serde_json::to_string(&tab).unwrap();
        assert_eq!(json, r#"{"movedshell":{"run":3,"n":2}}"#);
        assert_eq!(serde_json::from_str::<SavedTab>(&json).unwrap(), tab);
    }

    #[test]
    fn a_scratchpad_is_kept_by_its_number() {
        let tab = SavedTab {
            tab: SavedKind::Scratch(2),
            name: Some("notes".into()),
            number: None,
        };
        let json = serde_json::to_string(&tab).unwrap();
        assert_eq!(json, r#"{"scratch":2,"name":"notes"}"#);
        assert_eq!(serde_json::from_str::<SavedTab>(&json).unwrap(), tab);
    }

    #[test]
    fn a_scratchpads_text_has_a_key_of_its_own() {
        let key = scratch_key("local", "/w", 3, 1);
        assert_ne!(key, scratch_key("local", "/w", 3, 2));
        assert_ne!(key, scratch_key("local", "/w", 4, 1));
        assert_ne!(key, scratch_key("local", "/v", 3, 1));
        assert_ne!(key, scratch_key("ssh:devbox", "/w", 3, 1));
        assert_ne!(key, unsaved_key("local", "/w/scratch"));
    }

    #[test]
    fn a_tab_keeps_its_name_and_one_without_writes_none() {
        let tabs = vec![
            SavedTab {
                tab: SavedKind::Shell(2),
                name: Some("server".into()),
                number: None,
            },
            SavedTab {
                tab: SavedKind::File("src/main.rs".into()),
                name: None,
                number: None,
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

    /// A folder of its own for each test, emptied first.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ridge-state-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn no_file_is_a_first_launch_without_a_notice() {
        let dir = folder("none");
        let (state, notice) = Store::at(Some(dir.join("state.json"))).load();
        assert!(state.workspaces.is_empty());
        assert_eq!(notice, None);
    }

    #[test]
    fn a_file_that_doesnt_read_is_moved_aside_before_a_save() {
        let dir = folder("bad");
        let file = dir.join("state.json");
        std::fs::write(&file, "{ not json").unwrap();
        let mut store = Store::at(Some(file.clone()));
        let (state, notice) = store.load();
        assert!(state.workspaces.is_empty());
        assert!(notice.unwrap().contains("state.json.bad-"));
        store.save(&state);
        let names = files_in(&dir);
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(names[0], "state.json");
        assert!(names[1].starts_with("state.json.bad-"), "{names:?}");
        assert_eq!(std::fs::read(dir.join(&names[1])).unwrap(), b"{ not json");
    }

    #[test]
    fn a_workspace_that_doesnt_read_is_written_back_as_it_was() {
        let dir = folder("kept");
        let file = dir.join("state.json");
        let odd = r#"{"target":"local","folder":"/srv/api","runs":[]}"#;
        std::fs::write(
            &file,
            format!(
                r#"{{"workspaces":[{odd},{{"target":"local","path":"/srv/web","runs":[]}}],"active":0,"recent":[]}}"#
            ),
        )
        .unwrap();
        let mut store = Store::at(Some(file.clone()));
        let (state, notice) = store.load();
        assert_eq!(notice, None);
        match &state.workspaces[..] {
            [Kept::Unread(_, why), Kept::Read(web)] => {
                assert!(why.contains("path"), "{why}");
                assert_eq!(web.path, "/srv/web");
            }
            _ => panic!("expected one unread workspace, then one read"),
        }
        store.save(&state);
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let odd: serde_json::Value = serde_json::from_str(odd).unwrap();
        assert_eq!(written["workspaces"][0], odd);
    }

    #[test]
    fn a_missing_workspaces_list_is_a_file_that_doesnt_read() {
        let dir = folder("renamed");
        let file = dir.join("state.json");
        std::fs::write(&file, r#"{"spaces":[],"active":0,"recent":[]}"#).unwrap();
        let (_, notice) = Store::at(Some(file)).load();
        assert!(notice.is_some());
        assert!(files_in(&dir)[0].starts_with("state.json.bad-"));
    }

    #[test]
    fn the_same_state_is_written_once() {
        let dir = folder("once");
        let file = dir.join("state.json");
        let mut store = Store::at(Some(file.clone()));
        let state = State::default();
        store.save(&state);
        std::fs::write(&file, "changed outside").unwrap();
        store.save(&state);
        assert_eq!(std::fs::read(&file).unwrap(), b"changed outside");
        store.save(&State {
            sounds: false,
            ..state
        });
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains(r#""sounds": false"#)
        );
    }

    /// The app's sessions are kept with its id: it has to stay the same
    /// from one launch to the next.
    #[test]
    fn the_apps_id_is_made_once_and_kept() {
        let dir = folder("app-id");
        let file = dir.join("state.json");
        std::fs::write(&file, r#"{"workspaces":[],"active":0,"recent":[]}"#).unwrap();
        let mut store = Store::at(Some(file.clone()));
        let (state, _) = store.load();
        assert!(!state.app.is_empty());
        store.save(&state);
        let (again, _) = Store::at(Some(file)).load();
        assert_eq!(again.app, state.app);
        assert_ne!(State::default().app, state.app);
    }
}
