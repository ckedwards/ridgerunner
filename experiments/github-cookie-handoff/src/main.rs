//! Copies a site's session from Firefox's cookies into the browser pane's
//! Ladybird profile, with the app closed: the cheapest test of whether a
//! sign-in finished in the system browser can open the site in the pane.
//! See README.md.

mod cookie;
mod firefox;
mod github;
mod ladybird;

use std::path::PathBuf;
use std::process::ExitCode;

use cookie::{Cookie, for_sites, format_ms};
use firefox::Jar;

const USAGE: &str = "\
usage:
  cookie-handoff inspect [options]   what each browser holds for the sites (never a value)
  cookie-handoff copy [options]      replace the pane's cookies for the sites with Firefox's
  cookie-handoff restore <backup> [--ladybird-profile <dir>] [--force]

options:
  --site <host>              a site whose cookies count, again for more (default: github.com)
  --firefox-profile <dir>    default: the profile Firefox opens, from its profiles.ini
  --container <id>           a Multi-Account Containers jar (userContextId) instead of the default one
  --ladybird-profile <dir>   default: the app's, as crates/app/src/state.rs places it
  --no-merge                 copy: don't keep the pane's other GitHub accounts in saved_user_sessions
  --dry-run                  copy: say what would change, change nothing
  --force                    copy, restore: even if a process holds the pane's database open";

#[derive(Default)]
struct Options {
    sites: Vec<String>,
    firefox_profile: Option<PathBuf>,
    container: Option<u32>,
    ladybird_profile: Option<PathBuf>,
    no_merge: bool,
    dry_run: bool,
    force: bool,
    positional: Vec<String>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--site" => o.sites.push(value("--site")?.to_ascii_lowercase()),
            "--firefox-profile" => o.firefox_profile = Some(value("--firefox-profile")?.into()),
            "--container" => {
                o.container = Some(
                    value("--container")?
                        .parse()
                        .map_err(|_| "--container takes a number".to_string())?,
                )
            }
            "--ladybird-profile" => o.ladybird_profile = Some(value("--ladybird-profile")?.into()),
            "--no-merge" => o.no_merge = true,
            "--dry-run" => o.dry_run = true,
            "--force" => o.force = true,
            "-h" | "--help" => return Err(String::new()),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            _ => o.positional.push(arg.clone()),
        }
    }
    if o.sites.is_empty() {
        o.sites.push(github::SITE.into());
    }
    Ok(o)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    let result = parse(rest).and_then(|o| match command.as_str() {
        "inspect" => inspect(&o),
        "copy" => copy(&o),
        "restore" => restore(&o),
        _ => Err(format!("unknown command {command}")),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if e.is_empty() {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn firefox_profile(o: &Options) -> Result<PathBuf, String> {
    if let Some(p) = &o.firefox_profile {
        return Ok(p.clone());
    }
    let root = firefox::root().ok_or("no Firefox profiles.ini found; pass --firefox-profile")?;
    let profiles = firefox::profiles(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    println!("Firefox profiles in {}:", root.display());
    for p in &profiles {
        println!(
            "  {} {} ({})",
            if p.default { "*" } else { " " },
            p.name,
            p.path.display()
        );
    }
    profiles
        .into_iter()
        .find(|p| p.default)
        .map(|p| p.path)
        .ok_or_else(|| "profiles.ini lists no profile; pass --firefox-profile".into())
}

fn ladybird_profile(o: &Options) -> Result<PathBuf, String> {
    o.ladybird_profile
        .clone()
        .or_else(ladybird::default_profile)
        .ok_or_else(|| "no HOME; pass --ladybird-profile".into())
}

/// Every cookie of Firefox's profile, persistent and session, by jar.
fn firefox_cookies(profile: &std::path::Path) -> Result<Vec<firefox::JarCookie>, String> {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let scratch =
        std::env::temp_dir().join(format!("cookie-handoff-{}-{call}", std::process::id()));
    std::fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&scratch, std::fs::Permissions::from_mode(0o700));
    }
    let persistent = firefox::persistent_cookies(profile, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    let mut cookies = persistent?;
    println!(
        "Firefox profile {}: {} persistent cookies",
        profile.display(),
        cookies.len()
    );
    match firefox::session_store(profile) {
        Some(store) => match firefox::session_cookies(&store) {
            Ok(session) => {
                println!(
                    "  and {} session cookies, from {}",
                    session.len(),
                    store.display()
                );
                // A cookie in both is the persistent one.
                for (jar, c) in session {
                    if !cookies.iter().any(|(j, p)| *j == jar && p.key() == c.key()) {
                        cookies.push((jar, c));
                    }
                }
            }
            Err(e) => println!("  no session cookies: {e}"),
        },
        None => println!("  no session store, so no session cookies"),
    }
    Ok(cookies)
}

fn jar(o: &Options) -> Jar {
    match o.container {
        Some(0) | None => Jar::Default,
        Some(id) => Jar::Container(id),
    }
}

fn print_cookies(cookies: &[&Cookie]) {
    let mut sorted: Vec<&&Cookie> = cookies.iter().collect();
    sorted.sort_by(|a, b| (&a.domain, &a.name).cmp(&(&b.domain, &b.name)));
    for c in sorted {
        let mut flags = Vec::new();
        if c.host_only {
            flags.push("host-only");
        }
        if c.secure {
            flags.push("secure");
        }
        if c.http_only {
            flags.push("httponly");
        }
        println!(
            "    {:<32} {:<26} {:<4} {:<26} samesite={:<7} {:<24} value: {} bytes",
            c.name,
            c.domain,
            c.path,
            flags.join(","),
            c.same_site.name(),
            match c.expiry_ms {
                Some(ms) => format!("expires {}", format_ms(ms)),
                None => "session".into(),
            },
            c.value.len()
        );
    }
}

fn inspect(o: &Options) -> Result<(), String> {
    let wanted = jar(o);
    match firefox_profile(o).and_then(|p| firefox_cookies(&p)) {
        Ok(all) => {
            let mut jars: Vec<Jar> = all.iter().map(|(j, _)| *j).collect();
            jars.sort_by_key(|j| match j {
                Jar::Default => 0,
                Jar::Container(id) => *id as i64 + 1,
            });
            jars.dedup();
            for j in jars {
                let cookies: Vec<Cookie> = all
                    .iter()
                    .filter(|(jj, _)| *jj == j)
                    .map(|(_, c)| c.clone())
                    .collect();
                let site_cookies = for_sites(&cookies, &o.sites);
                if site_cookies.is_empty() {
                    continue;
                }
                println!(
                    "\n  Firefox, {} jar{}: {} cookies for {}",
                    j.describe(),
                    if j == wanted {
                        " (the one copy takes)"
                    } else {
                        ""
                    },
                    site_cookies.len(),
                    o.sites.join(", ")
                );
                print_cookies(&site_cookies);
                describe_sites(o, &site_cookies);
            }
        }
        Err(e) => println!("Firefox: {e}"),
    }

    let profile = ladybird_profile(o)?;
    let db = ladybird::database(&profile);
    println!("\nThe pane's profile: {}", db.display());
    let conn = ladybird::open(&db)?;
    let cookies = ladybird::cookies(&conn)?;
    let site_cookies = for_sites(&cookies, &o.sites);
    println!(
        "  {} cookies, {} for {}",
        cookies.len(),
        site_cookies.len(),
        o.sites.join(", ")
    );
    print_cookies(&site_cookies);
    describe_sites(o, &site_cookies);
    Ok(())
}

fn describe_sites(o: &Options, cookies: &[&Cookie]) {
    if o.sites.iter().any(|s| s == github::SITE) {
        let gh: Vec<&Cookie> = cookies
            .iter()
            .copied()
            .filter(|c| c.applies_to(github::SITE))
            .collect();
        for line in github::describe(&gh) {
            println!("    → {line}");
        }
    }
}

fn check_not_held(db: &std::path::Path, force: bool) -> Result<(), String> {
    match ladybird::holders(db) {
        Some(holders) if !holders.is_empty() && !force => Err(format!(
            "{} is open in {} (the app is running?): quit Ridgerunner first, or pass --force",
            db.display(),
            holders.join(", ")
        )),
        Some(_) => Ok(()),
        None => {
            println!("(no lsof to check that the app is closed: make sure it is)");
            Ok(())
        }
    }
}

fn copy(o: &Options) -> Result<(), String> {
    let wanted = jar(o);
    let profile = firefox_profile(o)?;
    let all = firefox_cookies(&profile)?;
    let mut from: Vec<Cookie> = all
        .into_iter()
        .filter(|(j, _)| *j == wanted)
        .map(|(_, c)| c)
        .collect();
    from.retain(|c| o.sites.iter().any(|s| c.applies_to(s)));
    if from.is_empty() {
        return Err(format!(
            "Firefox's {} jar has no cookies for {}: sign in there first",
            wanted.describe(),
            o.sites.join(", ")
        ));
    }
    let github = o.sites.iter().any(|s| s == github::SITE);
    if github && !from.iter().any(|c| c.name == "user_session") {
        println!(
            "warning: Firefox has no user_session for github.com, so isn't signed in to GitHub"
        );
    }

    let db = ladybird::database(&ladybird_profile(o)?);
    let mut conn = ladybird::open(&db)?;
    if !o.dry_run {
        check_not_held(&db, o.force)?;
    }
    let existing = ladybird::cookies(&conn)?;
    let remove = for_sites(&existing, &o.sites);

    if github && !o.no_merge {
        let ours = remove
            .iter()
            .find(|c| c.name == github::SAVED && c.applies_to(github::SITE));
        if let Some(ours) = ours {
            match from
                .iter_mut()
                .find(|c| c.name == github::SAVED && c.applies_to(github::SITE))
            {
                Some(theirs) => {
                    let before = github::parse_saved(&theirs.value).entries.len();
                    theirs.value = github::merge_saved(&theirs.value, &ours.value);
                    let after = github::parse_saved(&theirs.value).entries.len();
                    println!(
                        "saved_user_sessions: Firefox's {before} account(s), then {} more of the pane's",
                        after - before
                    );
                }
                None => {
                    println!("saved_user_sessions: Firefox has none; keeping the pane's");
                    from.push((*ours).clone());
                }
            }
        }
    }

    println!(
        "\nIn {}:\n  removing {} cookies for {}",
        db.display(),
        remove.len(),
        o.sites.join(", ")
    );
    let refs: Vec<&Cookie> = from.iter().collect();
    println!(
        "  writing {} from Firefox's {} jar:",
        from.len(),
        wanted.describe()
    );
    print_cookies(&refs);
    if github {
        for line in github::describe(&refs) {
            println!("    → {line}");
        }
    }
    if o.dry_run {
        println!("\n--dry-run: nothing changed");
        return Ok(());
    }
    let saved = ladybird::backup(&conn, &db)?;
    ladybird::replace(&mut conn, &remove, &from)?;
    println!(
        "\nDone. The pane's jar as it was is in\n  {}\nto put it back, with the app closed:\n  cookie-handoff restore '{}'",
        saved.display(),
        saved.display()
    );
    Ok(())
}

fn restore(o: &Options) -> Result<(), String> {
    let [backup] = o.positional.as_slice() else {
        return Err("restore takes the backup's path, as copy printed it".into());
    };
    let db = ladybird::database(&ladybird_profile(o)?);
    check_not_held(&db, o.force)?;
    ladybird::restore(std::path::Path::new(backup), &db)?;
    println!("Put {backup} back as {}", db.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test.
    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("cookie-handoff-test-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn opts(args: &[&str]) -> Options {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    /// Firefox's profile and the pane's, as the copy finds them.
    fn profiles(name: &str) -> (PathBuf, PathBuf) {
        let dir = scratch(name);
        let ff = dir.join("firefox");
        std::fs::create_dir_all(ff.join("sessionstore-backups")).unwrap();
        firefox::tests::fixture(&ff.join("cookies.sqlite"));
        std::fs::write(
            ff.join("sessionstore-backups/recovery.jsonlz4"),
            firefox::tests::store_fixture(),
        )
        .unwrap();
        let lb = dir.join("ladybird");
        let conn = ladybird::tests::fixture(&ladybird::database(&lb));
        let mut personal = cookie::sample("user_session", "github.com");
        personal.value = "personal-token".into();
        let mut saved = cookie::sample(github::SAVED, "github.com");
        saved.value = "111%3Apersonal-token".into();
        let mut stale = cookie::sample("_gh_sess", "github.com");
        stale.expiry_ms = None;
        let other = cookie::sample("_ga", ".example.org");
        let mut conn = conn;
        ladybird::replace(&mut conn, &[], &[personal, saved, stale, other]).unwrap();
        (ff, lb)
    }

    fn pane(lb: &std::path::Path) -> Vec<Cookie> {
        let conn = ladybird::open(&ladybird::database(lb)).unwrap();
        ladybird::cookies(&conn).unwrap()
    }

    fn value<'a>(cookies: &'a [Cookie], name: &str) -> &'a str {
        &cookies.iter().find(|c| c.name == name).unwrap().value
    }

    #[test]
    fn copy_brings_the_session_and_keeps_the_other_account() {
        let (ff, lb) = profiles("copy");
        let o = opts(&[
            "--firefox-profile",
            ff.to_str().unwrap(),
            "--ladybird-profile",
            lb.to_str().unwrap(),
            "--force",
        ]);
        copy(&o).unwrap();
        let after = pane(&lb);
        assert_eq!(value(&after, "user_session"), "emu-token");
        assert_eq!(value(&after, "__Host-user_session_same_site"), "emu-token");
        assert_eq!(value(&after, "dotcom_user"), "mona_contoso");
        // The session cookie came from the session store, over the pane's own.
        assert_eq!(value(&after, "_gh_sess"), "rails-session");
        assert_eq!(
            value(&after, github::SAVED),
            "222%3Aemu-token%2C111%3Apersonal-token"
        );
        // Other sites' cookies, and other jars' and sites' in Firefox, stay out of it.
        assert!(after.iter().any(|c| c.name == "_ga"));
        assert!(
            !after
                .iter()
                .any(|c| c.value == "other-token" || c.name == "FedAuth")
        );
        let backups: Vec<_> = std::fs::read_dir(lb.join("data"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .contains("before-cookie-copy")
            })
            .collect();
        assert_eq!(backups.len(), 1);

        // And restore puts the personal session back.
        let o = opts(&[
            "--ladybird-profile",
            lb.to_str().unwrap(),
            "--force",
            backups[0].path().to_str().unwrap(),
        ]);
        restore(&o).unwrap();
        assert_eq!(value(&pane(&lb), "user_session"), "personal-token");
    }

    #[test]
    fn no_merge_and_containers_and_dry_runs() {
        let (ff, lb) = profiles("variants");
        let base = |extra: &[&str]| {
            let mut args = vec![
                "--firefox-profile",
                ff.to_str().unwrap(),
                "--ladybird-profile",
                lb.to_str().unwrap(),
                "--force",
            ];
            args.extend_from_slice(extra);
            opts(&args)
        };
        copy(&base(&["--dry-run"])).unwrap();
        assert_eq!(value(&pane(&lb), "user_session"), "personal-token");

        copy(&base(&["--container", "2"])).unwrap();
        let after = pane(&lb);
        assert_eq!(value(&after, "user_session"), "other-token");
        // Firefox's container jar has no saved_user_sessions, so the pane's stays.
        assert_eq!(value(&after, github::SAVED), "111%3Apersonal-token");

        copy(&base(&["--no-merge"])).unwrap();
        assert_eq!(value(&pane(&lb), github::SAVED), "222%3Aemu-token");
    }

    #[test]
    fn copies_another_sites_cookies() {
        let (ff, lb) = profiles("sharepoint");
        copy(&opts(&[
            "--site",
            "contoso.sharepoint.com",
            "--firefox-profile",
            ff.to_str().unwrap(),
            "--ladybird-profile",
            lb.to_str().unwrap(),
            "--force",
        ]))
        .unwrap();
        let after = pane(&lb);
        let fed = after.iter().find(|c| c.name == "FedAuth").unwrap();
        assert!(fed.host_only && fed.domain == "contoso.sharepoint.com");
        let rt = after.iter().find(|c| c.name == "rtFa").unwrap();
        assert!(!rt.host_only && rt.domain == "sharepoint.com");
        assert_eq!(rt.same_site, cookie::SameSite::None);
        // GitHub's are left alone.
        assert_eq!(value(&after, "user_session"), "personal-token");
    }
}
