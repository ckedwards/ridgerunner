//! Entra external-browser handoff spike: does a sign-in handed to the system browser get past
//! Conditional Access, and can Ridgerunner catch the result on a loopback redirect?

mod detect;
mod loopback;

use std::process::{Command, ExitCode};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use url::Url;

const USAGE: &str = "\
usage:
  entra-handoff check <url> [--open] [--app <name>]
      Says whether the browser pane would hand <url> to the system browser, and opens it
      there with --open.

  entra-handoff login --client-id <id> [options]
      Signs in through the system browser and catches the redirect on 127.0.0.1.

      --tenant <t>           tenant id or domain (default: organizations)
      --redirect-host <h>    127.0.0.1 (default) or localhost, as the app registration has it
      --port <n>             loopback port (default: any free one)
      --login-hint <upn>     fills in the account in the sign-in page
      --app <name>           macOS: open in this browser, e.g. \"Microsoft Edge\", not the default
      --timeout <secs>       how long to wait for the redirect (default: 300)
      --no-redeem            stop at the code; don't exchange it for tokens
      --authority <url>      default: https://login.microsoftonline.com
      --opener <cmd>         run <cmd> <url> to open the page, in place of the browser
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("check") => check(&args[1..]),
        Some("login") => login(&args[1..]),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

/// The options after a command, as flags and `--name value` pairs, and any bare arguments.
struct Opts {
    pairs: Vec<(String, Option<String>)>,
    bare: Vec<String>,
}

const FLAGS: &[&str] = &["--open", "--no-redeem"];

impl Opts {
    fn parse(args: &[String]) -> Result<Opts, String> {
        let (mut pairs, mut bare) = (Vec::new(), Vec::new());
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if FLAGS.contains(&a.as_str()) {
                pairs.push((a.clone(), None));
            } else if a.starts_with("--") {
                let v = it.next().ok_or(format!("{a} needs a value\n\n{USAGE}"))?;
                pairs.push((a.clone(), Some(v.clone())));
            } else {
                bare.push(a.clone());
            }
        }
        Ok(Opts { pairs, bare })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| v.as_deref())
    }

    fn flag(&self, name: &str) -> bool {
        self.pairs.iter().any(|(k, _)| k == name)
    }
}

fn check(args: &[String]) -> Result<ExitCode, String> {
    let opts = Opts::parse(args)?;
    let [url] = opts.bare.as_slice() else {
        return Err(USAGE.to_owned());
    };
    let url = Url::parse(url).map_err(|e| format!("not a URL: {e}"))?;
    match detect::classify(&url) {
        detect::Verdict::SignIn { flow } => {
            println!("Entra sign-in: yes, {}", flow.describe());
            println!("The pane would stop this load and hand it to the system browser.");
            if opts.flag("--open") {
                open(url.as_str(), opts.get("--app"), None)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        detect::Verdict::Not(why) => {
            println!("Entra sign-in: no, {why}");
            Ok(ExitCode::from(1))
        }
    }
}

fn login(args: &[String]) -> Result<ExitCode, String> {
    let opts = Opts::parse(args)?;
    if !opts.bare.is_empty() {
        return Err(USAGE.to_owned());
    }
    let client_id = opts
        .get("--client-id")
        .ok_or(format!("--client-id is needed\n\n{USAGE}"))?;
    let tenant = opts.get("--tenant").unwrap_or("organizations");
    let authority = opts
        .get("--authority")
        .unwrap_or("https://login.microsoftonline.com")
        .trim_end_matches('/');
    let host = opts.get("--redirect-host").unwrap_or("127.0.0.1");
    if host != "127.0.0.1" && host != "localhost" {
        return Err("--redirect-host is 127.0.0.1 or localhost".to_owned());
    }
    let port: u16 = number(opts.get("--port"), 0)?;
    let timeout = Duration::from_secs(number(opts.get("--timeout"), 300)?);

    // 1. The listener, before anything can redirect to it.
    let listener = loopback::Listener::bind(port, host == "localhost")
        .map_err(|e| format!("can't listen on 127.0.0.1:{port}: {e}"))?;
    let redirect_uri = format!("http://{host}:{}", listener.port);
    let also = if listener.ipv6 { " and [::1]" } else { "" };
    step(
        1,
        &format!(
            "listening on 127.0.0.1{also}:{}, redirect URI {redirect_uri}",
            listener.port
        ),
    );

    // 2. The sign-in URL, with PKCE, as a native app's sign-in would build it.
    let verifier = random_b64(32);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_b64(16);
    let mut url = Url::parse(&format!("{authority}/{tenant}/oauth2/v2.0/authorize"))
        .map_err(|e| format!("bad --authority or --tenant: {e}"))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_mode", "query")
        .append_pair("scope", "openid profile offline_access")
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    if let Some(hint) = opts.get("--login-hint") {
        url.query_pairs_mut().append_pair("login_hint", hint);
    }
    match detect::classify(&url) {
        detect::Verdict::SignIn { flow } => step(
            2,
            &format!("the sign-in URL is an Entra sign-in: {}", flow.describe()),
        ),
        detect::Verdict::Not(why) => step(2, &format!("the sign-in URL isn't Entra's ({why})")),
    }

    // 3. The handoff.
    step(3, "opening it in the system browser");
    println!("    {url}");
    open(url.as_str(), opts.get("--app"), opts.get("--opener"))?;

    // 4. The redirect back.
    step(
        4,
        &format!(
            "waiting up to {}s for the browser to come back to {redirect_uri}",
            timeout.as_secs()
        ),
    );
    let Some(hit) = listener.wait(timeout) else {
        println!();
        println!("RESULT: no redirect in {}s.", timeout.as_secs());
        println!("  Look at the browser: an Entra error page there (\"You can't get there from");
        println!("  here\", AADSTS53000 and the like) means it stopped the sign-in rather than");
        println!("  redirect. Note the AADSTS code it shows.");
        return Ok(ExitCode::from(1));
    };
    step(5, &format!("redirect received from {}", hit.peer));

    if let Some(error) = hit.get("error") {
        let description = hit.get("error_description").unwrap_or("");
        println!("    error:             {error}");
        for line in description.lines() {
            println!("    error_description: {line}");
        }
        println!();
        let code = description
            .split(|c: char| !c.is_ascii_alphanumeric())
            .find(|w| w.starts_with("AADSTS"));
        println!(
            "RESULT: the loopback works, but Entra refused the sign-in{}.",
            code.map(|c| format!(" with {c}")).unwrap_or_default()
        );
        if code == Some("AADSTS53000") {
            println!("  AADSTS53000 is \"device not compliant\": the system browser didn't get");
            println!("  a device token either. Try --app \"Microsoft Edge\".");
        }
        return Ok(ExitCode::from(1));
    }
    let Some(code) = hit.get("code") else {
        return Err("the redirect had neither code nor error".to_owned());
    };
    if hit.get("state") != Some(state.as_str()) {
        println!();
        println!("RESULT: a redirect came back with the wrong state; not trusting it.");
        return Ok(ExitCode::from(1));
    }
    println!(
        "    an authorization code ({} characters), and the state matches",
        code.len()
    );

    if opts.flag("--no-redeem") {
        println!();
        println!("RESULT: PASS. Entra let the sign-in through in the system browser, and the");
        println!("  loopback listener caught the code. (Not redeemed, with --no-redeem.)");
        return Ok(ExitCode::SUCCESS);
    }

    // 6. The code for tokens, to show it is real. The tokens themselves are never printed.
    step(6, "redeeming the code for tokens");
    let token_url = format!("{authority}/{tenant}/oauth2/v2.0/token");
    let mut response = ureq::post(&token_url)
        .config()
        .http_status_as_error(false)
        .build()
        .send_form([
            ("client_id", client_id),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", &verifier),
            ("scope", "openid profile offline_access"),
        ])
        .map_err(|e| format!("token request failed: {e}"))?;
    let status = response.status();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("token response unreadable: {e}"))?;
    let json: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("token response isn't JSON: {e}"))?;
    if !status.is_success() {
        println!("    HTTP {status}");
        for key in ["error", "error_description"] {
            if let Some(v) = json.get(key).and_then(|v| v.as_str()) {
                println!("    {key}: {}", v.lines().next().unwrap_or(""));
            }
        }
        println!();
        println!("RESULT: the loopback caught the code, but redeeming it failed.");
        return Ok(ExitCode::from(1));
    }
    let got: Vec<&str> = ["id_token", "access_token", "refresh_token"]
        .into_iter()
        .filter(|k| json.get(*k).is_some())
        .collect();
    println!("    got: {}", got.join(", "));
    for (name, key) in [("id token", "id_token"), ("access token", "access_token")] {
        if let Some(claims) = json.get(key).and_then(|t| t.as_str()).and_then(jwt_claims) {
            println!("    {name} claims:");
            show_claims(&claims, key == "access_token");
        }
    }
    println!();
    println!("RESULT: PASS. Entra let the sign-in through in the system browser, the loopback");
    println!("  listener caught the code, and it redeemed for tokens.");
    Ok(ExitCode::SUCCESS)
}

fn step(n: u32, what: &str) {
    println!("[{n}] {what}");
}

fn number<T: std::str::FromStr>(s: Option<&str>, default: T) -> Result<T, String> {
    match s {
        None => Ok(default),
        Some(s) => s.parse().map_err(|_| format!("not a number: {s}")),
    }
}

fn random_b64(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("the OS gives random bytes");
    URL_SAFE_NO_PAD.encode(buf)
}

/// Opens `url` in the system browser, or in the named app on macOS, or with `opener`.
fn open(url: &str, app: Option<&str>, opener: Option<&str>) -> Result<(), String> {
    let mut cmd = if let Some(opener) = opener {
        let mut words = opener.split_whitespace();
        let mut cmd = Command::new(words.next().ok_or("--opener is empty")?);
        cmd.args(words);
        cmd
    } else if cfg!(target_os = "macos") {
        let mut cmd = Command::new("open");
        if let Some(app) = app {
            cmd.args(["-a", app]);
        }
        cmd
    } else {
        if app.is_some() {
            return Err("--app is for macOS".to_owned());
        }
        Command::new("xdg-open")
    };
    let status = cmd
        .arg(url)
        .status()
        .map_err(|e| format!("couldn't run {:?}: {e}", cmd.get_program()))?;
    if !status.success() {
        return Err(format!("{:?} failed: {status}", cmd.get_program()));
    }
    Ok(())
}

/// A JWT's payload, unverified: for showing what Entra put in it, not for trusting.
fn jwt_claims(token: &str) -> Option<serde_json::Value> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return None; // encrypted, or not a JWT
    }
    let payload = URL_SAFE_NO_PAD
        .decode(parts[1].trim_end_matches('='))
        .ok()?;
    serde_json::from_slice(&payload).ok()
}

/// The claims that say who signed in, through which app, and whether Entra knew the device.
/// `deviceid` is noted when absent only for the access token, where Entra puts it.
fn show_claims(claims: &serde_json::Value, note_device: bool) {
    const SHOWN: &[&str] = &[
        "aud",
        "tid",
        "preferred_username",
        "upn",
        "appid",
        "azp",
        "scp",
        "amr",
        "acrs",
        "deviceid",
        "exp",
    ];
    for key in SHOWN {
        match claims.get(*key) {
            Some(v) => println!("      {key}: {v}"),
            None if *key == "deviceid" && note_device => println!("      deviceid: (absent)"),
            None => {}
        }
    }
}
