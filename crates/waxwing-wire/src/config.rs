//! Waxwing's config file, apart from the app's settings: where the key comes
//! from (never the key itself), the model, the effort, and the context size
//! at which the conversation is compacted.
//!
//! It's `$XDG_CONFIG_HOME/waxwing/config.toml`, else
//! `~/.config/waxwing/config.toml`, on Linux and macOS alike; `WAXWING_CONFIG`
//! names another. The `waxwing` CLI reads it when run alone; the app reads it
//! on the user's machine, gets the key there, and sends it in
//! [`crate::Start`].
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
