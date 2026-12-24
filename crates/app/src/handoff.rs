//! The cookie handoff's setting and setup: the Ridgerunner extension's files
//! and its helper, put where they outlive an update and registered with the
//! browsers while it's on; which browsers have the extension connected; and
//! the cookies the extension sends, as lines for the pane's jar; and where
//! the browser starts a sign-in, from the user's own file. A page tab
//! runs each handoff (`page_tab::strip`). See "Cookie handoff" in
//! `docs/design.md`.

use std::path::{Path, PathBuf};

use extension::cookie::Cookie;
use extension::github;
use extension::install::{self, BROWSERS, Browser};
use extension::link::{self, Helper};
use gpui::Global;

/// Whether the cookie handoff is on, for the page tabs.
#[derive(Clone, Copy, Default)]
pub struct Enabled(pub bool);

impl Global for Enabled {}

/// The extension's folder and the helper as the app carries them:
/// `RIDGERUNNER_EXTENSION_DIR` (scripts/install-from-source.sh sets it), the
/// release it runs from, or, built from source, the repository's
/// `extensions/browser/` and the helper built beside the app.
fn shipped() -> Result<(PathBuf, PathBuf), String> {
    let carried = std::env::var_os("RIDGERUNNER_EXTENSION_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| browser::bundled("extension"));
    if let Some(dir) = carried {
        return Ok((dir.join("web"), dir.join(install::HELPER)));
    }
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/browser");
    let helper = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(install::HELPER);
    if !helper.is_file() {
        return Err(format!(
            "No {} beside the app: build it with cargo build -p extension",
            install::HELPER
        ));
    }
    Ok((web, helper))
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "No home folder".into())
}

/// Turns it on: the files put in place, the helper told this app is the one
/// it answers, and the helper registered with each browser found. Blocks on
/// the file system.
pub fn turn_on() -> Result<(), String> {
    let (web, helper) = shipped()?;
    let dir = crate::state::extension_dir().ok_or("No folder for the extension")?;
    let helper = install::place(&web, &helper, &dir)?;
    let app = std::env::current_exe().map_err(|e| e.to_string())?;
    install::allow(&dir, &app)?;
    let failed = install::register(&home()?, &helper);
    match failed.first() {
        None => Ok(()),
        Some((name, e)) => Err(format!("Couldn't register with {name}: {e}")),
    }
}

/// Turns it off: the browsers' manifests taken away, so the extension can't
/// start the helper. The files stay, as an unpacked extension points at them.
pub fn turn_off() {
    if let Ok(home) = home() {
        install::unregister(&home);
    }
}

/// The extension's folder, as the user adds it to a browser.
pub fn extension_folder() -> Option<PathBuf> {
    Some(crate::state::extension_dir()?.join("web"))
}

/// A browser found on the machine, and whether the extension is connected in
/// it now.
#[derive(Clone, Debug, PartialEq)]
pub struct BrowserState {
    pub name: &'static str,
    pub connected: bool,
}

/// The browsers found, with the extension's state in each. Blocks briefly on
/// the helpers' sockets.
pub fn browsers() -> Vec<BrowserState> {
    let helpers = link::helpers();
    let home = home().unwrap_or_default();
    BROWSERS
        .iter()
        .filter(|b| b.present(&home))
        .map(|b| BrowserState {
            name: b.name,
            connected: helpers
                .iter()
                .any(|h| install::reported(&h.browser) == Some(b)),
        })
        .collect()
}

/// The helper a handoff goes through: with more than one browser connected,
/// the system's default browser if it's one of them, else the one connected
/// longest.
pub fn choose(helpers: Vec<Helper>, default: Option<&'static Browser>) -> Option<Helper> {
    let by_default = default.and_then(|d| {
        helpers
            .iter()
            .find(|h| install::reported(&h.browser) == Some(d))
            .cloned()
    });
    by_default.or_else(|| helpers.into_iter().max_by_key(|h| h.up_secs))
}

/// The helper to use now, and its browser's name. Blocks briefly.
pub fn helper() -> Option<(Helper, &'static str)> {
    let helper = choose(link::helpers(), install::default_browser())?;
    let name = install::reported(&helper.browser).map_or("your browser", |b| b.name);
    Some((helper, name))
}

/// Brings `name`'s windows to the front, as the extension can't from the
/// background on macOS.
pub fn raise(name: &str) {
    if cfg!(target_os = "macos")
        && let Some(id) = BROWSERS
            .iter()
            .find(|b| b.name == name)
            .map(|b| b.bundle_id())
    {
        let _ = std::process::Command::new("open").args(["-b", id]).spawn();
    }
}

/// Whether the account switcher's list is among `cookies` for `site`: then
/// the pane's own list is wanted, to keep its accounts in it.
pub fn wants_saved_accounts(cookies: &[Cookie], site: &str) -> bool {
    site == github::SITE && cookies.iter().any(is_saved)
}

fn is_saved(c: &Cookie) -> bool {
    c.name == github::SAVED && c.applies_to(github::SITE)
}

/// The cookies for the pane's jar, each its URL and `Set-Cookie` line: those a
/// request to `site` carries, with GitHub's account list keeping the pane's
/// accounts (`pane_saved`) after the browser's.
pub fn lines(
    mut cookies: Vec<Cookie>,
    site: &str,
    pane_saved: Option<&str>,
) -> Vec<(String, String)> {
    cookies.retain(|c| c.applies_to(site));
    if let Some(ours) = pane_saved.filter(|v| !v.is_empty())
        && let Some(theirs) = cookies.iter_mut().find(|c| is_saved(c))
    {
        theirs.value = github::merge_saved(&theirs.value, ours);
    }
    cookies.iter().map(|c| c.set_cookie(site)).collect()
}

/// The user's file of sign-in starts, `cookie-handoff.yaml` beside the
/// files of commands: for pages whose sign-in request doesn't name one, the
/// page a browser signs in from, by the start of the pages' address.
///
/// ```yaml
/// starts:
///   https://github.com/contoso-emu/: https://github.com/enterprises/contoso/sso
/// ```
pub const STARTS: &str = "cookie-handoff.yaml";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Starts {
    #[serde(default)]
    starts: std::collections::BTreeMap<String, String>,
}

/// Where the browser starts the sign-in for `wanted`, from the user's file:
/// None with no file or no address in it that `wanted` starts with. Blocks
/// on the file system.
pub fn start_for(wanted: &str) -> Result<Option<String>, String> {
    let Some(path) = crate::commands::config_dir().map(|d| d.join(STARTS)) else {
        return Ok(None);
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => start_in(&text, wanted).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The start in a file of them for `wanted`: the longest address it starts
/// with wins.
fn start_in(text: &str, wanted: &str) -> Result<Option<String>, String> {
    let starts = serde_saphyr::from_str::<Option<Starts>>(text)
        .map_err(|e| {
            e.to_string()
                .lines()
                .next()
                .unwrap_or("not YAML")
                .to_string()
        })?
        .map(|s| s.starts)
        .unwrap_or_default();
    for (pages, start) in &starts {
        for url in [pages, start] {
            let ok = url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "https" | "http"));
            if !ok {
                return Err(format!("{url} isn't a web address"));
            }
        }
    }
    Ok(starts
        .into_iter()
        .filter(|(pages, _)| wanted.starts_with(pages.as_str()))
        .max_by_key(|(pages, _)| pages.len())
        .map(|(_, start)| start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_starts_where_the_longest_address_the_page_begins_with_says() {
        let file = "starts:\n  https://github.com/: https://github.com/login\n  https://github.com/contoso-emu/: https://github.com/enterprises/contoso/sso\n";
        let start = |wanted| start_in(file, wanted).unwrap();
        assert_eq!(
            start("https://github.com/contoso-emu/api/pull/42").as_deref(),
            Some("https://github.com/enterprises/contoso/sso")
        );
        assert_eq!(
            start("https://github.com/rust-lang/rust").as_deref(),
            Some("https://github.com/login")
        );
        assert_eq!(start("https://contoso.sharepoint.com/"), None);
        assert_eq!(start_in("", "https://github.com/").unwrap(), None);
        assert!(start_in("starts:\n  github.com: https://github.com/login\n", "x").is_err());
        assert!(
            start_in("start: {}\n", "x").is_err(),
            "a misspelled key says so"
        );
    }
    use extension::cookie::SameSite;

    fn cookie(name: &str, value: &str, domain: &str) -> Cookie {
        Cookie {
            name: name.into(),
            value: value.into(),
            domain: domain.trim_start_matches('.').into(),
            host_only: !domain.starts_with('.'),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: SameSite::Lax,
            expiry_ms: None,
        }
    }

    fn helper(browser: &str, up_secs: u64) -> Helper {
        Helper {
            socket: PathBuf::from(format!("/s/{browser}.sock")),
            pid: 1,
            browser: browser.into(),
            up_secs,
        }
    }

    #[test]
    fn the_default_browser_is_chosen_else_the_one_up_longest() {
        let both = || vec![helper("Firefox", 10), helper("Google Chrome", 99)];
        let firefox = BROWSERS.iter().find(|b| b.name == "Firefox");
        assert_eq!(choose(both(), firefox).unwrap().browser, "Firefox");
        assert_eq!(choose(both(), None).unwrap().browser, "Google Chrome");
        let edge = BROWSERS.iter().find(|b| b.name == "Edge");
        assert_eq!(choose(both(), edge).unwrap().browser, "Google Chrome");
        assert_eq!(choose(Vec::new(), firefox), None);
    }

    #[test]
    fn githubs_accounts_keep_the_panes_after_the_browsers() {
        let sent = vec![
            cookie("user_session", "emu", "github.com"),
            cookie(github::SAVED, "2%3Aemu", "github.com"),
            cookie("logged_in", "yes", ".github.com"),
            cookie("stray", "x", "gist.github.com"),
        ];
        assert!(wants_saved_accounts(&sent, "github.com"));
        let lines = lines(sent, "github.com", Some("1%3Apersonal"));
        assert_eq!(lines.len(), 3, "a cookie for another host is left out");
        let saved = lines
            .iter()
            .find(|(_, l)| l.starts_with(github::SAVED))
            .unwrap();
        assert!(
            saved
                .1
                .starts_with("saved_user_sessions=2%3Aemu%2C1%3Apersonal;"),
            "{}",
            saved.1
        );
        assert!(lines.iter().all(|(url, _)| url == "https://github.com/"));
    }

    #[test]
    fn another_site_is_carried_as_it_is() {
        let sent = vec![
            cookie("FedAuth", "a", "contoso.sharepoint.com"),
            cookie("rtFa", "b", ".sharepoint.com"),
        ];
        assert!(!wants_saved_accounts(&sent, "contoso.sharepoint.com"));
        let lines = lines(sent, "contoso.sharepoint.com", None);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].1.contains("Domain=sharepoint.com"));
    }
}
