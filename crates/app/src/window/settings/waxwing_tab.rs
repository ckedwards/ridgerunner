//! Settings' Waxwing tab: Waxwing's config, set here rather than in its file
//! (`~/.config/waxwing/config.toml`, which the `waxwing` command reads too).
//! A change is written at once: a choice when it's picked, a field when Enter
//! is pressed in it or it's left. A key typed here goes into the system
//! keychain, never the file, and the config is pointed at it. A session
//! reads the config as it starts, so after a change one running starts again
//! before its next prompt, keeping its conversation (`Host::waxwing_settings_changed`).

use super::*;
use waxwing_wire::config::{
    Config, DEFAULT_KEY_ENV, KEYCHAIN_ACCOUNT, KEYCHAIN_SERVICE, KeySource, remove_from_keychain,
    store_in_keychain,
};
use waxwing_wire::{Effort, Secret};

/// What's said once a change is saved.
const SAVED: &str = "Saved: each session uses it from its next prompt.";

/// The tab's rows, by number, after the other tabs'.
pub(super) const SOURCE: usize = 11;
pub(super) const KEY: usize = 12;
pub(super) const MODEL: usize = 13;
pub(super) const EFFORT: usize = 14;
pub(super) const COMPACT: usize = 15;
pub(super) const BASE_URL: usize = 16;

/// The rows in order, for the keys.
pub(super) const ROWS: [usize; 6] = [SOURCE, KEY, MODEL, EFFORT, COMPACT, BASE_URL];

/// Where the key comes from, as picked.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Source {
    #[default]
    Keychain,
    Env,
    Command,
}

pub(super) const SOURCES: [Source; 3] = [Source::Keychain, Source::Env, Source::Command];

impl Source {
    fn of(key: &KeySource) -> Source {
        match key {
            KeySource::Keychain { .. } => Source::Keychain,
            KeySource::Env(_) => Source::Env,
            KeySource::Command(_) => Source::Command,
        }
    }
}

/// Which of the tab's fields.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::window) enum Which {
    Key,
    Env,
    Command,
    Model,
    CompactAt,
    BaseUrl,
}

/// The tab's fields, made with the window.
pub(in crate::window) struct Fields {
    key: Entity<InputState>,
    env: Entity<InputState>,
    command: Entity<InputState>,
    model: Entity<InputState>,
    compact_at: Entity<InputState>,
    base_url: Entity<InputState>,
}

impl Fields {
    /// The fields, each saved when Enter is pressed in it or it's left; the
    /// key's only on Enter or Save, as leaving it isn't asking to keep it.
    pub(in crate::window) fn new(window: &mut Window, cx: &mut Context<Root>) -> Fields {
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste your Anthropic API key")
                .masked(true)
        });
        let fields = Fields {
            key,
            env: crate::field::state("", DEFAULT_KEY_ENV, window, cx),
            command: crate::field::state("", "pass show anthropic/api-key", window, cx),
            model: crate::field::state("", "Waxwing's default", window, cx),
            compact_at: crate::field::state("", "The model's own", window, cx),
            base_url: crate::field::state("", "None: Anthropic's API", window, cx),
        };
        for which in [
            Which::Key,
            Which::Env,
            Which::Command,
            Which::Model,
            Which::CompactAt,
            Which::BaseUrl,
        ] {
            cx.subscribe_in(
                fields.get(which),
                window,
                move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } if which == Which::Key => {
                        this.save_waxwing_key(window, cx)
                    }
                    InputEvent::PressEnter { .. } => {
                        this.waxwing_field_done(which, cx);
                        window.focus(&this.focus, cx);
                    }
                    InputEvent::Blur if which != Which::Key => this.waxwing_field_done(which, cx),
                    _ => {}
                },
            )
            .detach();
        }
        fields
    }

    fn get(&self, which: Which) -> &Entity<InputState> {
        match which {
            Which::Key => &self.key,
            Which::Env => &self.env,
            Which::Command => &self.command,
            Which::Model => &self.model,
            Which::CompactAt => &self.compact_at,
            Which::BaseUrl => &self.base_url,
        }
    }

    fn all(&self) -> [&Entity<InputState>; 6] {
        [
            &self.key,
            &self.env,
            &self.command,
            &self.model,
            &self.compact_at,
            &self.base_url,
        ]
    }
}

/// What the tab knows while the dialog is open.
#[derive(Default)]
pub(super) struct WaxwingTab {
    /// The config as read when the tab opened and as written since; None
    /// when it doesn't read, and then nothing is written.
    config: Option<Config>,
    /// Where the key comes from, as picked: the config's source, until
    /// another is picked.
    source: Source,
    /// The keychain entry the key is kept in: the config's when the tab
    /// opened, kept while another source is picked, else the settings' own.
    keychain: (String, String),
    /// Whether the keychain has a key: None until looked.
    saved: Option<bool>,
    /// What was done last, or what went wrong.
    note: Option<Result<String, String>>,
}

/// A change to the config, made once it's checked.
type Change = Box<dyn FnOnce(&mut Config)>;

/// The field's text, trimmed; None when it's empty.
fn typed(field: &Entity<InputState>, cx: &App) -> Option<String> {
    let text = crate::field::value(field, cx).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Checks a typed context size: a whole number of tokens, from 10,000 up.
fn compact_at(text: &str) -> Result<u64, String> {
    let n: u64 = text
        .replace([',', '_'], "")
        .parse()
        .map_err(|_| format!("\"{text}\" isn't a number of tokens, such as 150000."))?;
    if n < 10_000 {
        return Err("Compacting needs at least 10,000 tokens of context.".into());
    }
    Ok(n)
}

/// Checks a typed proxy address.
fn base_url(text: &str) -> Result<String, String> {
    if text.starts_with("https://") || text.starts_with("http://") {
        Ok(text.trim_end_matches('/').to_string())
    } else {
        Err(format!(
            "\"{text}\" isn't a web address: it starts with https://."
        ))
    }
}

/// The keychain entry the config names, or the one the settings keep a key
/// in.
fn keychain_of(config: Option<&Config>) -> (String, String) {
    match config.and_then(|c| c.key.as_ref()) {
        Some(KeySource::Keychain { service, account }) => (service.clone(), account.clone()),
        _ => (KEYCHAIN_SERVICE.into(), KEYCHAIN_ACCOUNT.into()),
    }
}

impl Root {
    /// The tab shown: the config read into the fields, and the keychain
    /// looked in when the key comes from there.
    pub(super) fn open_waxwing_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = Config::load();
        let config = read.as_ref().ok().cloned().unwrap_or_default();
        let key = config.key_source();
        let text = |v: Option<String>| v.unwrap_or_default();
        let values = [
            (Which::Key, String::new()),
            (
                Which::Env,
                // The default is the field's placeholder.
                text(
                    key.env_var()
                        .filter(|v| *v != DEFAULT_KEY_ENV)
                        .map(str::to_string),
                ),
            ),
            (
                Which::Command,
                match &key {
                    KeySource::Command(line) => line.clone(),
                    _ => String::new(),
                },
            ),
            (Which::Model, text(config.model.clone())),
            (
                Which::CompactAt,
                text(config.compact_at.map(|n| n.to_string())),
            ),
            (Which::BaseUrl, text(config.base_url.clone())),
        ];
        for (which, value) in values {
            self.waxwing_fields
                .get(which)
                .update(cx, |s, cx| s.set_value(value, window, cx));
        }
        if let Some(settings) = &mut self.settings {
            settings.waxwing = WaxwingTab {
                source: Source::of(&key),
                note: read.as_ref().err().map(|e| {
                    Err(format!(
                        "Waxwing's config doesn't read, so nothing here is saved until it's fixed \
                         in the file: {e}"
                    ))
                }),
                keychain: keychain_of(read.as_ref().ok()),
                config: read.ok(),
                saved: None,
            };
        }
        self.look_in_keychain(cx);
        cx.notify();
    }

    /// Looks whether the keychain has a key, when it's where the key comes
    /// from: looking may ask to unlock it, which only that should.
    fn look_in_keychain(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        if settings.waxwing.source != Source::Keychain {
            return;
        }
        let (service, account) = settings.waxwing.keychain.clone();
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_spawn(async move {
                    KeySource::Keychain { service, account }.resolve().is_ok()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(settings) = &mut this.settings {
                    settings.waxwing.saved = Some(saved);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The config changed by `change` and written, unless it's the same; the
    /// note says how it went.
    fn write_waxwing(&mut self, change: impl FnOnce(&mut Config), cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        let tab = &mut settings.waxwing;
        let Some(was) = &tab.config else {
            return;
        };
        let mut config = was.clone();
        change(&mut config);
        if &config == was {
            return;
        }
        let Some(path) = Config::path() else {
            tab.note = Some(Err(
                "There's no home folder to keep Waxwing's config in.".into()
            ));
            return;
        };
        match config.save_to(&path) {
            Ok(()) => {
                tab.config = Some(config);
                tab.note = Some(Ok(SAVED.into()));
                self.waxwing_changed(cx);
            }
            Err(e) => tab.note = Some(Err(e)),
        }
        cx.notify();
    }

    /// Each host's sessions told: they read the settings again, and start
    /// again with them before their next prompt.
    fn waxwing_changed(&mut self, cx: &mut Context<Self>) {
        for host in self.hosts.clone() {
            host.update(cx, |host, _| host.waxwing_settings_changed());
        }
    }

    /// A field's value saved, when it's changed and reads.
    fn waxwing_field_done(&mut self, which: Which, cx: &mut Context<Self>) {
        let Some(settings) = &self.settings else {
            return;
        };
        let source = settings.waxwing.source;
        let value = typed(self.waxwing_fields.get(which), cx);
        let checked: Result<Change, String> = match which {
            Which::Key => return,
            Which::Env if source == Source::Env => {
                let var = value.unwrap_or_else(|| DEFAULT_KEY_ENV.into());
                Ok(Box::new(move |c| c.key = Some(KeySource::Env(var))))
            }
            Which::Command if source == Source::Command => match value {
                Some(line) => Ok(Box::new(move |c| c.key = Some(KeySource::Command(line)))),
                None => return,
            },
            Which::Env | Which::Command => return,
            Which::Model => Ok(Box::new(move |c| c.model = value)),
            Which::CompactAt => match value.as_deref().map(compact_at).transpose() {
                Ok(n) => Ok(Box::new(move |c| c.compact_at = n)),
                Err(e) => Err(e),
            },
            Which::BaseUrl => match value.as_deref().map(base_url).transpose() {
                Ok(url) => Ok(Box::new(move |c| c.base_url = url)),
                Err(e) => Err(e),
            },
        };
        match checked {
            Ok(change) => self.write_waxwing(change, cx),
            Err(e) => {
                if let Some(settings) = &mut self.settings {
                    settings.waxwing.note = Some(Err(e));
                }
                cx.notify();
            }
        }
    }

    /// Where the key comes from, picked: written at once, but for a command
    /// not typed yet, which is written once it is.
    pub(super) fn pick_waxwing_source(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        settings.waxwing.source = source;
        let keychain = settings.waxwing.keychain.clone();
        let key = match source {
            Source::Keychain => Some(KeySource::Keychain {
                service: keychain.0,
                account: keychain.1,
            }),
            Source::Env => Some(KeySource::Env(
                typed(&self.waxwing_fields.env, cx).unwrap_or_else(|| DEFAULT_KEY_ENV.into()),
            )),
            Source::Command => typed(&self.waxwing_fields.command, cx).map(KeySource::Command),
        };
        match key {
            Some(key) => self.write_waxwing(move |c| c.key = Some(key), cx),
            None => {
                settings_note(self, Err("Type the command, then press Enter.".into()));
            }
        }
        if source == Source::Keychain {
            self.look_in_keychain(cx);
        }
        cx.notify();
    }

    /// Where a choice of the tab's is, and how many it has, for the arrows.
    pub(super) fn waxwing_choice(&self, setting: usize) -> (usize, usize) {
        let tab = self.settings.as_ref().map(|s| &s.waxwing);
        match setting {
            SOURCE => {
                let source = tab.map_or(Source::Keychain, |t| t.source);
                let at = SOURCES.iter().position(|s| *s == source);
                (at.unwrap_or(0), SOURCES.len())
            }
            _ => {
                let effort = tab.and_then(|t| t.config.as_ref()?.effort);
                let at = Effort::ALL
                    .iter()
                    .position(|e| *e == effort.unwrap_or_default());
                (at.unwrap_or(1), Effort::ALL.len())
            }
        }
    }

    pub(super) fn set_waxwing_effort(&mut self, effort: Effort, cx: &mut Context<Self>) {
        self.write_waxwing(move |c| c.effort = Some(effort), cx);
    }

    /// The key typed kept in the keychain, the field emptied at once, and
    /// the config pointed at the keychain once it's there.
    pub(super) fn save_waxwing_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.waxwing_fields.key.clone();
        let Some(key) = typed(&field, cx) else {
            settings_note(self, Err("Paste the key in the field first.".into()));
            cx.notify();
            return;
        };
        field.update(cx, |s, cx| s.set_value("", window, cx));
        let Some(settings) = &self.settings else {
            return;
        };
        let (service, account) = settings.waxwing.keychain.clone();
        let entry = KeySource::Keychain {
            service: service.clone(),
            account: account.clone(),
        };
        cx.spawn(async move |this, cx| {
            let stored = cx
                .background_spawn(async move {
                    store_in_keychain(&service, &account, &Secret::new(key))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match stored {
                    Ok(()) => {
                        if let Some(settings) = &mut this.settings {
                            settings.waxwing.saved = Some(true);
                            settings.waxwing.source = Source::Keychain;
                        }
                        settings_note(this, Ok(format!("Key saved in the keychain. {SAVED}")));
                        this.waxwing_changed(cx);
                        this.write_waxwing(move |c| c.key = Some(entry), cx);
                    }
                    Err(e) => settings_note(this, Err(e)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The key taken out of the keychain.
    fn remove_waxwing_key(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = &self.settings else {
            return;
        };
        let (service, account) = settings.waxwing.keychain.clone();
        cx.spawn(async move |this, cx| {
            let removed = cx
                .background_spawn(async move { remove_from_keychain(&service, &account) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match removed {
                    Ok(()) => {
                        if let Some(settings) = &mut this.settings {
                            settings.waxwing.saved = Some(false);
                        }
                        settings_note(this, Ok("Key removed from the keychain.".into()));
                        this.waxwing_changed(cx);
                    }
                    Err(e) => settings_note(this, Err(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Enter or Space on a field's row: the keys go in the field.
    pub(super) fn focus_waxwing_row(&mut self, row: usize, window: &mut Window, cx: &mut App) {
        let source = (self.settings.as_ref()).map_or(Source::Keychain, |s| s.waxwing.source);
        let which = match (row, source) {
            (KEY, Source::Keychain) => Which::Key,
            (KEY, Source::Env) => Which::Env,
            (KEY, Source::Command) => Which::Command,
            (MODEL, _) => Which::Model,
            (COMPACT, _) => Which::CompactAt,
            (BASE_URL, _) => Which::BaseUrl,
            _ => return,
        };
        crate::field::focus(&self.waxwing_fields.get(which).clone(), window, cx);
    }

    /// A key while one of the tab's fields has the keys: Esc and Tab leave
    /// it, which saves it, and the rest are the field's. False when none has
    /// the keys.
    pub(in crate::window) fn waxwing_field_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let focused = (self.waxwing_fields.all())
            .into_iter()
            .any(|f| f.read(cx).focus_handle(cx).is_focused(window));
        if !focused {
            return false;
        }
        match ev.keystroke.key.as_str() {
            "escape" | "tab" => window.focus(&self.focus, cx),
            _ => return true,
        }
        cx.stop_propagation();
        cx.notify();
        true
    }

    pub(super) fn waxwing_page(
        &self,
        t: &Theme,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = *t;
        let pick = settings.pick;
        let tab = &settings.waxwing;
        let fields = &self.waxwing_fields;
        let note = |text: String| div().text_size(px(12.)).text_color(t.faint).child(text);
        let row = |setting, label, cx: &mut Context<Self>| {
            self.setting_row(&t, pick, setting, label, cx).items_start()
        };
        let column = || div().flex().flex_col().gap(px(4.)).flex_1().min_w_0();
        let config = tab.config.clone().unwrap_or_default();

        let source_at = SOURCES.iter().position(|s| *s == tab.source).unwrap_or(0);
        let source = row(SOURCE, "API key from", cx)
            .items_center()
            .child(self.segment(
                &t,
                SOURCE,
                &["Keychain", "Environment variable", "Command"],
                source_at,
                cx,
            ));

        let (label, key) = match tab.source {
            Source::Keychain => {
                let saved = tab.saved == Some(true);
                let state = match tab.saved {
                    None => "Looking in the keychain…",
                    Some(true) => "A key is saved in the keychain. Paste another to replace it.",
                    Some(false) => "No key saved yet: paste your Anthropic API key, then Enter.",
                };
                let line =
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(crate::field::view(&fields.key, 26., &t).flex_1())
                        .child(button(&t, "waxwing-key-save", "Save", false).on_click(
                            cx.listener(|this, _, window, cx| this.save_waxwing_key(window, cx)),
                        ))
                        .when(saved, |d| {
                            d.child(button(&t, "waxwing-key-remove", "Remove", false).on_click(
                                cx.listener(|this, _, _, cx| this.remove_waxwing_key(cx)),
                            ))
                        });
                ("Key", column().child(line).child(note(state.into())))
            }
            Source::Env => {
                let var = typed(&fields.env, cx).unwrap_or_else(|| DEFAULT_KEY_ENV.into());
                let state = if std::env::var_os(&var).is_some() {
                    format!("{var} is set where Ridgerunner started.")
                } else {
                    format!(
                        "{var} isn't set where Ridgerunner started: it reads its own environment."
                    )
                };
                (
                    "Variable",
                    column()
                        .child(crate::field::view(&fields.env, 26., &t))
                        .child(note(state)),
                )
            }
            Source::Command => (
                "Command",
                column()
                    .child(crate::field::view(&fields.command, 26., &t))
                    .child(note(
                        "Run with sh; its output is the key, as from a password manager.".into(),
                    )),
            ),
        };
        // Until what's picked is written, say where sessions get the key now.
        let now = config.key_source();
        let key = key.when(Source::of(&now) != tab.source, |d| {
            d.child(note(format!(
                "Sessions read the key from {} until this is set.",
                now.describe()
            )))
        });
        let key = row(KEY, label, cx).child(key);

        let field_row = |setting,
                         label,
                         field: &Entity<InputState>,
                         after: Option<&'static str>,
                         cx: &mut Context<Self>| {
            row(setting, label, cx).items_center().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .child(crate::field::view(field, 26., &t).flex_1())
                    .children(after.map(|a| {
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(t.faint)
                            .child(a)
                    })),
            )
        };
        let effort_at = (Effort::ALL.iter())
            .position(|e| *e == config.effort.unwrap_or_default())
            .unwrap_or(1);
        let effort = row(EFFORT, "Effort", cx).items_center().child(self.segment(
            &t,
            EFFORT,
            &["Low", "Medium", "High", "Extra high", "Max"],
            effort_at,
            cx,
        ));
        let path = Config::path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "~/.config/waxwing/config.toml".into());
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(source)
            .child(key)
            .child(field_row(MODEL, "Model", &fields.model, None, cx))
            .child(effort)
            .child(field_row(
                COMPACT,
                "Compact at",
                &fields.compact_at,
                Some("tokens"),
                cx,
            ))
            .child(field_row(
                BASE_URL,
                "Proxy address",
                &fields.base_url,
                None,
                cx,
            ))
            .child(div().px(px(10.)).child(note(format!(
                "Kept in {path}, which the waxwing command reads too."
            ))))
            .children(tab.note.clone().map(|n| {
                let (text, color) = match n {
                    Ok(text) => (text, t.muted),
                    Err(text) => (text, t.error),
                };
                div()
                    .px(px(10.))
                    .text_size(px(12.))
                    .text_color(color)
                    .child(text)
            }))
    }
}

/// Sets the tab's note.
fn settings_note(root: &mut Root, note: Result<String, String>) {
    if let Some(settings) = &mut root.settings {
        settings.waxwing.note = Some(note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_context_size_is_a_number_big_enough() {
        assert_eq!(compact_at("150000"), Ok(150_000));
        assert_eq!(compact_at("150,000"), Ok(150_000));
        assert!(compact_at("lots").unwrap_err().contains("isn't a number"));
        assert!(compact_at("500").unwrap_err().contains("at least"));
    }

    #[test]
    fn a_proxy_address_is_a_web_address() {
        assert_eq!(
            base_url("https://proxy.example.com/"),
            Ok("https://proxy.example.com".into())
        );
        assert!(base_url("proxy.example.com").is_err());
    }
}
