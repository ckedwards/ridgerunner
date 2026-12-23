//! Registers the helper with each browser: a JSON manifest, named after the
//! host, in the folder where that browser looks for user-level hosts. It
//! names the helper's absolute path and the one extension that may start it.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The host's name, which the extension passes to `connectNative`.
pub const HOST: &str = "ridgerunner.cookie_handoff";
/// The extension's ID in Firefox (`browser_specific_settings.gecko.id`).
pub const FIREFOX_ID: &str = "cookie-handoff@ridgerunner.local";
/// The extension's ID in Chromium browsers, which follows from the public
/// `key` in its manifest. Loaded unpacked, it's the same in every one.
pub const CHROMIUM_ID: &str = "pgkinanpddpmpjchakblondkadccccko";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Firefox,
    Chromium,
}

pub struct Browser {
    pub name: &'static str,
    pub kind: Kind,
    /// Under the home folder: macOS's, then Linux's.
    mac: &'static str,
    linux: &'static str,
    /// Where the browser keeps its profiles on macOS, if not in `mac`.
    mac_profiles: Option<&'static str>,
    /// The app's bundle on macOS, in `/Applications` or `~/Applications`.
    mac_app: &'static str,
}

pub const BROWSERS: &[Browser] = &[
    Browser {
        name: "firefox",
        kind: Kind::Firefox,
        mac: "Library/Application Support/Mozilla",
        linux: ".mozilla",
        // Firefox looks for hosts under Mozilla/ but keeps its profiles
        // here, and Mozilla/ may not exist yet.
        mac_profiles: Some("Library/Application Support/Firefox"),
        mac_app: "Firefox.app",
    },
    Browser {
        name: "chrome",
        kind: Kind::Chromium,
        mac: "Library/Application Support/Google/Chrome",
        linux: ".config/google-chrome",
        mac_profiles: None,
        mac_app: "Google Chrome.app",
    },
    Browser {
        name: "chromium",
        kind: Kind::Chromium,
        mac: "Library/Application Support/Chromium",
        linux: ".config/chromium",
        mac_profiles: None,
        mac_app: "Chromium.app",
    },
    Browser {
        name: "edge",
        kind: Kind::Chromium,
        mac: "Library/Application Support/Microsoft Edge",
        linux: ".config/microsoft-edge",
        mac_profiles: None,
        mac_app: "Microsoft Edge.app",
    },
    Browser {
        name: "brave",
        kind: Kind::Chromium,
        mac: "Library/Application Support/BraveSoftware/Brave-Browser",
        linux: ".config/BraveSoftware/Brave-Browser",
        mac_profiles: None,
        mac_app: "Brave Browser.app",
    },
];

impl Browser {
    /// Whether the browser is installed or has run as this user.
    pub fn present(&self, home: &Path) -> bool {
        if self.home(home).is_dir() {
            return true;
        }
        if !cfg!(target_os = "macos") {
            return false;
        }
        self.mac_profiles.is_some_and(|p| home.join(p).is_dir())
            || Path::new("/Applications").join(self.mac_app).is_dir()
            || home.join("Applications").join(self.mac_app).is_dir()
    }

    /// The folder the hosts folder is in.
    pub fn home(&self, home: &Path) -> PathBuf {
        home.join(if cfg!(target_os = "macos") {
            self.mac
        } else {
            self.linux
        })
    }

    /// Where the browser looks for the manifest.
    pub fn hosts_dir(&self, home: &Path) -> PathBuf {
        hosts_dir(&self.home(home), self.kind)
    }
}

/// The hosts folder in a browser's folder, or in a Chromium `--user-data-dir`,
/// which Chromium also searches.
pub fn hosts_dir(browser_home: &Path, kind: Kind) -> PathBuf {
    match (kind, cfg!(target_os = "macos")) {
        (Kind::Firefox, true) => browser_home.join("NativeMessagingHosts"),
        (Kind::Firefox, false) => browser_home.join("native-messaging-hosts"),
        (Kind::Chromium, _) => browser_home.join("NativeMessagingHosts"),
    }
}

pub fn manifest(kind: Kind, helper: &Path, extension_id: Option<&str>) -> Value {
    let mut m = json!({
        "name": HOST,
        "description": "Ridgerunner: hands a site's session to the browser pane",
        "path": helper.to_string_lossy(),
        "type": "stdio",
    });
    match kind {
        Kind::Firefox => {
            m["allowed_extensions"] = json!([extension_id.unwrap_or(FIREFOX_ID)]);
        }
        Kind::Chromium => {
            let id = extension_id.unwrap_or(CHROMIUM_ID);
            m["allowed_origins"] = json!([format!("chrome-extension://{id}/")]);
        }
    }
    m
}

pub fn write_manifest(dir: &Path, manifest: &Value) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{HOST}.json"));
    let text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    std::fs::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_browser_names_its_extension() {
        let helper = Path::new("/opt/cookie-host");
        let ff = manifest(Kind::Firefox, helper, None);
        assert_eq!(ff["allowed_extensions"], json!([FIREFOX_ID]));
        assert!(ff.get("allowed_origins").is_none());
        let cr = manifest(Kind::Chromium, helper, None);
        assert_eq!(
            cr["allowed_origins"],
            json!([format!("chrome-extension://{CHROMIUM_ID}/")])
        );
        assert_eq!(cr["path"], "/opt/cookie-host");
        assert_eq!(cr["type"], "stdio");
    }

    #[test]
    fn the_manifest_is_named_after_the_host() {
        let dir = crate::tests::scratch("install");
        let path = write_manifest(
            &hosts_dir(&dir, Kind::Chromium),
            &manifest(Kind::Chromium, Path::new("/x"), Some("abc")),
        )
        .unwrap();
        assert!(path.ends_with("NativeMessagingHosts/ridgerunner.cookie_handoff.json"));
        let back: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(back["allowed_origins"], json!(["chrome-extension://abc/"]));
    }
}
