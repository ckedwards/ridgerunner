//! The cookie handoff's setting and setup: the Ridgerunner extension's files
//! and its helper, put where they outlive an update and registered with the
//! browsers while it's on; which browsers have the extension connected; and
//! the cookies the extension sends, as lines for the pane's jar; and where
//! the browser starts a sign-in, from the user's own file. A page tab
//! runs each handoff (`page_tab::strip`). See "Cookie handoff" in
//! `docs/design/pages.md`.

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

/// The sites whose pages that load as a 404 offer no handoff, for the page
/// tabs.
#[derive(Clone, Default)]
pub struct Quiet(pub std::collections::BTreeSet<String>);

impl Global for Quiet {}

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

/// The page of steps to add the extension to `browser`: from its store once
/// it's listed there, else unpacked from the folder the page is in.
pub fn steps_url(browser: &str) -> Option<String> {
    let folder = crate::state::extension_dir()?.join("web");
    let store = BROWSERS
        .iter()
        .find(|b| b.name == browser)
        .and_then(|b| b.store.url());
    Some(steps(&folder, browser, store.as_deref()))
}

fn steps(folder: &Path, browser: &str, store: Option<&str>) -> String {
    let mut url = format!("file://{}/setup.html?browser={browser}", folder.display());
    if let Some(store) = store {
        url.extend(["&store=", store]);
    }
    url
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

/// The sign-in starts set in Settings, for the page tabs: for pages whose
/// sign-in request doesn't name one, the page a browser signs in from, by
/// the start of the pages' address, such as
/// `https://github.com/example-org/` to
/// `https://github.com/enterprises/example/sso`.
#[derive(Clone, Default)]
pub struct Starts(pub std::collections::BTreeMap<String, String>);

impl Global for Starts {}

/// Where the browser starts the sign-in for `wanted`: the start of the
/// longest address in `starts` that `wanted` begins with.
pub fn start_for(
    starts: &std::collections::BTreeMap<String, String>,
    wanted: &str,
) -> Option<String> {
    starts
        .iter()
        .filter(|(pages, _)| wanted.starts_with(pages.as_str()))
        .max_by_key(|(pages, _)| pages.len())
        .map(|(_, start)| start.clone())
}

/// A start as typed in Settings, checked: both web addresses.
pub fn check_start(pages: &str, start: &str) -> Result<(String, String), String> {
    let (pages, start) = (pages.trim(), start.trim());
    for url in [pages, start] {
        let ok = url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "https" | "http"));
        if !ok {
            let url = if url.is_empty() {
                "An empty field"
            } else {
                url
            };
            return Err(format!(
                "{url} isn't a web address, such as https://github.com/"
            ));
        }
    }
    Ok((pages.to_string(), start.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_starts_where_the_longest_address_the_page_begins_with_says() {
        let starts = [
            ("https://github.com/", "https://github.com/login"),
            (
                "https://github.com/example-org/",
                "https://github.com/enterprises/example/sso",
            ),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .into();
        let start = |wanted| start_for(&starts, wanted);
        assert_eq!(
            start("https://github.com/example-org/api/pull/42").as_deref(),
            Some("https://github.com/enterprises/example/sso")
        );
        assert_eq!(
            start("https://github.com/rust-lang/rust").as_deref(),
            Some("https://github.com/login")
        );
        assert_eq!(start("https://app.example.com/"), None);
        assert!(check_start("github.com", "https://github.com/login").is_err());
        assert!(check_start("https://github.com/", "").is_err());
        assert_eq!(
            check_start(" https://github.com/ ", "https://github.com/login").unwrap(),
            (
                "https://github.com/".into(),
                "https://github.com/login".into()
            )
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
    fn the_steps_name_the_browser_and_its_store_once_listed() {
        let folder = Path::new("/data/web");
        assert_eq!(
            steps(folder, "Edge", None),
            "file:///data/web/setup.html?browser=Edge"
        );
        assert_eq!(
            steps(folder, "Edge", Some("https://store.example/detail/abc")),
            "file:///data/web/setup.html?browser=Edge&store=https://store.example/detail/abc"
        );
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
            cookie("user_session", "other", "github.com"),
            cookie(github::SAVED, "2%3Aother", "github.com"),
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
                .starts_with("saved_user_sessions=2%3Aother%2C1%3Apersonal;"),
            "{}",
            saved.1
        );
        assert!(lines.iter().all(|(url, _)| url == "https://github.com/"));
    }

    #[test]
    fn another_site_is_carried_as_it_is() {
        let sent = vec![
            cookie("session", "a", "app.example.com"),
            cookie("shared", "b", ".example.com"),
        ];
        assert!(!wants_saved_accounts(&sent, "app.example.com"));
        let lines = lines(sent, "app.example.com", None);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].1.contains("Domain=example.com"));
    }
}
