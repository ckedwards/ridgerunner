//! The app's keyboard shortcuts, in one table: each one's id, its name, where
//! it applies and its default keys, with macOS's own where they differ.
//! Every handler finds its keys here rather than matching keys of its own,
//! so Settings can show them and change them.
//!
//! What Settings changes is kept as overrides over the defaults, by id. The
//! text editor's and text fields' own editing keys (copy, paste, undo and the
//! like), and a dialog's Enter, Esc and arrows, aren't shortcuts and aren't
//! here.

use gpui::{Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Where a shortcut applies. An everywhere shortcut is caught before any
/// other, so it shares its keys with every place; the others are where the
/// keys go, one at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Place {
    Everywhere,
    Terminal,
    /// A page tab, and a file tab, whatever it shows: for find, which works
    /// alike in both.
    PageAndFile,
    Page,
    File,
    FileList,
    Waxwing,
}

impl Place {
    pub const ALL: [Place; 7] = [
        Place::Everywhere,
        Place::Terminal,
        Place::PageAndFile,
        Place::Page,
        Place::File,
        Place::FileList,
        Place::Waxwing,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Place::Everywhere => "Everywhere",
            Place::Terminal => "In a terminal",
            Place::PageAndFile => "In a page or a file",
            Place::Page => "In a page",
            Place::File => "In a file",
            Place::FileList => "In the list of files",
            Place::Waxwing => "In Waxwing",
        }
    }

    /// The keys of one can be caught before the other's, or in its stead.
    fn overlaps(self, other: Place) -> bool {
        self == other
            || self == Place::Everywhere
            || other == Place::Everywhere
            || self.within(other)
            || other.within(self)
    }

    /// Its keys go to `place` too: a page's and a file's to each.
    fn within(self, place: Place) -> bool {
        self == Place::PageAndFile && matches!(place, Place::Page | Place::File)
    }

    /// A terminal sees keys pressed here, unless a shortcut takes them.
    fn reaches_terminal(self) -> bool {
        matches!(self, Place::Everywhere | Place::Terminal)
    }
}

/// A shortcut, as the handlers know it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Id {
    Settings,
    AddWorkspace,
    NextNeedingYou,
    NewRun,
    NextRun,
    PreviousRun,
    ShowRuns,
    ShowBench,
    ShowFiles,
    ShowChanges,
    ShowPullRequest,
    NextWorkspace,
    PreviousWorkspace,
    NewShell,
    NewPage,
    NewScratchpad,
    CloseTab,
    NextTab,
    PreviousTab,
    MoveTabLeft,
    MoveTabRight,
    ToggleAgent,
    ToggleCommands,
    Copy,
    Paste,
    Find,
    FindNext,
    FindPrevious,
    FindAndReplace,
    EditAddress,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    PictureZoomIn,
    PictureZoomOut,
    PictureFit,
    Back,
    Forward,
    Reload,
    ReloadWithoutCache,
    ViewSource,
    Save,
    SaveAs,
    ReplaceNext,
    ReplaceAll,
    PreviousFile,
    NextFile,
    Unstaged,
    Uncommitted,
    Branch,
    Refresh,
    CancelTurn,
}

/// One row of the table.
pub struct Shortcut {
    pub id: Id,
    /// What the state file keeps it by.
    pub key: &'static str,
    pub name: &'static str,
    pub place: Place,
    /// In GPUI's spelling, such as `ctrl-shift-t`.
    keys: &'static [&'static str],
    /// macOS's own, where they differ.
    mac: Option<&'static [&'static str]>,
}

const fn row(
    id: Id,
    key: &'static str,
    name: &'static str,
    place: Place,
    keys: &'static [&'static str],
) -> Shortcut {
    Shortcut {
        id,
        key,
        name,
        place,
        keys,
        mac: None,
    }
}

use Place::*;

/// Every shortcut, in the order Settings lists them, by place.
pub const TABLE: &[Shortcut] = &[
    row(
        Id::NextNeedingYou,
        "next-needing-you",
        "Next run that needs you",
        Everywhere,
        &["ctrl-shift-j"],
    ),
    row(
        Id::NewRun,
        "new-run",
        "New run",
        Everywhere,
        &["ctrl-shift-n"],
    ),
    row(
        Id::NextRun,
        "next-run",
        "Next run",
        Everywhere,
        &["ctrl-shift-pagedown"],
    ),
    row(
        Id::PreviousRun,
        "previous-run",
        "Previous run",
        Everywhere,
        &["ctrl-shift-pageup"],
    ),
    row(
        Id::ShowRuns,
        "show-runs",
        "Show the lookout's Runs",
        Everywhere,
        &["ctrl-5"],
    ),
    row(
        Id::ShowBench,
        "show-bench",
        "Show Bench",
        Everywhere,
        &["ctrl-1"],
    ),
    row(
        Id::ShowFiles,
        "show-files",
        "Show Files",
        Everywhere,
        &["ctrl-2"],
    ),
    row(
        Id::ShowChanges,
        "show-changes",
        "Show Changes",
        Everywhere,
        &["ctrl-3"],
    ),
    row(
        Id::ShowPullRequest,
        "show-pull-request",
        "Show the pull request",
        Everywhere,
        &["ctrl-4"],
    ),
    row(
        Id::NewShell,
        "new-shell",
        "New shell",
        Everywhere,
        &["ctrl-shift-t"],
    ),
    row(
        Id::NewPage,
        "new-page",
        "New page",
        Everywhere,
        &["ctrl-shift-b"],
    ),
    row(
        Id::NewScratchpad,
        "new-scratchpad",
        "New scratchpad",
        Everywhere,
        &["ctrl-shift-e"],
    ),
    row(
        Id::CloseTab,
        "close-tab",
        "Close the tab",
        Everywhere,
        &["ctrl-shift-w"],
    ),
    row(
        Id::NextTab,
        "next-tab",
        "Next tab",
        Everywhere,
        &["ctrl-tab"],
    ),
    row(
        Id::PreviousTab,
        "previous-tab",
        "Previous tab",
        Everywhere,
        &["ctrl-shift-tab"],
    ),
    row(
        Id::MoveTabLeft,
        "move-tab-left",
        "Move the tab left",
        Everywhere,
        &["ctrl-alt-pageup"],
    ),
    row(
        Id::MoveTabRight,
        "move-tab-right",
        "Move the tab right",
        Everywhere,
        &["ctrl-alt-pagedown"],
    ),
    row(
        Id::ToggleAgent,
        "toggle-agent",
        "Show or hide the agent",
        Everywhere,
        &["ctrl-shift-a"],
    ),
    row(
        Id::ToggleCommands,
        "toggle-commands",
        "Show or hide the commands",
        Everywhere,
        &["ctrl-shift-k"],
    ),
    row(
        Id::NextWorkspace,
        "next-workspace",
        "Next workspace",
        Everywhere,
        &["ctrl-pagedown"],
    ),
    row(
        Id::PreviousWorkspace,
        "previous-workspace",
        "Previous workspace",
        Everywhere,
        &["ctrl-pageup"],
    ),
    row(
        Id::AddWorkspace,
        "add-workspace",
        "Add a workspace",
        Everywhere,
        &["ctrl-shift-o"],
    ),
    row(
        Id::Settings,
        "settings",
        "Settings",
        Everywhere,
        &["ctrl-,"],
    ),
    row(Id::Copy, "copy", "Copy", Terminal, &["ctrl-shift-c"]),
    row(Id::Paste, "paste", "Paste", Terminal, &["ctrl-shift-v"]),
    // Find, alike in a page, rendered markdown and the source: the
    // browsers' keys, Ladybird's among them, without F3, to keep keys free.
    Shortcut {
        mac: Some(&["cmd-f"]),
        ..row(Id::Find, "find", "Find", PageAndFile, &["ctrl-f"])
    },
    Shortcut {
        mac: Some(&["cmd-g"]),
        ..row(
            Id::FindNext,
            "find-next",
            "Find next",
            PageAndFile,
            &["ctrl-g"],
        )
    },
    Shortcut {
        mac: Some(&["cmd-shift-g"]),
        ..row(
            Id::FindPrevious,
            "find-previous",
            "Find previous",
            PageAndFile,
            &["ctrl-shift-g"],
        )
    },
    row(
        Id::EditAddress,
        "edit-address",
        "Edit the address",
        Page,
        &["ctrl-l"],
    ),
    row(Id::Back, "back", "Back", Page, &["alt-left"]),
    row(Id::Forward, "forward", "Forward", Page, &["alt-right"]),
    row(Id::Reload, "reload", "Reload", Page, &["f5"]),
    row(
        Id::ReloadWithoutCache,
        "reload-without-cache",
        "Reload without the cache",
        Page,
        &["ctrl-shift-r", "shift-f5"],
    ),
    Shortcut {
        mac: Some(&["cmd-alt-u"]),
        ..row(
            Id::ViewSource,
            "view-source",
            "View page source",
            Page,
            &["ctrl-u"],
        )
    },
    row(
        Id::ZoomIn,
        "zoom-in",
        "Zoom in",
        Page,
        &["ctrl-=", "ctrl-+"],
    ),
    row(Id::ZoomOut, "zoom-out", "Zoom out", Page, &["ctrl--"]),
    row(
        Id::ZoomReset,
        "zoom-reset",
        "Reset the zoom",
        Page,
        &["ctrl-0"],
    ),
    Shortcut {
        mac: Some(&["cmd-s"]),
        ..row(Id::Save, "save", "Save", File, &["ctrl-s"])
    },
    Shortcut {
        mac: Some(&["cmd-shift-s"]),
        ..row(Id::SaveAs, "save-as", "Save as", File, &["ctrl-shift-s"])
    },
    Shortcut {
        mac: Some(&["cmd-alt-f"]),
        ..row(
            Id::FindAndReplace,
            "find-and-replace",
            "Find and replace",
            File,
            &["ctrl-h"],
        )
    },
    row(
        Id::ReplaceNext,
        "replace-next",
        "Replace the next match",
        File,
        &["ctrl-shift-enter"],
    ),
    row(
        Id::ReplaceAll,
        "replace-all",
        "Replace every match",
        File,
        &["ctrl-alt-enter"],
    ),
    row(
        Id::PictureZoomIn,
        "image-zoom-in",
        "Zoom in on an image",
        File,
        &["ctrl-=", "ctrl-+"],
    ),
    row(
        Id::PictureZoomOut,
        "image-zoom-out",
        "Zoom out of an image",
        File,
        &["ctrl--"],
    ),
    row(
        Id::PictureFit,
        "image-fit",
        "Fit an image",
        File,
        &["ctrl-0"],
    ),
    row(
        Id::PreviousFile,
        "previous-file",
        "Previous file",
        FileList,
        &["up", "k"],
    ),
    row(
        Id::NextFile,
        "next-file",
        "Next file",
        FileList,
        &["down", "j"],
    ),
    row(
        Id::Unstaged,
        "unstaged",
        "Unstaged changes",
        FileList,
        &["1"],
    ),
    row(
        Id::Uncommitted,
        "uncommitted",
        "Uncommitted changes",
        FileList,
        &["2"],
    ),
    row(
        Id::Branch,
        "branch",
        "The branch's changes",
        FileList,
        &["3"],
    ),
    row(Id::Refresh, "refresh", "Look again", FileList, &["f5"]),
    // As in Claude Code: no terminal reads the keys here.
    row(
        Id::CancelTurn,
        "cancel-turn",
        "Cancel the turn",
        Waxwing,
        &["escape"],
    ),
];

/// The table's row for `id`.
pub fn shortcut(id: Id) -> &'static Shortcut {
    TABLE
        .iter()
        .find(|s| s.id == id)
        .expect("every id has a row")
}

/// A key and the modifiers held with it.
#[derive(Clone, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Cmd on macOS, Super elsewhere.
    pub platform: bool,
    /// As GPUI names it: `t`, `pagedown`, `=`.
    pub key: String,
}

impl Combo {
    /// Shift counts only with letters and named keys: with `=` or `1` it
    /// picks which character the key makes, and layouts differ in whether
    /// they report the character or the key with Shift.
    fn normal(mut self) -> Self {
        if self.key.chars().count() == 1 {
            let c = self.key.chars().next().unwrap_or_default();
            if c.is_ascii_uppercase() {
                self.key = c.to_ascii_lowercase().to_string();
                self.shift = true;
            } else if !c.is_alphabetic() {
                self.shift = false;
            }
        }
        self
    }

    /// One in GPUI's spelling, such as `ctrl-shift-t` or `ctrl--`.
    pub fn parse(source: &str) -> Option<Combo> {
        let (mods, key) = if source == "-" {
            ("", "-")
        } else if let Some(mods) = source.strip_suffix("--") {
            (mods, "-")
        } else {
            match source.rsplit_once('-') {
                Some((mods, key)) => (mods, key),
                None => ("", source),
            }
        };
        if key.is_empty() {
            return None;
        }
        let mut combo = Combo {
            ctrl: false,
            alt: false,
            shift: false,
            platform: false,
            key: key.to_ascii_lowercase(),
        };
        if key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase() {
            combo.shift = true;
        }
        for m in mods.split('-').filter(|m| !m.is_empty()) {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" => combo.ctrl = true,
                "alt" => combo.alt = true,
                "shift" => combo.shift = true,
                "cmd" | "super" | "win" => combo.platform = true,
                _ => return None,
            }
        }
        Some(combo.normal())
    }

    pub fn from_keystroke(k: &Keystroke) -> Combo {
        let m = k.modifiers;
        Combo {
            ctrl: m.control,
            alt: m.alt,
            shift: m.shift,
            platform: m.platform,
            key: k.key.clone(),
        }
        .normal()
    }

    /// A key that's only a modifier, pressed on its way to a combination.
    pub fn is_modifier(&self) -> bool {
        matches!(
            self.key.as_str(),
            "shift" | "control" | "alt" | "platform" | "function"
        )
    }

    /// GPUI's spelling, which [`Combo::parse`] reads.
    pub fn spelling(&self) -> String {
        let mut s = String::new();
        for (on, name) in [
            (self.ctrl, "ctrl-"),
            (self.alt, "alt-"),
            (self.shift, "shift-"),
            (self.platform, "cmd-"),
        ] {
            if on {
                s.push_str(name);
            }
        }
        s.push_str(&self.key);
        s
    }

    /// As the design writes keys: `Ctrl+Shift+T`, `Alt+←`, `Cmd+S`.
    pub fn label(&self) -> String {
        let platform = if cfg!(target_os = "macos") {
            "Cmd+"
        } else {
            "Super+"
        };
        let mut s = String::new();
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.platform, platform),
        ] {
            if on {
                s.push_str(name);
            }
        }
        let key = match self.key.as_str() {
            "left" => "←".into(),
            "right" => "→".into(),
            "up" => "↑".into(),
            "down" => "↓".into(),
            "pageup" => "PageUp".into(),
            "pagedown" => "PageDown".into(),
            "escape" => "Esc".into(),
            "backspace" => "Backspace".into(),
            k if k.len() > 1 && k.starts_with('f') && k[1..].parse::<u8>().is_ok() => {
                k.to_ascii_uppercase()
            }
            k => {
                let mut chars = k.chars();
                match chars.next() {
                    Some(c) => c.to_uppercase().chain(chars).collect(),
                    None => String::new(),
                }
            }
        };
        s.push_str(&key);
        s
    }

    /// A key that programs in a terminal commonly read, which a shortcut
    /// would take from them: typing, Ctrl with a letter (Ctrl+C, Ctrl+D,
    /// Ctrl+R, Ctrl+W…) or a few marks, and Alt with a letter, unshifted.
    pub fn terminal_reads(&self) -> bool {
        if self.platform {
            return false;
        }
        let letter = self.key.len() == 1 && self.key.as_bytes()[0].is_ascii_lowercase();
        let mark = matches!(self.key.as_str(), "[" | "]" | "\\" | "/" | "space" | "_");
        match (self.ctrl, self.alt) {
            (false, false) => true,
            (true, false) => !self.shift && (letter || mark),
            (false, true) => !self.shift && letter,
            (true, true) => false,
        }
    }
}

/// The table's keys, with the overrides chosen in Settings over them: a
/// global, for every handler.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Keys {
    overrides: BTreeMap<Id, Vec<Combo>>,
}

impl Global for Keys {}

/// What one shortcut's new keys would do to the others.
#[derive(Clone, PartialEq, Debug)]
pub struct Taking {
    /// Another shortcut where these keys go has them.
    pub conflict: Option<Id>,
    /// A program in a terminal would no longer get them.
    pub terminal: bool,
}

impl Keys {
    /// From what the state file kept; ids it doesn't know and keys that
    /// don't read are dropped.
    pub fn from_saved(saved: &BTreeMap<String, Vec<String>>) -> Keys {
        let mut keys = Keys::default();
        for (key, combos) in saved {
            let Some(s) = TABLE.iter().find(|s| s.key == key) else {
                continue;
            };
            let combos: Vec<Combo> = combos.iter().filter_map(|c| Combo::parse(c)).collect();
            if !combos.is_empty() {
                keys.set(s.id, combos);
            }
        }
        keys
    }

    /// What the state file keeps: only the shortcuts changed.
    pub fn saved(&self) -> BTreeMap<String, Vec<String>> {
        (self.overrides.iter())
            .map(|(id, combos)| {
                let spelled = combos.iter().map(Combo::spelling).collect();
                (shortcut(*id).key.to_string(), spelled)
            })
            .collect()
    }

    /// The table's keys for `id`, on this system.
    pub fn defaults(id: Id) -> Vec<Combo> {
        let s = shortcut(id);
        let keys = match s.mac {
            Some(mac) if cfg!(target_os = "macos") => mac,
            _ => s.keys,
        };
        keys.iter()
            .map(|k| Combo::parse(k).expect("the table's keys read"))
            .collect()
    }

    /// The keys `id` is on now.
    pub fn of(&self, id: Id) -> Vec<Combo> {
        self.overrides
            .get(&id)
            .cloned()
            .unwrap_or_else(|| Keys::defaults(id))
    }

    /// The first of them, as a menu or a tooltip shows it.
    pub fn label(&self, id: Id) -> String {
        self.of(id).first().map(Combo::label).unwrap_or_default()
    }

    /// All of them, as Settings shows them.
    pub fn labels(&self, id: Id) -> String {
        let labels: Vec<String> = self.of(id).iter().map(Combo::label).collect();
        labels.join(" or ")
    }

    pub fn changed(&self, id: Id) -> bool {
        self.overrides.contains_key(&id)
    }

    pub fn any_changed(&self) -> bool {
        !self.overrides.is_empty()
    }

    /// Whether the keys pressed are `id`'s.
    pub fn is(&self, id: Id, k: &Keystroke) -> bool {
        let pressed = Combo::from_keystroke(k);
        self.of(id).contains(&pressed)
    }

    /// The shortcut of `place` whose keys were pressed.
    pub fn find(&self, place: Place, k: &Keystroke) -> Option<Id> {
        let pressed = Combo::from_keystroke(k);
        (TABLE.iter())
            .filter(|s| s.place == place || s.place.within(place))
            .find(|s| self.of(s.id).contains(&pressed))
            .map(|s| s.id)
    }

    /// What giving `id` the keys `combo` would do.
    pub fn taking(&self, id: Id, combo: &Combo) -> Taking {
        let place = shortcut(id).place;
        let conflict = (TABLE.iter())
            .filter(|s| s.id != id && s.place.overlaps(place))
            .find(|s| self.of(s.id).contains(combo))
            .map(|s| s.id);
        Taking {
            conflict,
            terminal: place.reaches_terminal() && combo.terminal_reads(),
        }
    }

    /// Puts `id` on `combos`, kept only if they aren't its defaults.
    pub fn set(&mut self, id: Id, combos: Vec<Combo>) {
        if combos == Keys::defaults(id) {
            self.overrides.remove(&id);
        } else {
            self.overrides.insert(id, combos);
        }
    }

    /// Puts `id` on `combo`, and gives the shortcut that had it `id`'s
    /// keys before.
    pub fn swap(&mut self, id: Id, combo: Combo, other: Id) {
        let old = self.of(id);
        self.set(other, old);
        self.set(id, vec![combo]);
    }

    pub fn reset(&mut self, id: Id) {
        self.overrides.remove(&id);
    }

    pub fn reset_all(&mut self) {
        self.overrides.clear();
    }
}

/// Puts the app on `keys`: the global every handler reads, the terminal's
/// copy and paste, and the file view's bindings, which have to beat the
/// editor's own.
pub fn apply(keys: Keys, cx: &mut App) {
    let terminal = keys.clone();
    cx.set_global(term::ClipboardKeys(Rc::new(move |k| {
        if terminal.is(Id::Copy, k) {
            Some(term::Clipboard::Copy)
        } else if terminal.is(Id::Paste, k) {
            Some(term::Clipboard::Paste)
        } else {
            None
        }
    })));
    bind_file_keys(&keys, cx);
    cx.set_global(keys);
}

/// Save, Save as, find and the find bar's replace buttons, as GPUI
/// bindings in a file view: a binding runs before the editor's key
/// handling, which would otherwise take them. The last ones made are taken
/// out first, keeping the rest of the keymap as it was.
fn bind_file_keys(keys: &Keys, cx: &mut App) {
    use crate::file::{Find, FindAndReplace, FindNext, FindPrevious, Save, SaveAs};
    use gpui_kit::component::input::{Replace, ReplaceAll, ReplaceNext, Search};
    let actions: [(Id, Box<dyn Action>); 8] = [
        (Id::Save, Box::new(Save)),
        (Id::SaveAs, Box::new(SaveAs)),
        (Id::Find, Box::new(Find)),
        (Id::FindNext, Box::new(FindNext)),
        (Id::FindPrevious, Box::new(FindPrevious)),
        (Id::FindAndReplace, Box::new(FindAndReplace)),
        (Id::ReplaceNext, Box::new(ReplaceNext)),
        (Id::ReplaceAll, Box::new(ReplaceAll)),
    ];
    // The editor's own keys for its find bar give way to Find's and Find
    // and replace's, which the file view passes on to it.
    let editors: [Box<dyn Action>; 2] = [Box::new(Search), Box::new(Replace)];
    let ours = |b: &KeyBinding| {
        (actions.iter().map(|(_, a)| a).chain(&editors)).any(|a| a.partial_eq(b.action()))
    };
    let kept: Vec<KeyBinding> = {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap.bindings().filter(|b| !ours(b)).cloned().collect()
    };
    let context: Option<Rc<KeyBindingContextPredicate>> =
        KeyBindingContextPredicate::parse("FileView")
            .ok()
            .map(Rc::new);
    let mut bindings = Vec::new();
    for (id, action) in &actions {
        for combo in keys.of(*id) {
            let spelled = combo.spelling();
            match KeyBinding::load(
                &spelled,
                action.boxed_clone(),
                context.clone(),
                false,
                None,
                cx,
            ) {
                Ok(binding) => bindings.push(binding),
                Err(e) => eprintln!("ridgerunner: can't bind {spelled}: {e:?}"),
            }
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(kept.into_iter().chain(bindings));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(s: &str) -> Combo {
        Combo::parse(s).unwrap()
    }

    fn stroke(s: &str) -> Keystroke {
        Keystroke::parse(Box::leak(s.to_string().into_boxed_str())).unwrap()
    }

    #[test]
    fn every_row_reads_and_has_its_own_id_and_key() {
        for (i, s) in TABLE.iter().enumerate() {
            assert!(!Keys::defaults(s.id).is_empty(), "{}", s.key);
            if let Some(mac) = s.mac {
                assert!(mac.iter().all(|k| Combo::parse(k).is_some()), "{}", s.key);
            }
            for other in &TABLE[i + 1..] {
                assert_ne!(s.id, other.id);
                assert_ne!(s.key, other.key);
            }
        }
    }

    #[test]
    fn no_two_defaults_share_keys_where_they_meet() {
        let keys = Keys::default();
        for s in TABLE {
            for c in Keys::defaults(s.id) {
                assert_eq!(keys.taking(s.id, &c).conflict, None, "{}: {c:?}", s.key);
            }
        }
    }

    #[test]
    fn keys_read_and_spell_back() {
        for s in [
            "ctrl-shift-t",
            "ctrl--",
            "ctrl-=",
            "alt-left",
            "f5",
            "-",
            "cmd-s",
        ] {
            assert_eq!(combo(s).spelling(), s);
        }
        assert_eq!(combo("ctrl-T"), combo("ctrl-shift-t"));
        assert_eq!(combo("super-s"), combo("cmd-s"));
        assert_eq!(Combo::parse("hyper-s"), None);
        assert_eq!(Combo::parse("ctrl-"), None);
    }

    #[test]
    fn labels_are_as_the_design_writes_them() {
        assert_eq!(combo("ctrl-shift-pagedown").label(), "Ctrl+Shift+PageDown");
        assert_eq!(combo("alt-left").label(), "Alt+←");
        assert_eq!(combo("ctrl--").label(), "Ctrl+-");
        assert_eq!(combo("shift-f5").label(), "Shift+F5");
        assert_eq!(combo("ctrl-shift-tab").label(), "Ctrl+Shift+Tab");
        assert_eq!(Keys::default().labels(Id::ZoomIn), "Ctrl+= or Ctrl++");
    }

    #[test]
    fn a_key_press_finds_its_shortcut_in_its_place() {
        let keys = Keys::default();
        let found = |place, s: &str| keys.find(place, &stroke(s));
        assert_eq!(found(Everywhere, "ctrl-shift-t"), Some(Id::NewShell));
        assert_eq!(found(Everywhere, "ctrl-shift-pagedown"), Some(Id::NextRun));
        assert_eq!(found(Everywhere, "ctrl-pagedown"), Some(Id::NextWorkspace));
        assert_eq!(found(Everywhere, "ctrl-t"), None);
        assert_eq!(found(Everywhere, "ctrl-alt-shift-t"), None);
        assert_eq!(found(Page, "f5"), Some(Id::Reload));
        assert_eq!(found(Page, "shift-f5"), Some(Id::ReloadWithoutCache));
        // A terminal program's own, outside a page.
        let source = Keys::defaults(Id::ViewSource)[0].spelling();
        assert_eq!(found(Page, &source), Some(Id::ViewSource));
        assert_eq!(found(Terminal, &source), None);
        assert_eq!(found(FileList, "f5"), Some(Id::Refresh));
        assert_eq!(found(Waxwing, "escape"), Some(Id::CancelTurn));
        assert_eq!(found(FileList, "k"), Some(Id::PreviousFile));
        // Find, one set of keys for a page and a file alike.
        assert_eq!(found(Page, "ctrl-f"), Some(Id::Find));
        assert_eq!(found(File, "ctrl-f"), Some(Id::Find));
        assert_eq!(found(Page, "ctrl-g"), Some(Id::FindNext));
        assert_eq!(found(File, "ctrl-g"), Some(Id::FindNext));
        assert_eq!(found(Page, "ctrl-shift-g"), Some(Id::FindPrevious));
        assert_eq!(found(File, "ctrl-shift-g"), Some(Id::FindPrevious));
        assert_eq!(found(File, "ctrl-h"), Some(Id::FindAndReplace));
        assert_eq!(found(Page, "ctrl-h"), None);
        assert_eq!(found(Terminal, "ctrl-f"), None);
        assert_eq!(found(Terminal, "ctrl-shift-c"), Some(Id::Copy));
        // The character, with or without the Shift that made it.
        assert_eq!(found(Page, "ctrl-shift-="), Some(Id::ZoomIn));
        assert_eq!(found(Page, "ctrl-+"), Some(Id::ZoomIn));
        assert_eq!(found(Page, "ctrl-shift-+"), Some(Id::ZoomIn));
    }

    #[test]
    fn an_override_replaces_the_defaults() {
        let mut keys = Keys::default();
        keys.set(Id::NewShell, vec![combo("ctrl-alt-t")]);
        assert!(keys.changed(Id::NewShell));
        assert_eq!(
            keys.find(Everywhere, &stroke("ctrl-alt-t")),
            Some(Id::NewShell)
        );
        assert_eq!(keys.find(Everywhere, &stroke("ctrl-shift-t")), None);
        assert_eq!(keys.label(Id::NewShell), "Ctrl+Alt+T");
        // Set back to its defaults, it's no longer an override.
        keys.set(Id::NewShell, Keys::defaults(Id::NewShell));
        assert!(!keys.changed(Id::NewShell));
        keys.set(Id::NewShell, vec![combo("ctrl-alt-t")]);
        keys.set(Id::Find, vec![combo("ctrl-shift-f")]);
        keys.reset(Id::NewShell);
        assert_eq!(keys.of(Id::NewShell), Keys::defaults(Id::NewShell));
        assert!(keys.any_changed());
        keys.reset_all();
        assert_eq!(keys, Keys::default());
    }

    #[test]
    fn keys_another_shortcut_has_where_they_meet_conflict() {
        let keys = Keys::default();
        // The same place.
        let taking = keys.taking(Id::NewShell, &combo("ctrl-shift-b"));
        assert_eq!(taking.conflict, Some(Id::NewPage));
        // An everywhere shortcut is caught before a page's.
        let taking = keys.taking(Id::Find, &combo("ctrl-shift-t"));
        assert_eq!(taking.conflict, Some(Id::NewShell));
        let taking = keys.taking(Id::NewShell, &combo("ctrl-l"));
        assert_eq!(taking.conflict, Some(Id::EditAddress));
        // A page and the files never have the keys at once.
        assert_eq!(keys.taking(Id::Refresh, &combo("ctrl-l")).conflict, None);
        // Its own keys aren't a conflict.
        assert_eq!(
            keys.taking(Id::NewShell, &combo("ctrl-shift-t")).conflict,
            None
        );
        // Find's keys are a page's and a file's both.
        let keys = Keys::default();
        assert_eq!(
            keys.taking(Id::Find, &combo("ctrl-l")).conflict,
            Some(Id::EditAddress)
        );
        assert_eq!(
            keys.taking(Id::Find, &combo("ctrl-s")).conflict,
            Some(Id::Save)
        );
        assert_eq!(
            keys.taking(Id::Save, &combo("ctrl-g")).conflict,
            Some(Id::FindNext)
        );
    }

    #[test]
    fn a_swap_gives_the_other_the_old_keys() {
        let mut keys = Keys::default();
        keys.swap(Id::NewShell, combo("ctrl-shift-b"), Id::NewPage);
        assert_eq!(
            keys.find(Everywhere, &stroke("ctrl-shift-b")),
            Some(Id::NewShell)
        );
        assert_eq!(
            keys.find(Everywhere, &stroke("ctrl-shift-t")),
            Some(Id::NewPage)
        );
        assert_eq!(
            keys.taking(Id::NewShell, &combo("ctrl-shift-b")).conflict,
            None
        );
    }

    #[test]
    fn keys_a_terminal_program_reads_are_warned_of() {
        let keys = Keys::default();
        let warned = |id, s: &str| keys.taking(id, &combo(s)).terminal;
        for s in [
            "ctrl-c", "ctrl-d", "ctrl-r", "ctrl-w", "ctrl-[", "alt-b", "x", "shift-x", "enter",
        ] {
            assert!(warned(Id::NewShell, s), "{s}");
        }
        for s in [
            "ctrl-shift-c",
            "ctrl-alt-t",
            "cmd-t",
            "ctrl-pagedown",
            "ctrl-f5",
        ] {
            assert!(!warned(Id::NewShell, s), "{s}");
        }
        assert!(warned(Id::Copy, "ctrl-c"));
        // A page or a file has the keys before a terminal could.
        assert!(!warned(Id::Find, "ctrl-r"));
        assert!(!warned(Id::Save, "ctrl-d"));
    }

    #[test]
    fn saved_overrides_come_back() {
        let mut keys = Keys::default();
        keys.set(Id::NextRun, vec![combo("ctrl-alt-pagedown")]);
        keys.set(Id::ZoomOut, vec![combo("ctrl--"), combo("ctrl-_")]);
        let saved = keys.saved();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved["next-run"], ["ctrl-alt-pagedown"]);
        let json = serde_json::to_string(&saved).unwrap();
        let back: BTreeMap<String, Vec<String>> = serde_json::from_str(&json).unwrap();
        assert_eq!(Keys::from_saved(&back), keys);
        // An id or keys no longer known are dropped.
        let old: BTreeMap<String, Vec<String>> =
            serde_json::from_str(r#"{"gone":["ctrl-g"],"reload":["hyper-r"]}"#).unwrap();
        assert_eq!(Keys::from_saved(&old), Keys::default());
    }

    /// Save's binding follows its keys, once however often they change,
    /// and the rest of the keymap stays as it was.
    #[gpui::test]
    fn the_file_bindings_follow_the_keys(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            apply(Keys::default(), cx);
            let count = || cx.key_bindings().borrow().bindings().len();
            let before = count();
            let saves = |cx: &App| -> Vec<KeyBinding> {
                let keymap = cx.key_bindings();
                let keymap = keymap.borrow();
                (keymap.bindings())
                    .filter(|b| b.action().partial_eq(&crate::file::Save))
                    .cloned()
                    .collect()
            };
            let mut keys = Keys::default();
            keys.set(Id::Save, vec![combo("ctrl-alt-s")]);
            apply(keys.clone(), cx);
            apply(keys, cx);
            let bound = saves(cx);
            assert_eq!(bound.len(), 1);
            assert_eq!(
                bound[0].match_keystrokes(&[stroke("ctrl-alt-s")]),
                Some(false)
            );
            assert_eq!(bound[0].match_keystrokes(&[stroke("ctrl-s")]), None);
            assert_eq!(cx.key_bindings().borrow().bindings().len(), before);
            assert!(cx.global::<Keys>().changed(Id::Save));
        });
    }
}
