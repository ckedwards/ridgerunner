//! Waxwing's config file, apart from the app's settings: where the key comes
//! from (never the key itself), the model, the effort, and the context size
//! at which the conversation is compacted.
//!
//! It's `$XDG_CONFIG_HOME/waxwing/config.toml`, else
//! `~/.config/waxwing/config.toml`, on Linux and macOS alike; `WAXWING_CONFIG`
//! names another. The `waxwing` CLI reads it when run alone; the app reads it
//! on the user's machine, gets the key there, and sends it in
//! [`crate::Start`]. The app's settings write it ([`Config::save_to`]),
//! changing only what changed, so a hand-written file keeps its comments,
//! and keep a key typed there in the system keychain ([`store_in_keychain`]).
//!
//! ```toml
//! model = "claude-sonnet-5-6"
//! effort = "medium"
//! compact_at = 200000
//!
//! [key]
//! env = "ANTHROPIC_API_KEY"
//! # keychain = { service = "waxwing", account = "anthropic" }
//! # command = "pass show anthropic/api-key"
//! ```

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::{Effort, Secret};

/// The environment variable the key is read from when the config names no
/// source.
pub const DEFAULT_KEY_ENV: &str = "ANTHROPIC_API_KEY";

/// Where the app's settings keep a key typed there: the keychain's service
/// and account.
pub const KEYCHAIN_SERVICE: &str = "waxwing";
pub const KEYCHAIN_ACCOUNT: &str = "anthropic";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_at: Option<u64>,
    /// The provider's address, for a proxy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<KeySource>,
}

/// Where the key comes from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum KeySource {
    /// An environment variable of the process that reads the config.
    Env(String),
    /// The system's keychain: the macOS Keychain (`security`) or the Secret
    /// Service on Linux (`secret-tool`), by service and account.
    Keychain { service: String, account: String },
    /// A command run with `sh -c`, whose output is the key, such as a
    /// password manager's.
    Command(String),
}

impl Default for KeySource {
    fn default() -> Self {
        KeySource::Env(DEFAULT_KEY_ENV.into())
    }
}

impl KeySource {
    /// Says where the key comes from, for a message to the user.
    pub fn describe(&self) -> String {
        match self {
            KeySource::Env(var) => format!("the environment variable {var}"),
            KeySource::Keychain { service, account } => {
                format!("the system keychain (service {service}, account {account})")
            }
            KeySource::Command(command) => format!("the command `{command}`"),
        }
    }

    /// The environment variable the key is in, which a process that read it
    /// keeps out of its children's environment.
    pub fn env_var(&self) -> Option<&str> {
        match self {
            KeySource::Env(var) => Some(var),
            _ => None,
        }
    }

    /// Gets the key. The error says what went wrong in words for the user,
    /// and never holds the key.
    pub fn resolve(&self) -> Result<Secret, String> {
        let key = match self {
            KeySource::Env(var) => std::env::var(var)
                .map_err(|_| format!("No key: the environment variable {var} isn't set."))?,
            KeySource::Keychain { service, account } => {
                let mut command = if cfg!(target_os = "macos") {
                    let mut c = Command::new("security");
                    c.args(["find-generic-password", "-s", service, "-a", account, "-w"]);
                    c
                } else {
                    let mut c = Command::new("secret-tool");
                    c.args(["lookup", "service", service, "account", account]);
                    c
                };
                output_of(&mut command, &self.describe())?
            }
            KeySource::Command(line) => {
                output_of(Command::new("sh").arg("-c").arg(line), &self.describe())?
            }
        };
        let key = Secret::new(key.trim().to_string());
        if key.is_empty() {
            return Err(format!("No key: {} gave nothing.", self.describe()));
        }
        Ok(key)
    }
}

/// Keeps `key` in the system keychain under `service` and `account`,
/// replacing one there: the Secret Service on Linux (`secret-tool`), the
/// Keychain on macOS (`security`). The key goes on the tool's input, never
/// its command line, where `ps` would show it. The error never holds it.
pub fn store_in_keychain(service: &str, account: &str, key: &Secret) -> Result<(), String> {
    let key = key.expose().trim();
    if key.is_empty() {
        return Err("No key to save: the field is empty.".into());
    }
    if key.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
        return Err("That doesn't look like an API key: it has quotes or line breaks.".into());
    }
    let (mut command, input) = if cfg!(target_os = "macos") {
        // `security -i` reads its commands from its input.
        let mut c = Command::new("security");
        c.arg("-i");
        let line = format!(
            "add-generic-password -U -s \"{service}\" -a \"{account}\" -l \"Waxwing\" -w \"{key}\"\n"
        );
        (c, line)
    } else {
        let mut c = Command::new("secret-tool");
        c.args(["store", "--label", "Waxwing's Anthropic API key"]);
        c.args(["service", service, "account", account]);
        (c, key.to_string())
    };
    run_with_input(&mut command, &input, "the system keychain")
}

/// Takes the key under `service` and `account` out of the system keychain.
/// None there is no error.
pub fn remove_from_keychain(service: &str, account: &str) -> Result<(), String> {
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("security");
        c.args(["delete-generic-password", "-s", service, "-a", account]);
        c
    } else {
        let mut c = Command::new("secret-tool");
        c.args(["clear", "service", service, "account", account]);
        c
    };
    let found = KeySource::Keychain {
        service: service.into(),
        account: account.into(),
    }
    .resolve()
    .is_ok();
    if !found {
        return Ok(());
    }
    run_with_input(&mut command, "", "the system keychain")
}

/// Runs `command` with `input` on its standard input. The error says what
/// failed, from its own error output, never from `input`.
fn run_with_input(command: &mut Command, input: &str, what: &str) -> Result<(), String> {
    use std::io::Write;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{what} couldn't be reached: {e}."))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| format!("{what} couldn't be written to: {e}."))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("{what} didn't finish: {e}."))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim();
    Err(if err.is_empty() {
        format!("{what} refused it.")
    } else {
        format!("{what} refused it: {err}")
    })
}

fn output_of(command: &mut Command, what: &str) -> Result<String, String> {
    let out = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("No key: {what} didn't run: {e}."))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        return Err(format!(
            "No key: {what} failed{}",
            if err.is_empty() {
                ".".to_string()
            } else {
                format!(": {err}")
            }
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("No key: {what} gave something not text."))
}

impl Config {
    /// The config file's path.
    pub fn path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("WAXWING_CONFIG") {
            return Some(PathBuf::from(p));
        }
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("waxwing").join("config.toml"))
    }

    /// Reads the config file. No file is an empty config; one that doesn't
    /// read is an error naming it.
    pub fn load() -> Result<Config, String> {
        match Self::path() {
            Some(p) => Self::load_from(&p),
            None => Ok(Config::default()),
        }
    }

    pub fn load_from(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn parse(text: &str) -> Result<Config, String> {
        toml::from_str(text).map_err(|e| e.message().to_string())
    }

    /// Where the key comes from: the config's source, else
    /// [`DEFAULT_KEY_ENV`].
    pub fn key_source(&self) -> KeySource {
        self.key.clone().unwrap_or_default()
    }

    /// Writes the config to `path`, making its folder. Only what differs from
    /// the file now is changed, so the rest keeps its comments, order and
    /// layout. A file that doesn't read isn't touched: the error names it.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let name = path.display();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{name}: {e}")),
        };
        let was = Self::parse(&text).map_err(|e| format!("{name}: {e}"))?;
        let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{name}: {e}"))?;
        let mut set = |field: &str, value: Option<toml_edit::Item>| match value {
            Some(v) => doc[field] = v,
            None => {
                doc.remove(field);
            }
        };
        if was.model != self.model {
            set("model", self.model.as_deref().map(toml_edit::value));
        }
        if was.effort != self.effort {
            set("effort", self.effort.map(|e| toml_edit::value(e.as_str())));
        }
        if was.compact_at != self.compact_at {
            let n = |n: u64| toml_edit::value(i64::try_from(n).unwrap_or(i64::MAX));
            set("compact_at", self.compact_at.map(n));
        }
        if was.base_url != self.base_url {
            set("base_url", self.base_url.as_deref().map(toml_edit::value));
        }
        if was.key != self.key {
            set("key", self.key.as_ref().map(key_table));
        }
        let text = doc.to_string();
        // What's written reads back as this config, or nothing is written.
        if Self::parse(&text).as_ref() != Ok(self) {
            return Err(format!("{name}: the settings didn't write as they read."));
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        // Whole or not at all: a new file put in its place.
        let new = path.with_extension("toml.new");
        std::fs::write(&new, text).map_err(|e| format!("{}: {e}", new.display()))?;
        std::fs::rename(&new, path).map_err(|e| format!("{name}: {e}"))
    }
}

/// The `[key]` table for `source`.
fn key_table(source: &KeySource) -> toml_edit::Item {
    let mut table = toml_edit::Table::new();
    match source {
        KeySource::Env(var) => table["env"] = toml_edit::value(var.as_str()),
        KeySource::Command(line) => table["command"] = toml_edit::value(line.as_str()),
        KeySource::Keychain { service, account } => {
            let mut inline = toml_edit::InlineTable::new();
            inline.insert("service", service.as_str().into());
            inline.insert("account", account.as_str().into());
            table["keychain"] = toml_edit::value(inline);
        }
    }
    toml_edit::Item::Table(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_source() {
        let c = Config::parse(
            "model = \"claude-haiku-5-5\"\neffort = \"low\"\ncompact_at = 1000\n[key]\ncommand = \"echo k\"\n",
        )
        .unwrap();
        assert_eq!(c.model.as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(c.effort, Some(Effort::Low));
        assert_eq!(c.compact_at, Some(1000));
        assert_eq!(c.key, Some(KeySource::Command("echo k".into())));
        assert_eq!(c.key_source().resolve().unwrap().expose(), "k");

        let c = Config::parse("[key.keychain]\nservice = \"waxwing\"\naccount = \"anthropic\"\n")
            .unwrap();
        assert!(matches!(c.key, Some(KeySource::Keychain { .. })));
        assert_eq!(
            Config::parse("").unwrap().key_source(),
            KeySource::Env(DEFAULT_KEY_ENV.into())
        );
    }

    #[test]
    fn a_key_itself_is_refused() {
        assert!(Config::parse("key = \"sk-not-a-real-key\"\n").is_err());
        assert!(Config::parse("api_key = \"sk-not-a-real-key\"\n").is_err());
    }

    #[test]
    fn saving_changes_only_what_changed() {
        let dir = std::env::temp_dir().join(format!("waxwing-config-{}", std::process::id()));
        let path = dir.join("waxwing").join("config.toml");
        // No file yet: one is made, with its folder.
        let c = Config {
            model: Some("claude-haiku-5-5".into()),
            ..Config::default()
        };
        c.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap(), c);

        // A hand-written file keeps its comments and what wasn't changed.
        std::fs::write(
            &path,
            "# mine\nmodel = \"claude-haiku-5-5\" # cheap\ncompact_at = 1000\n\n[key]\nenv = \"MY_KEY\"\n",
        )
        .unwrap();
        let mut c = Config::load_from(&path).unwrap();
        c.effort = Some(Effort::High);
        c.compact_at = None;
        c.key = Some(KeySource::Keychain {
            service: KEYCHAIN_SERVICE.into(),
            account: KEYCHAIN_ACCOUNT.into(),
        });
        c.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# mine"), "{text}");
        assert!(
            text.contains("model = \"claude-haiku-5-5\" # cheap"),
            "{text}"
        );
        assert!(!text.contains("compact_at"), "{text}");
        assert!(!text.contains("MY_KEY"), "{text}");
        assert_eq!(Config::load_from(&path).unwrap(), c);

        // A file that doesn't read is left as it is.
        std::fs::write(&path, "modle = 1\n").unwrap();
        assert!(c.save_to(&path).unwrap_err().contains("config.toml"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "modle = 1\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_source_says_so_without_the_key() {
        let e = KeySource::Command("printf %s%s sk- secret; exit 3".into())
            .resolve()
            .unwrap_err();
        assert!(e.contains("failed"), "{e}");
        assert!(!e.contains("sk-secret"), "{e}");
        let e = KeySource::Command("true".into()).resolve().unwrap_err();
        assert!(e.contains("gave nothing"), "{e}");
    }
}
