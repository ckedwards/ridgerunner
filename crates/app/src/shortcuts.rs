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
    Page,
    File,
    FilesTab,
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
    NextWorkspace,
    PreviousWorkspace,
    NewShell,
    NewPage,
    CloseTab,
    NextTab,
    PreviousTab,
    MoveTabLeft,
    MoveTabRight,
    ToggleAgent,
    Copy,
    Paste,
    Find,
    EditAddress,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Back,
    Forward,
    Reload,
    ReloadWithoutCache,
    Save,
    ReplaceNext,
    ReplaceAll,
    PreviousFile,
    NextFile,
    Unstaged,
    Uncommitted,
    Branch,
    ChangedOnly,
    Refresh,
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
    row(Id::Find, "find-in-page", "Find in page", Page, &["ctrl-f"]),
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
        Id::PreviousFile,
        "previous-file",
        "Previous file",
        FilesTab,
        &["up", "k"],
    ),
    row(
        Id::NextFile,
        "next-file",
        "Next file",
        FilesTab,
        &["down", "j"],
    ),
    row(
        Id::Unstaged,
        "unstaged",
        "Unstaged changes",
        FilesTab,
        &["1"],
    ),
    row(
        Id::Uncommitted,
        "uncommitted",
        "Uncommitted changes",
        FilesTab,
        &["2"],
    ),
    row(
        Id::Branch,
        "branch",
        "The branch's changes",
        FilesTab,
        &["3"],
    ),
    row(
        Id::ChangedOnly,
        "changed-only",
        "Changes or all files",
        FilesTab,
        &["c"],
    ),
    row(Id::Refresh, "refresh", "Look again", FilesTab, &["f5"]),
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
}

/// The table's keys, with the overrides chosen in Settings over them: a
/// global, for every handler.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Keys {
    overrides: BTreeMap<Id, Vec<Combo>>,
}

impl Global for Keys {}

impl Keys {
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

    /// Whether the keys pressed are `id`'s.
    pub fn is(&self, id: Id, k: &Keystroke) -> bool {
        let pressed = Combo::from_keystroke(k);
        self.of(id).contains(&pressed)
    }

    /// The shortcut of `place` whose keys were pressed.
    pub fn find(&self, place: Place, k: &Keystroke) -> Option<Id> {
        let pressed = Combo::from_keystroke(k);
        (TABLE.iter())
            .filter(|s| s.place == place)
            .find(|s| self.of(s.id).contains(&pressed))
            .map(|s| s.id)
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

/// Save and the find bar's replace buttons, which have no keys of their own,
/// as GPUI bindings in a file view: a binding runs before the editor's key
/// handling, which would otherwise take them. The last ones made are taken
/// out first, keeping the rest of the keymap as it was.
fn bind_file_keys(keys: &Keys, cx: &mut App) {
    use crate::file::Save;
    use gpui_kit::component::input::{ReplaceAll, ReplaceNext};
    let actions: [(Id, Box<dyn Action>); 3] = [
        (Id::Save, Box::new(Save)),
        (Id::ReplaceNext, Box::new(ReplaceNext)),
        (Id::ReplaceAll, Box::new(ReplaceAll)),
    ];
    let ours = |b: &KeyBinding| actions.iter().any(|(_, a)| a.partial_eq(b.action()));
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
        assert_eq!(found(FilesTab, "f5"), Some(Id::Refresh));
        assert_eq!(found(FilesTab, "k"), Some(Id::PreviousFile));
        assert_eq!(found(Terminal, "ctrl-shift-c"), Some(Id::Copy));
        // The character, with or without the Shift that made it.
        assert_eq!(found(Page, "ctrl-shift-="), Some(Id::ZoomIn));
        assert_eq!(found(Page, "ctrl-+"), Some(Id::ZoomIn));
        assert_eq!(found(Page, "ctrl-shift-+"), Some(Id::ZoomIn));
    }
}
