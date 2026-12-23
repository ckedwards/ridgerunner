//! GitHub's own cookies: who is signed in, and the account switcher's list.
//!
//! `user_session` (and `__Host-user_session_same_site`, its SameSite=Strict
//! twin) holds the session token of the account in use. `saved_user_sessions`
//! holds `<user id>:<session token>` for each account the switcher offers,
//! percent-encoded. `dotcom_user` names the account in use and `logged_in`
//! says `yes`; neither authenticates anything.

use crate::cookie::Cookie;

pub const SITE: &str = "github.com";
pub const SAVED: &str = "saved_user_sessions";

/// The accounts in a `saved_user_sessions` value, and the separator between
/// them, if it had more than one.
#[derive(Debug, PartialEq, Eq)]
pub struct Saved {
    pub entries: Vec<(String, String)>,
    pub separator: Option<String>,
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

pub fn parse_saved(value: &str) -> Saved {
    let decoded = percent_decode(value);
    let mut entries = Vec::new();
    let mut separator = None;
    let mut rest = decoded.as_str();
    while !rest.is_empty() {
        let end = rest
            .find(|c: char| !(is_token_char(c) || c == ':'))
            .unwrap_or(rest.len());
        if let Some((id, token)) = rest[..end].split_once(':')
            && !id.is_empty()
            && id.chars().all(|c| c.is_ascii_digit())
            && !token.is_empty()
        {
            entries.push((id.to_string(), token.to_string()));
        }
        let after = &rest[end..];
        let sep_len = after
            .find(|c: char| is_token_char(c) || c == ':')
            .unwrap_or(after.len());
        if sep_len > 0 && separator.is_none() {
            separator = Some(after[..sep_len].to_string());
        }
        rest = &after[sep_len..];
    }
    Saved { entries, separator }
}

/// The accounts of `first`, then those of `second` it lacks, as one value,
/// written as GitHub (Rails) writes it: `:` and the separator percent-encoded.
pub fn merge_saved(first: &str, second: &str) -> String {
    let a = parse_saved(first);
    let b = parse_saved(second);
    let separator = a
        .separator
        .clone()
        .or(b.separator.clone())
        .unwrap_or_else(|| ",".into());
    let mut entries = a.entries;
    for (id, token) in b.entries {
        if !entries.iter().any(|(i, _)| *i == id) {
            entries.push((id, token));
        }
    }
    let joined = entries
        .iter()
        .map(|(id, token)| format!("{id}:{token}"))
        .collect::<Vec<_>>()
        .join(&separator);
    percent_encode(&joined)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(n) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(n);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if is_token_char(c) || c == '.' || c == '~' {
            out.push(c);
        } else {
            let mut buf = [0; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// A user name with all but the first letter of each part hidden, so output
/// pasted elsewhere doesn't name the account: `mona_contoso` is `m***_c***`.
pub fn mask(name: &str) -> String {
    name.split('_')
        .map(|part| match part.chars().next() {
            Some(c) => format!("{c}***"),
            None => String::new(),
        })
        .collect::<Vec<_>>()
        .join("_")
}

/// Who a jar's GitHub cookies sign in, for people: never a token.
pub fn describe(cookies: &[&Cookie]) -> Vec<String> {
    let find = |name: &str| cookies.iter().find(|c| c.name == name);
    let mut lines = Vec::new();
    let user = find("dotcom_user").map(|c| c.value.as_str());
    lines.push(match user {
        Some(u) => format!(
            "account in use: {} ({})",
            mask(u),
            if u.contains('_') {
                "an Enterprise Managed User's name, `handle_shortcode`"
            } else {
                "no `_shortcode`: a personal account"
            }
        ),
        None => "account in use: none (no dotcom_user)".into(),
    });
    lines.push(format!(
        "logged_in: {}",
        find("logged_in")
            .map(|c| c.value.as_str())
            .unwrap_or("(absent)")
    ));
    let session = find("user_session");
    lines.push(match session {
        Some(c) => format!(
            "user_session: present, {}",
            match c.expiry_ms {
                Some(ms) => format!("expires {}", crate::cookie::format_ms(ms)),
                None => "a session cookie".into(),
            }
        ),
        None => "user_session: absent, so not signed in".into(),
    });
    if let Some(saved) = find(SAVED) {
        let parsed = parse_saved(&saved.value);
        let active = session
            .map(|s| parsed.entries.iter().any(|(_, t)| *t == s.value))
            .unwrap_or(false);
        lines.push(format!(
            "{SAVED}: {} account(s){}; the one in use is {}among them",
            parsed.entries.len(),
            match &parsed.separator {
                Some(sep) => format!(", separated by {sep:?}"),
                None => String::new(),
            },
            if active { "" } else { "not " }
        ));
    } else {
        lines.push(format!("{SAVED}: absent"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_one_account() {
        let saved = parse_saved("111%3Aabc_DEF-123");
        assert_eq!(saved.entries, vec![("111".into(), "abc_DEF-123".into())]);
        assert_eq!(saved.separator, None);
    }

    #[test]
    fn reads_several_whatever_the_separator() {
        for raw in [
            "111%3Aaaa%2C222%3Abbb",
            "111:aaa,222:bbb",
            "111%3Aaaa%20222%3Abbb",
        ] {
            let saved = parse_saved(raw);
            assert_eq!(saved.entries.len(), 2, "{raw}");
            assert_eq!(saved.entries[1], ("222".into(), "bbb".into()));
        }
    }

    #[test]
    fn merging_puts_the_first_jars_accounts_first_once_each() {
        let merged = merge_saved("222%3Aemu", "111%3Apersonal%2C222%3Astale");
        assert_eq!(merged, "222%3Aemu%2C111%3Apersonal");
        assert_eq!(merge_saved("222%3Aemu", ""), "222%3Aemu");
    }

    #[test]
    fn masks_names() {
        assert_eq!(mask("mona_contoso"), "m***_c***");
        assert_eq!(mask("octocat"), "o***");
    }

    #[test]
    fn describes_without_tokens() {
        let mut session = crate::cookie::sample("user_session", "github.com");
        session.value = "secret-token".into();
        let mut saved = crate::cookie::sample(SAVED, "github.com");
        saved.value = "222%3Asecret-token".into();
        let mut user = crate::cookie::sample("dotcom_user", ".github.com");
        user.value = "mona_contoso".into();
        let lines = describe(&[&session, &saved, &user]).join("\n");
        assert!(!lines.contains("secret"), "{lines}");
        assert!(!lines.contains("contoso"), "{lines}");
        assert!(
            lines.contains("1 account(s); the one in use is among them"),
            "{lines}"
        );
    }
}
