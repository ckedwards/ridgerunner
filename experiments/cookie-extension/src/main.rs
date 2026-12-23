//! `cookie-host`: the native messaging helper of the cookie handoff
//! extension, and the commands to install it, watch it and ask it for a
//! handoff. See the README.

mod cookie;
mod framing;
mod github;
mod handoff;
mod host;
mod install;
mod ladybird;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::json;

use crate::cookie::{Cookie, for_sites, format_ms};

const USAGE: &str = "\
cookie-host: hands a site's session from your browser to Ridgerunner's pane

  cookie-host install [--browser NAME]… [--extension-id ID]
      registers the helper with each browser found (firefox, chrome, chromium,
      edge, brave), or the ones named
  cookie-host install --dir DIR --kind chromium|firefox
      registers it in one folder, such as a Chromium --user-data-dir
  cookie-host uninstall [--browser NAME]… | --dir DIR --kind …
  cookie-host status
      the helpers running (one per browser whose extension is connected)
  cookie-host ask PAGE [--sign-in URL] [--site HOST]… [--browser NAME] [--dry-run] [--timeout SECS]
      gets the pane signed in to PAGE, the page wanted: the extension tests it
      with the browser's cookies, sends them if it passes, and otherwise opens
      URL (the site's sign-in start; default PAGE), tests PAGE as pages
      settle, and sends once it passes. HOST defaults to PAGE's host
  cookie-host clear --site HOST…
      takes the pane's cookies for the sites out of its jar (app closed), so a
      test starts signed out of them
  cookie-host pane [--site HOST]…
      what the pane's jar holds for the sites: names and flags, no values
  cookie-host restore [BACKUP]
      puts the pane's jar back as it was before the first handoff

Run by a browser (its arguments an extension's origin or a manifest's path),
it serves the extension on stdin and stdout. RIDGERUNNER_PANE_PROFILE picks
another pane profile, for commands and for the helper a browser starts.";

#[derive(Default)]
struct Options {
    positional: Vec<String>,
    browsers: Vec<String>,
    sites: Vec<String>,
    dir: Option<PathBuf>,
    kind: Option<install::Kind>,
    extension_id: Option<String>,
    sign_in: Option<String>,
    dry_run: bool,
    timeout: u64,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options {
        timeout: 600,
        ..Default::default()
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{a} needs a value"))
        };
        match a.as_str() {
            "--browser" => o.browsers.push(value()?.to_ascii_lowercase()),
            "--site" => o.sites.push(value()?.to_ascii_lowercase()),
            "--dir" => o.dir = Some(PathBuf::from(value()?)),
            "--kind" => {
                o.kind = Some(match value()?.as_str() {
                    "chromium" | "chrome" => install::Kind::Chromium,
                    "firefox" => install::Kind::Firefox,
                    k => return Err(format!("--kind is chromium or firefox, not {k}")),
                })
            }
            "--extension-id" => o.extension_id = Some(value()?),
            "--sign-in" => o.sign_in = Some(value()?),
            "--dry-run" => o.dry_run = true,
            "--timeout" => o.timeout = value()?.parse().map_err(|_| "--timeout takes seconds")?,
            "-h" | "--help" => return Err(USAGE.into()),
            s if s.starts_with("--") => return Err(format!("unknown option {s}\n\n{USAGE}")),
            s => o.positional.push(s.to_string()),
        }
    }
    Ok(o)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Chrome passes the extension's origin; Firefox the manifest's path, then
    // the extension's ID.
    if args
        .first()
        .is_some_and(|a| a.starts_with("chrome-extension://") || a.ends_with(".json"))
    {
        return ExitCode::from(host::run(&args) as u8);
    }
    let Some((command, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let result = parse(rest).and_then(|o| match command.as_str() {
        "install" => install(&o, true),
        "uninstall" => install(&o, false),
        "status" => status(),
        "ask" => ask(&o),
        "pane" => pane(&o),
        "clear" => clear(&o),
        "restore" => restore(&o),
        _ => Err(USAGE.into()),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn install(o: &Options, add: bool) -> Result<(), String> {
    let helper = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|e| format!("the helper's own path: {e}"))?;
    let id = o.extension_id.as_deref();
    let mut targets: Vec<(String, install::Kind, PathBuf)> = Vec::new();
    if let Some(dir) = &o.dir {
        let kind = o
            .kind
            .ok_or("--dir needs --kind chromium or --kind firefox")?;
        targets.push((
            dir.display().to_string(),
            kind,
            install::hosts_dir(dir, kind),
        ));
    } else {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("no HOME")?);
        for b in install::BROWSERS {
            let named = o.browsers.iter().any(|n| n == b.name);
            if !o.browsers.is_empty() && !named {
                continue;
            }
            if !named && !b.present(&home) {
                continue;
            }
            targets.push((b.name.to_string(), b.kind, b.hosts_dir(&home)));
        }
        if let Some(unknown) = o
            .browsers
            .iter()
            .find(|n| !install::BROWSERS.iter().any(|b| b.name == n.as_str()))
        {
            return Err(format!("no browser called {unknown}"));
        }
    }
    if targets.is_empty() {
        return Err("found no browser to register with: name one with --browser".into());
    }
    if o.dir.is_none() && o.browsers.is_empty() {
        println!("(a browser missing below can be named: install --browser firefox)");
    }
    for (name, kind, dir) in targets {
        let path = dir.join(format!("{}.json", install::HOST));
        if add {
            install::write_manifest(&dir, &install::manifest(kind, &helper, id))?;
            println!("{name}: {}", path.display());
        } else if path.exists() {
            std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("{name}: removed {}", path.display());
        }
    }
    if add {
        println!(
            "\nThe manifests name {} as the helper: rebuild in place, don't move it.",
            helper.display()
        );
    }
    Ok(())
}

fn status() -> Result<(), String> {
    let helpers = host::helpers();
    if helpers.is_empty() {
        println!(
            "No helper is running: no browser has the extension connected.\nLog: {}",
            host::log_path().display()
        );
        return Ok(());
    }
    for (_, s) in helpers {
        println!(
            "pid {}: {}, connected {} s, last message {} s ago{}",
            s["pid"],
            s["browser"].as_str().unwrap_or("?"),
            s["up_secs"],
            s["idle_secs"],
            if s["heartbeat"].as_bool() == Some(true) {
                ", heartbeat on"
            } else {
                ""
            }
        );
    }
    println!("Log: {}", host::log_path().display());
    Ok(())
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

fn ask(o: &Options) -> Result<(), String> {
    let [url] = o.positional.as_slice() else {
        return Err("ask takes one URL: the page the pane should get to".into());
    };
    let sign_in = o.sign_in.as_deref().unwrap_or(url);
    let sites = if o.sites.is_empty() {
        vec![host_of(url).ok_or_else(|| format!("{url} has no host"))?]
    } else {
        o.sites.clone()
    };
    let helpers = host::helpers();
    let chosen = helpers
        .iter()
        .find(|(_, s)| {
            let b = s["browser"].as_str().unwrap_or("").to_ascii_lowercase();
            o.browsers.is_empty() || o.browsers.iter().any(|n| b.contains(n.as_str()))
        })
        .ok_or("no helper is running for that browser: is the extension loaded and connected? (cookie-host status)")?;
    println!(
        "Asking {} to hand off {} for {}…",
        chosen.1["browser"].as_str().unwrap_or("?"),
        url,
        sites.join(", ")
    );
    println!(
        "If the browser isn't signed in, it opens {sign_in}: sign in there, and the tab closes \
         once {url} opens with its cookies."
    );
    let reply = host::request(
        &chosen.0,
        &json!({"type": "ask", "url": sign_in, "check": url, "sites": sites, "dry_run": o.dry_run}),
        Duration::from_secs(o.timeout),
    )?;
    if reply["ok"].as_bool() != Some(true) {
        return Err(format!(
            "The handoff failed: {}",
            reply["error"].as_str().unwrap_or("?")
        ));
    }
    let names: Vec<&str> = reply["written"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    println!(
        "{} {} cookies: {}\nreplaced {} of the pane's{}",
        if o.dry_run { "Would write" } else { "Wrote" },
        names.len(),
        names.join(", "),
        reply["removed"],
        if reply["backup_made"].as_bool() == Some(true) {
            format!(
                "\nthe jar as it was is in {}",
                reply["backup"].as_str().unwrap_or("?")
            )
        } else {
            String::new()
        }
    );
    Ok(())
}

fn pane(o: &Options) -> Result<(), String> {
    let sites = if o.sites.is_empty() {
        vec![github::SITE.to_string()]
    } else {
        o.sites.clone()
    };
    let db = ladybird::database(&host::pane_profile()?);
    let conn = ladybird::open(&db)?;
    let all = ladybird::cookies(&conn)?;
    let cookies = for_sites(&all, &sites);
    println!(
        "{}: {} cookies for {}",
        db.display(),
        cookies.len(),
        sites.join(", ")
    );
    print_cookies(&cookies);
    let gh: Vec<&Cookie> = cookies
        .iter()
        .copied()
        .filter(|c| c.applies_to(github::SITE))
        .collect();
    for line in github::describe(&gh) {
        println!("  → {line}");
    }
    Ok(())
}

fn clear(o: &Options) -> Result<(), String> {
    let profile = host::pane_profile()?;
    let gone = handoff::clear(&profile, &o.sites, true)?;
    let db = ladybird::database(&profile);
    if gone.is_empty() {
        println!(
            "{} holds no cookies for {}",
            db.display(),
            o.sites.join(", ")
        );
    } else {
        println!(
            "Removed {} cookies for {} from {}: {}\nthe jar as it was before this spike is in {}",
            gone.len(),
            o.sites.join(", "),
            db.display(),
            gone.join(", "),
            handoff::backup_path(&db).display()
        );
    }
    Ok(())
}

fn print_cookies(cookies: &[&Cookie]) {
    let mut sorted = cookies.to_vec();
    sorted.sort_by(|a, b| (&a.domain, &a.name).cmp(&(&b.domain, &b.name)));
    for c in sorted {
        let mut flags = vec![if c.host_only { "host-only" } else { "domain" }];
        if c.secure {
            flags.push("Secure");
        }
        if c.http_only {
            flags.push("HttpOnly");
        }
        println!(
            "  {:<32} {}{:<20} {:<28} SameSite={:<7} {:>4} bytes  {}",
            c.name,
            if c.host_only { "" } else { "." },
            c.domain,
            flags.join(","),
            c.same_site.name(),
            c.value.len(),
            c.expiry_ms
                .map(format_ms)
                .unwrap_or_else(|| "session".into())
        );
    }
}

fn restore(o: &Options) -> Result<(), String> {
    let db = ladybird::database(&host::pane_profile()?);
    let backup = match o.positional.as_slice() {
        [] => handoff::backup_path(&db),
        [b] => PathBuf::from(b),
        _ => return Err("restore takes at most one backup".into()),
    };
    for note in ladybird::check_closed(&db)? {
        eprintln!("note: {note}");
    }
    ladybird::restore(&backup, &db)?;
    println!("Put {} back as {}", backup.display(), db.display());
    if backup == handoff::backup_path(&db) {
        std::fs::remove_file(&backup).map_err(|e| format!("{}: {e}", backup.display()))?;
        println!("and removed it, so the next handoff keeps a fresh one");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test.
    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("cookie-host-test-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_urls_host() {
        assert_eq!(
            host_of("https://github.com/enterprises/contoso/sso").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            host_of("https://App.Example.com:443/sites/x?y").as_deref(),
            Some("app.example.com")
        );
        assert_eq!(host_of("github.com"), None);
    }
}
