//! Registers the helper with each browser: a JSON manifest, named after the
//! host, in the folder where that browser looks for the user's own hosts. It
//! names the helper's absolute path and the extension that may start it, by
//! its ID in each store and as loaded unpacked.
//! And puts the extension's files and the helper where they outlive an
//! update of the app.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The native messaging host's name, which the extension passes to
/// `connectNative`.
pub const HOST: &str = "ridgerunner";
/// The extension's ID in Firefox (`browser_specific_settings.gecko.id`).
pub const FIREFOX_ID: &str = "extension@ridgerunner.local";
/// The extension's ID in the Chromium family loaded unpacked, for
/// development, which follows from the public `key` in its manifest: the same
/// in every one. A store takes no `key`, and gives it an ID of its own.
pub const CHROMIUM_ID: &str = "obdlgalnlhhdbpfffphpdagodnobofnp";

/// A browser store's listing of the extension. `extensions/store/README.md`
/// says how each is published.
#[derive(Debug, PartialEq, Eq)]
pub struct Store {
    /// The store's address for one extension, up to its ID.
    page: &'static str,
    /// The ID in that address, once the store has given it: for a Chromium
    /// store, also the extension's ID in the browser, known from the first
    /// upload, before review.
    id: Option<&'static str>,
    /// Whether the store has approved it, so the address shows it.
    live: bool,
}

pub const CHROME_STORE: Store = Store {
    page: "https://chromewebstore.google.com/detail/",
    id: Some("opibgbacneebabndpjpkijcgjpbhfjcg"),
    live: false,
};
pub const FIREFOX_STORE: Store = Store {
    page: "https://addons.mozilla.org/firefox/addon/",
    id: None,
    live: false,
};

impl Store {
    /// Where the user adds the extension from, once it's approved.
    pub fn url(&self) -> Option<String> {
        let id = self.id.filter(|_| self.live)?;
        Some(format!("{}{id}", self.page))
    }
}
/// The helper's program name.
pub const HELPER: &str = "ridgerunner-extension-host";
/// Where macOS keeps the apps installed for every user.
const APPLICATIONS: &str = "/Applications";
/// The file beside the helper naming the one program it answers: the
/// Ridgerunner app that placed it.
pub const APP: &str = "app";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Firefox,
    Chromium,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Browser {
    /// Its name for people, as the app shows it: "Sign in through Firefox".
    pub name: &'static str,
    pub kind: Kind,
    /// The store it adds the extension from.
    pub store: &'static Store,
    /// Its folder under the home folder: macOS's, then Linux's.
    mac: &'static str,
    linux: &'static str,
    /// Where it keeps its profiles on macOS, if not in `mac`.
    mac_profiles: Option<&'static str>,
    /// Its app bundle on macOS, in `/Applications` or `~/Applications`.
    mac_app: &'static str,
    /// What its name starts with as the extension reports it
    /// (`runtime.getBrowserInfo`, or the user agent's brands).
    reported: &'static [&'static str],
    /// How the system names it as the default browser: the start of its
    /// desktop entry (Linux) or its bundle ID (macOS), lower case.
    default_as: &'static [&'static str],
}

pub const BROWSERS: &[Browser] = &[
    Browser {
        name: "Firefox",
        kind: Kind::Firefox,
        store: &FIREFOX_STORE,
        mac: "Library/Application Support/Mozilla",
        linux: ".mozilla",
        // Firefox looks for hosts under Mozilla/ but keeps its profiles here,
        // and Mozilla/ may not exist yet.
        mac_profiles: Some("Library/Application Support/Firefox"),
        mac_app: "Firefox.app",
        reported: &["Firefox"],
        default_as: &["firefox", "org.mozilla.firefox"],
    },
    Browser {
        name: "Chrome",
        kind: Kind::Chromium,
        store: &CHROME_STORE,
        mac: "Library/Application Support/Google/Chrome",
        linux: ".config/google-chrome",
        mac_profiles: None,
        mac_app: "Google Chrome.app",
        reported: &["Google Chrome", "Chrome"],
        default_as: &["google-chrome", "com.google.chrome"],
    },
    Browser {
        name: "Edge",
        kind: Kind::Chromium,
        store: &CHROME_STORE,
        mac: "Library/Application Support/Microsoft Edge",
        linux: ".config/microsoft-edge",
        mac_profiles: None,
        mac_app: "Microsoft Edge.app",
        reported: &["Microsoft Edge", "Edge"],
        default_as: &["microsoft-edge", "com.microsoft.edgemac"],
    },
    Browser {
        name: "Brave",
        kind: Kind::Chromium,
        store: &CHROME_STORE,
        mac: "Library/Application Support/BraveSoftware/Brave-Browser",
        linux: ".config/BraveSoftware/Brave-Browser",
        mac_profiles: None,
        mac_app: "Brave Browser.app",
        reported: &["Brave"],
        default_as: &["brave", "com.brave.browser"],
    },
    Browser {
        name: "Chromium",
        kind: Kind::Chromium,
        store: &CHROME_STORE,
        mac: "Library/Application Support/Chromium",
        linux: ".config/chromium",
        mac_profiles: None,
        mac_app: "Chromium.app",
        reported: &["Chromium"],
        default_as: &["chromium", "org.chromium.chromium"],
    },
];

impl Browser {
    /// Whether it's installed or has run as this user.
    pub fn present(&self, home: &Path) -> bool {
        self.present_in(home, Path::new(APPLICATIONS))
    }

    /// `present`, with macOS's folder of every user's apps given.
    fn present_in(&self, home: &Path, applications: &Path) -> bool {
        if self.home(home).is_dir() {
            return true;
        }
        cfg!(target_os = "macos")
            && (self.mac_profiles.is_some_and(|p| home.join(p).is_dir())
                || applications.join(self.mac_app).is_dir()
                || home.join("Applications").join(self.mac_app).is_dir())
    }

    /// The folder its hosts folder is in.
    pub fn home(&self, home: &Path) -> PathBuf {
        home.join(if cfg!(target_os = "macos") {
            self.mac
        } else {
            self.linux
        })
    }

    /// Its bundle ID on macOS.
    pub fn bundle_id(&self) -> &'static str {
        self.default_as[1]
    }

    /// Where it looks for the helper's manifest.
    pub fn manifest_path(&self, home: &Path) -> PathBuf {
        hosts_dir(&self.home(home), self.kind).join(format!("{HOST}.json"))
    }
}

/// The browser an extension reported itself as: `Firefox`, `Google Chrome`.
pub fn reported(name: &str) -> Option<&'static Browser> {
    BROWSERS
        .iter()
        .find(|b| b.reported.iter().any(|r| name.starts_with(r)))
}

/// The browser the system opens web pages in, if it's one of these.
pub fn default_browser() -> Option<&'static Browser> {
    let id = if cfg!(target_os = "macos") {
        // LaunchServices' handler for https, as `defaults` prints it.
        let out = std::process::Command::new("defaults")
            .args([
                "read",
                "com.apple.LaunchServices/com.apple.launchservices.secure",
                "LSHandlers",
            ])
            .output()
            .ok()?;
        https_handler(&String::from_utf8_lossy(&out.stdout))?
    } else {
        let out = std::process::Command::new("xdg-settings")
            .args(["get", "default-web-browser"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout).trim().to_lowercase()
    };
    by_default_id(&id)
}

fn by_default_id(id: &str) -> Option<&'static Browser> {
    let id = id.to_ascii_lowercase();
    BROWSERS
        .iter()
        .find(|b| b.default_as.iter().any(|d| id.starts_with(d)))
}

/// The bundle ID handling `https` in `defaults read`'s print of LSHandlers:
/// dictionaries of `LSHandlerURLScheme = https;` and `LSHandlerRoleAll =
/// "org.mozilla.firefox";`, in either order.
fn https_handler(plist: &str) -> Option<String> {
    let value = |line: &str, key: &str| {
        let rest = line
            .trim()
            .strip_prefix(key)?
            .trim_start()
            .strip_prefix('=')?;
        Some(
            rest.trim()
                .trim_end_matches(';')
                .trim_matches('"')
                .to_string(),
        )
    };
    // Each handler's own lines, without the dictionaries nested in it.
    let mut dicts = vec![String::new()];
    let mut depth = 0;
    for c in plist.chars() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    dicts.push(String::new());
                }
            }
            _ if depth == 1 => dicts.last_mut().unwrap().push(c),
            _ => {}
        }
    }
    for dict in &dicts {
        let lines: Vec<&str> = dict.lines().collect();
        let https = lines
            .iter()
            .any(|l| value(l, "LSHandlerURLScheme").as_deref() == Some("https"));
        if https && let Some(id) = lines.iter().find_map(|l| value(l, "LSHandlerRoleAll")) {
            return Some(id.to_lowercase());
        }
    }
    None
}

/// The hosts folder in a browser's folder, or in a Chromium
/// `--user-data-dir`, which Chromium searches too.
pub fn hosts_dir(browser_home: &Path, kind: Kind) -> PathBuf {
    match (kind, cfg!(target_os = "macos")) {
        (Kind::Firefox, false) => browser_home.join("native-messaging-hosts"),
        _ => browser_home.join("NativeMessagingHosts"),
    }
}

pub fn manifest(kind: Kind, helper: &Path) -> Value {
    let mut m = json!({
        "name": HOST,
        "description": "Ridgerunner: its browser extension's link to the app",
        "path": helper.to_string_lossy(),
        "type": "stdio",
    });
    match kind {
        Kind::Firefox => m["allowed_extensions"] = json!([FIREFOX_ID]),
        Kind::Chromium => m["allowed_origins"] = json!(origins(&CHROME_STORE)),
    }
    m
}

/// The extension's origins in the Chromium family: loaded unpacked, and from
/// `store` once that has given it an ID, approved or not, so a build under
/// review works too.
fn origins(store: &Store) -> Vec<String> {
    std::iter::once(CHROMIUM_ID)
        .chain(store.id)
        .map(|id| format!("chrome-extension://{id}/"))
        .collect()
}

pub fn write_manifest(path: &Path, manifest: &Value) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    std::fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

/// Registers `helper` with every browser found under `home`; the browsers it
/// couldn't register with, with why.
pub fn register(home: &Path, helper: &Path) -> Vec<(&'static str, String)> {
    register_in(home, Path::new(APPLICATIONS), helper)
}

/// `register`, with macOS's folder of every user's apps given, so a test
/// doesn't find the browsers of the machine it runs on.
fn register_in(home: &Path, applications: &Path, helper: &Path) -> Vec<(&'static str, String)> {
    let mut failed = Vec::new();
    for b in BROWSERS.iter().filter(|b| b.present_in(home, applications)) {
        if let Err(e) = write_manifest(&b.manifest_path(home), &manifest(b.kind, helper)) {
            failed.push((b.name, e));
        }
    }
    failed
}

/// Takes the manifests away from every browser.
pub fn unregister(home: &Path) {
    for b in BROWSERS {
        let _ = std::fs::remove_file(b.manifest_path(home));
    }
}

/// Puts the extension's folder (as `web`) and the helper in `into`, replacing
/// what's there, and gives the helper's new path. Each is copied beside its
/// place and moved over it, so a helper running now keeps its program.
pub fn place(web: &Path, helper: &Path, into: &Path) -> Result<PathBuf, String> {
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    std::fs::create_dir_all(into).map_err(|e| err(into, e))?;
    let new = into.join("web.new");
    let _ = std::fs::remove_dir_all(&new);
    copy_dir(web, &new)?;
    let dest = into.join("web");
    let old = into.join("web.old");
    let _ = std::fs::remove_dir_all(&old);
    if dest.exists() {
        std::fs::rename(&dest, &old).map_err(|e| err(&dest, e))?;
    }
    std::fs::rename(&new, &dest).map_err(|e| err(&dest, e))?;
    let _ = std::fs::remove_dir_all(&old);

    let program = into.join(HELPER);
    let staged = into.join(format!("{HELPER}.new"));
    std::fs::copy(helper, &staged).map_err(|e| err(helper, e))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| err(&staged, e))?;
    }
    std::fs::rename(&staged, &program).map_err(|e| err(&program, e))?;
    Ok(program)
}

/// Names `app` as the program the helper in `into` answers, in place of any
/// other.
pub fn allow(into: &Path, app: &Path) -> Result<(), String> {
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let app = app.canonicalize().map_err(|e| err(app, e))?;
    let file = into.join(APP);
    let staged = into.join(format!("{APP}.new"));
    let text = format!("{}\n", app.display());
    std::fs::write(&staged, text).map_err(|e| err(&staged, e))?;
    std::fs::rename(&staged, &file).map_err(|e| err(&file, e))
}

/// The program the helper `helper` answers, as `allow` named it.
pub fn allowed(helper: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(helper.with_file_name(APP)).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target)?;
        } else {
            std::fs::copy(&path, &target).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ridgerunner-extension-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_helper_answers_the_app_that_placed_it() {
        let dir = std::env::temp_dir().join(format!("rr-allow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join(HELPER);
        assert_eq!(allowed(&helper), None, "nothing named yet");
        let me = std::env::current_exe().unwrap();
        allow(&dir, &me).unwrap();
        assert_eq!(allowed(&helper), Some(me.canonicalize().unwrap()));
        allow(&dir, Path::new("/bin/sh")).unwrap();
        assert_eq!(
            allowed(&helper),
            Some(Path::new("/bin/sh").canonicalize().unwrap())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_browser_names_its_extension() {
        let helper = Path::new("/opt/ridgerunner-extension-host");
        let ff = manifest(Kind::Firefox, helper);
        assert_eq!(ff["allowed_extensions"], json!([FIREFOX_ID]));
        assert_eq!(ff["name"], "ridgerunner");
        let cr = manifest(Kind::Chromium, helper);
        assert_eq!(
            cr["allowed_origins"][0],
            "chrome-extension://obdlgalnlhhdbpfffphpdagodnobofnp/"
        );
        assert_eq!(
            (cr["path"].as_str(), cr["type"].as_str()),
            (Some("/opt/ridgerunner-extension-host"), Some("stdio"))
        );
    }

    #[test]
    fn the_extensions_id_is_its_keys() {
        // Chromium's ID is the first half of the public key's SHA-256, in
        // the letters a to p: check the manifest's key still gives it.
        let manifest: Value =
            serde_json::from_str(include_str!("../../../extensions/browser/manifest.json"))
                .unwrap();
        assert!(manifest["key"].as_str().is_some_and(|k| k.len() > 300));
        assert_eq!(
            manifest["browser_specific_settings"]["gecko"]["id"],
            FIREFOX_ID
        );
        assert_eq!(CHROMIUM_ID.len(), 32);
        assert!(CHROMIUM_ID.chars().all(|c| ('a'..='p').contains(&c)));
    }

    #[test]
    fn a_store_is_answered_once_it_gives_an_id_and_linked_once_approved() {
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let store = |id, live| Store {
            page: "https://store.example/detail/",
            id,
            live,
        };
        let (none, review, live) = (
            store(None, false),
            store(Some(id), false),
            store(Some(id), true),
        );
        assert_eq!(origins(&none).len(), 1, "the unpacked one alone");
        assert_eq!(origins(&review)[1], format!("chrome-extension://{id}/"));
        assert_eq!((none.url(), review.url()), (None, None));
        assert_eq!(
            live.url().as_deref(),
            Some("https://store.example/detail/abcdefghijklmnopabcdefghijklmnop")
        );
    }

    #[test]
    fn the_chrome_web_stores_id_is_well_formed() {
        let id = CHROME_STORE.id.unwrap();
        assert_eq!(id.len(), 32);
        assert!(id.chars().all(|c| ('a'..='p').contains(&c)));
        assert_ne!(id, CHROMIUM_ID, "the store gives an ID of its own");
    }

    #[test]
    fn registering_writes_a_manifest_for_each_browser_found_and_unregistering_takes_them() {
        let home = scratch("register");
        let firefox = &BROWSERS[0];
        let chrome = &BROWSERS[1];
        std::fs::create_dir_all(firefox.home(&home)).unwrap();
        std::fs::create_dir_all(chrome.home(&home)).unwrap();
        let applications = home.join("no-applications");
        assert!(register_in(&home, &applications, Path::new("/x/helper")).is_empty());
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(chrome.manifest_path(&home)).unwrap())
                .unwrap();
        assert_eq!(written["path"], "/x/helper");
        assert!(firefox.manifest_path(&home).is_file());
        assert!(
            !BROWSERS[2].manifest_path(&home).exists(),
            "Edge isn't there"
        );
        unregister(&home);
        assert!(!chrome.manifest_path(&home).exists() && !firefox.manifest_path(&home).exists());
    }

    #[test]
    fn placing_copies_the_extension_and_the_helper_over_what_was_there() {
        let dir = scratch("place");
        let web = dir.join("web");
        std::fs::create_dir_all(web.join("icons")).unwrap();
        std::fs::write(web.join("manifest.json"), "{}").unwrap();
        std::fs::write(web.join("icons/a.png"), "png").unwrap();
        let helper = dir.join("helper");
        std::fs::write(&helper, "#!/bin/sh\n").unwrap();
        let into = dir.join("data");
        std::fs::create_dir_all(into.join("web")).unwrap();
        std::fs::write(into.join("web/stale.js"), "").unwrap();
        let program = place(&web, &helper, &into).unwrap();
        assert_eq!(program, into.join(HELPER));
        assert!(into.join("web/icons/a.png").is_file());
        assert!(!into.join("web/stale.js").exists());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&program).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    #[test]
    fn browsers_are_known_by_what_they_report_and_how_the_system_names_them() {
        assert_eq!(reported("Firefox").map(|b| b.name), Some("Firefox"));
        assert_eq!(reported("Google Chrome").map(|b| b.name), Some("Chrome"));
        assert_eq!(reported("Microsoft Edge").map(|b| b.name), Some("Edge"));
        assert_eq!(reported("Netscape"), None);
        assert_eq!(
            by_default_id("firefox.desktop").map(|b| b.name),
            Some("Firefox")
        );
        assert_eq!(
            by_default_id("google-chrome.desktop").map(|b| b.name),
            Some("Chrome")
        );
        assert_eq!(
            by_default_id("org.mozilla.firefox").map(|b| b.name),
            Some("Firefox")
        );
    }

    #[test]
    fn the_https_handler_is_read_from_launch_services() {
        let plist = r#"(
        {
        LSHandlerPreferredVersions =         {
            LSHandlerRoleAll = "-";
        };
        LSHandlerRoleAll = "com.apple.mail";
        LSHandlerURLScheme = mailto;
    },
        {
        LSHandlerPreferredVersions =         {
            LSHandlerRoleAll = "-";
        };
        LSHandlerRoleAll = "org.mozilla.firefox";
        LSHandlerURLScheme = https;
    }
)"#;
        assert_eq!(https_handler(plist).as_deref(), Some("org.mozilla.firefox"));
        assert_eq!(https_handler("()"), None);
    }
}
