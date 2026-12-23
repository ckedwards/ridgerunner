//! What the helper does with the cookies the extension sends: turns the
//! `cookies` API's objects into the pane's, and writes them into the pane's
//! jar in place of its own for the same sites, as `copy` did in
//! `experiments/github-cookie-handoff`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::cookie::{Cookie, SameSite, for_sites};
use crate::{github, ladybird};

/// A `cookies.Cookie` as Chrome and Firefox give it: `domain` with a leading
/// dot for a domain cookie, `expirationDate` in seconds (a fraction in
/// Chrome), none for a session cookie. Neither browser gives the creation
/// time, so it becomes `now_ms`.
pub fn from_extension(v: &Value, now_ms: i64) -> Result<Cookie, String> {
    let text = |key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("a cookie without {key}"))
    };
    let flag = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
    let name = text("name")?;
    let raw_domain = text("domain")?;
    let domain = raw_domain.trim_start_matches('.').to_ascii_lowercase();
    if domain.is_empty() {
        return Err(format!("{name}: an empty domain"));
    }
    // `hostOnly` is the browser's word for it; a leading dot says the same.
    let host_only = v
        .get("hostOnly")
        .and_then(Value::as_bool)
        .unwrap_or(!raw_domain.starts_with('.'));
    let same_site = match v.get("sameSite").and_then(Value::as_str) {
        Some("no_restriction") => SameSite::None,
        Some("lax") => SameSite::Lax,
        Some("strict") => SameSite::Strict,
        _ => SameSite::Default,
    };
    let expiry_ms = if flag("session") {
        None
    } else {
        v.get("expirationDate")
            .and_then(Value::as_f64)
            .map(|s| (s * 1000.0) as i64)
    };
    Ok(Cookie {
        name,
        value: text("value")?,
        domain,
        host_only,
        path: v
            .get("path")
            .and_then(Value::as_str)
            .filter(|p| p.starts_with('/'))
            .unwrap_or("/")
            .to_string(),
        secure: flag("secure"),
        http_only: flag("httpOnly"),
        same_site,
        expiry_ms,
        creation_ms: now_ms,
        last_access_ms: now_ms,
    })
}

pub struct Options {
    /// Refuse to write while a process holds the jar open (the app running).
    pub check_closed: bool,
    pub dry_run: bool,
}

#[derive(Debug)]
pub struct Outcome {
    pub removed: usize,
    pub written: Vec<String>,
    /// Cookies sent that a request to none of the sites carries, left out.
    pub ignored: usize,
    /// The pane's jar as it was before the first handoff, kept once.
    pub backup: PathBuf,
    pub backup_made: bool,
    /// For github.com: the accounts the switcher holds after the merge.
    pub github_accounts: Option<usize>,
}

/// The name of the one backup kept: the jar as it was before the first
/// handoff, so later handoffs don't pile up copies of it.
pub fn backup_path(db: &Path) -> PathBuf {
    db.with_file_name("Ladybird.db.before-cookie-extension")
}

/// Replaces the pane's cookies for `sites` with `sent`, keeping the pane's
/// GitHub accounts after the browser's in the account switcher.
pub fn write(
    profile: &Path,
    sites: &[String],
    sent: Vec<Cookie>,
    o: &Options,
) -> Result<Outcome, String> {
    if sites.is_empty() {
        return Err("no site named".into());
    }
    let total = sent.len();
    let mut from: Vec<Cookie> = sent
        .into_iter()
        .filter(|c| sites.iter().any(|s| c.applies_to(s)))
        .collect();
    let ignored = total - from.len();
    if from.is_empty() {
        return Err(format!(
            "the browser has no cookies for {}: sign in there first",
            sites.join(", ")
        ));
    }

    let db = ladybird::database(profile);
    let mut conn = ladybird::open(&db)?;
    if o.check_closed
        && !o.dry_run
        && let Some(holders) = ladybird::holders(&db)
        && !holders.is_empty()
    {
        return Err(format!(
            "Ridgerunner is running ({} holds its cookie jar): quit it, then send again",
            holders.join(", ")
        ));
    }
    let existing = ladybird::cookies(&conn)?;
    let remove = for_sites(&existing, sites);

    let mut github_accounts = None;
    if sites.iter().any(|s| s == github::SITE) {
        let is_saved = |c: &Cookie| c.name == github::SAVED && c.applies_to(github::SITE);
        let ours = remove.iter().find(|c| is_saved(c));
        match (from.iter_mut().find(|c| is_saved(c)), ours) {
            (Some(theirs), Some(ours)) => {
                theirs.value = github::merge_saved(&theirs.value, &ours.value)
            }
            (None, Some(ours)) => from.push((*ours).clone()),
            _ => {}
        }
        github_accounts = from
            .iter()
            .find(|c| is_saved(c))
            .map(|c| github::parse_saved(&c.value).entries.len());
    }

    let backup = backup_path(&db);
    let mut outcome = Outcome {
        removed: remove.len(),
        written: from.iter().map(|c| c.name.clone()).collect(),
        ignored,
        backup: backup.clone(),
        backup_made: false,
        github_accounts,
    };
    if o.dry_run {
        return Ok(outcome);
    }
    if !backup.exists() {
        conn.execute("VACUUM INTO ?1", [backup.to_string_lossy()])
            .map_err(|e| format!("backing up to {}: {e}", backup.display()))?;
        outcome.backup_made = true;
    }
    ladybird::replace(&mut conn, &remove, &from)?;
    Ok(outcome)
}

/// Takes the pane's cookies for `sites` out of its jar, so a test starts
/// with the pane signed out of them. Backs the jar up first, as `write` does,
/// if nothing has yet. Returns the names removed.
pub fn clear(profile: &Path, sites: &[String], check_closed: bool) -> Result<Vec<String>, String> {
    if sites.is_empty() {
        return Err("name the sites with --site".into());
    }
    let db = ladybird::database(profile);
    let mut conn = ladybird::open(&db)?;
    if check_closed
        && let Some(holders) = ladybird::holders(&db)
        && !holders.is_empty()
    {
        return Err(format!(
            "Ridgerunner is running ({} holds its cookie jar): quit it first",
            holders.join(", ")
        ));
    }
    let existing = ladybird::cookies(&conn)?;
    let remove = for_sites(&existing, sites);
    let backup = backup_path(&db);
    if !remove.is_empty() && !backup.exists() {
        conn.execute("VACUUM INTO ?1", [backup.to_string_lossy()])
            .map_err(|e| format!("backing up to {}: {e}", backup.display()))?;
    }
    ladybird::replace(&mut conn, &remove, &[])?;
    Ok(remove.iter().map(|c| c.name.clone()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cookie::sample;
    use serde_json::json;

    const NOW: i64 = 1_766_000_000_000;

    /// `cookies.getAll`'s objects as Chrome gives them (Firefox's are the
    /// same, with `firstPartyDomain` and `partitionKey` besides).
    fn chrome(name: &str, domain: &str, extra: Value) -> Value {
        let mut v = json!({
            "name": name, "value": format!("v-{name}"), "domain": domain,
            "hostOnly": !domain.starts_with('.'), "path": "/", "secure": true,
            "httpOnly": true, "sameSite": "lax", "session": false,
            "expirationDate": 1_800_000_000.25, "storeId": "0"
        });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    #[test]
    fn the_cookies_apis_objects_become_the_panes() {
        let c = from_extension(&chrome("user_session", "github.com", json!({})), NOW).unwrap();
        assert_eq!(c.domain, "github.com");
        assert!(c.host_only && c.secure && c.http_only);
        assert_eq!(c.same_site, SameSite::Lax);
        assert_eq!(c.expiry_ms, Some(1_800_000_000_250));
        assert_eq!(c.creation_ms, NOW);

        let d = from_extension(
            &chrome(
                "rtFa",
                ".sharepoint.com",
                json!({"sameSite": "no_restriction", "httpOnly": false}),
            ),
            NOW,
        )
        .unwrap();
        assert_eq!((d.domain.as_str(), d.host_only), ("sharepoint.com", false));
        assert_eq!(d.same_site, SameSite::None);
        assert!(!d.http_only);

        let s = from_extension(
            &chrome(
                "_gh_sess",
                "github.com",
                json!({"session": true, "sameSite": "unspecified"}),
            ),
            NOW,
        )
        .unwrap();
        assert_eq!(s.expiry_ms, None);
        assert_eq!(s.same_site, SameSite::Default);

        assert!(from_extension(&json!({"name": "x"}), NOW).is_err());
    }

    fn profile(name: &str, pane: &[Cookie]) -> PathBuf {
        let dir = crate::tests::scratch(name);
        let db = ladybird::database(&dir);
        ladybird::tests::fixture(&db);
        let mut conn = ladybird::open(&db).unwrap();
        ladybird::replace(&mut conn, &[], pane).unwrap();
        dir
    }

    fn pane(dir: &Path) -> Vec<Cookie> {
        let conn = ladybird::open(&ladybird::database(dir)).unwrap();
        ladybird::cookies(&conn).unwrap()
    }

    const RUN: Options = Options {
        check_closed: false,
        dry_run: false,
    };

    #[test]
    fn a_handoff_replaces_the_sites_cookies_and_keeps_the_rest() {
        let mut personal = sample("user_session", "github.com");
        personal.value = "personal".into();
        let mut saved = sample(github::SAVED, "github.com");
        saved.value = "1%3Apersonal".into();
        let other = sample("SID", ".google.com");
        let dir = profile(
            "handoff-github",
            &[personal, saved, other.clone(), sample("tz", "github.com")],
        );

        let mut emu = sample("user_session", "github.com");
        emu.value = "emu".into();
        let mut theirs = sample(github::SAVED, "github.com");
        theirs.value = "2%3Aemu".into();
        let stray = sample("FedAuth", "contoso.sharepoint.com");
        let sent = vec![emu, theirs, sample("logged_in", ".github.com"), stray];
        let out = write(&dir, &["github.com".into()], sent, &RUN).unwrap();
        assert_eq!(out.removed, 3);
        assert_eq!(out.ignored, 1, "SharePoint's cookie wasn't asked for");
        assert_eq!(out.github_accounts, Some(2));
        assert!(out.backup_made && out.backup.is_file());

        let after = pane(&dir);
        let value = |n: &str| after.iter().find(|c| c.name == n).map(|c| c.value.as_str());
        assert_eq!(value("user_session"), Some("emu"));
        assert_eq!(value(github::SAVED), Some("2%3Aemu%2C1%3Apersonal"));
        assert_eq!(value("tz"), None, "the pane's own cookies for the site go");
        assert!(after.contains(&other), "other sites' cookies stay");
        assert_eq!(value("FedAuth"), None);

        // A second handoff keeps the first backup.
        let again = write(
            &dir,
            &["github.com".into()],
            vec![sample("user_session", "github.com")],
            &RUN,
        )
        .unwrap();
        assert!(!again.backup_made);
        let conn = ladybird::open(&again.backup).unwrap();
        let first = ladybird::cookies(&conn).unwrap();
        assert!(first.iter().any(|c| c.value == "personal"));
    }

    #[test]
    fn sharepoint_takes_the_hosts_and_the_parent_domains_cookies() {
        let dir = profile("handoff-sharepoint", &[]);
        let sent = vec![
            sample("FedAuth", "contoso.sharepoint.com"),
            sample("rtFa", ".sharepoint.com"),
            sample("FedAuth", "fabrikam.sharepoint.com"),
        ];
        let out = write(&dir, &["contoso.sharepoint.com".into()], sent, &RUN).unwrap();
        assert_eq!(out.written, ["FedAuth", "rtFa"]);
        assert_eq!(out.ignored, 1, "another tenant's session stays out");
        assert_eq!(out.github_accounts, None);
        assert_eq!(pane(&dir).len(), 2);
    }

    #[test]
    fn clear_takes_out_only_the_sites_cookies() {
        let other = sample("SID", ".google.com");
        let dir = profile(
            "handoff-clear",
            &[
                sample("user_session", "github.com"),
                sample("logged_in", ".github.com"),
                sample("FedAuth", "contoso.sharepoint.com"),
                sample("rtFa", ".sharepoint.com"),
                other.clone(),
            ],
        );
        let sites = ["github.com".into(), "contoso.sharepoint.com".into()];
        let mut gone = clear(&dir, &sites, false).unwrap();
        gone.sort();
        assert_eq!(gone, ["FedAuth", "logged_in", "rtFa", "user_session"]);
        assert_eq!(pane(&dir), vec![other]);
        let db = ladybird::database(&dir);
        let conn = ladybird::open(&backup_path(&db)).unwrap();
        assert_eq!(
            ladybird::cookies(&conn).unwrap().len(),
            5,
            "backed up first"
        );
        assert!(clear(&dir, &sites, false).unwrap().is_empty());
    }

    #[test]
    fn its_own_hold_on_the_jar_doesnt_count_as_the_app() {
        let dir = profile("handoff-held", &[]);
        let db = ladybird::database(&dir);
        let _open = ladybird::open(&db).unwrap();
        if let Some(holders) = ladybird::holders(&db) {
            assert!(holders.is_empty(), "{holders:?}");
        }
        let check = Options {
            check_closed: true,
            dry_run: false,
        };
        let sent = vec![sample("user_session", "github.com")];
        write(&dir, &["github.com".into()], sent, &check).unwrap();
    }

    #[test]
    fn a_dry_run_changes_nothing_and_nothing_sent_is_refused() {
        let dir = profile("handoff-dry", &[sample("tz", "github.com")]);
        let dry = Options {
            check_closed: true,
            dry_run: true,
        };
        let sent = vec![sample("user_session", "github.com")];
        let out = write(&dir, &["github.com".into()], sent, &dry).unwrap();
        assert_eq!((out.removed, out.backup_made), (1, false));
        assert_eq!(pane(&dir), vec![sample("tz", "github.com")]);
        assert!(!out.backup.exists());

        let err = write(&dir, &["github.com".into()], vec![], &RUN).unwrap_err();
        assert!(err.contains("sign in there first"), "{err}");
    }
}
