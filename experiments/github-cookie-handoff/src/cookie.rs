//! A cookie as both browsers keep it, and which cookies belong to a site.

/// Ladybird's `HTTP::Cookie::SameSite`, whose numbers it stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    Default = 0,
    None = 1,
    Strict = 2,
    Lax = 3,
}

impl SameSite {
    pub fn from_ladybird(n: i64) -> Self {
        match n {
            1 => SameSite::None,
            2 => SameSite::Strict,
            3 => SameSite::Lax,
            _ => SameSite::Default,
        }
    }

    /// Firefox's `nsICookie` numbers: 0 none, 1 lax, 2 strict. Anything else
    /// (an "unset" value in some versions) is the default.
    pub fn from_firefox(n: i64) -> Self {
        match n {
            0 => SameSite::None,
            1 => SameSite::Lax,
            2 => SameSite::Strict,
            _ => SameSite::Default,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            SameSite::Default => "default",
            SameSite::None => "none",
            SameSite::Strict => "strict",
            SameSite::Lax => "lax",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Without a leading dot.
    pub domain: String,
    /// Set without a Domain attribute: sent to `domain` only, not to its
    /// subdomains.
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    /// Milliseconds since the epoch; none for a session cookie, which lasts
    /// until the browser closes.
    pub expiry_ms: Option<i64>,
    pub creation_ms: i64,
    pub last_access_ms: i64,
}

impl Cookie {
    /// What makes a cookie the same cookie in Ladybird's table: its primary
    /// key, less the partition, which is always empty here.
    pub fn key(&self) -> (&str, &str, bool, &str) {
        (&self.name, &self.domain, self.host_only, &self.path)
    }

    /// Whether a request to `site` (a host) carries this cookie.
    pub fn applies_to(&self, site: &str) -> bool {
        let site = site.to_ascii_lowercase();
        let domain = self.domain.to_ascii_lowercase();
        if site == domain {
            return true;
        }
        // A domain cookie goes to subdomains too, but never one set on a bare
        // suffix such as `com`, which no browser accepts.
        !self.host_only && domain.contains('.') && site.ends_with(&format!(".{domain}"))
    }
}

/// The cookies a request to any of `sites` carries.
pub fn for_sites<'a>(cookies: &'a [Cookie], sites: &[String]) -> Vec<&'a Cookie> {
    cookies
        .iter()
        .filter(|c| sites.iter().any(|s| c.applies_to(s)))
        .collect()
}

/// Turns a host as Firefox and Netscape store it (`.github.com` for a domain
/// cookie, `github.com` for a host-only one) into a domain and the flag.
pub fn split_host(host: &str) -> (String, bool) {
    match host.strip_prefix('.') {
        Some(domain) => (domain.to_ascii_lowercase(), false),
        None => (host.to_ascii_lowercase(), true),
    }
}

/// A date for people: `2027-01-05 23:43 UTC`.
pub fn format_ms(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

// Howard Hinnant's days-to-civil.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
pub fn sample(name: &str, host: &str) -> Cookie {
    let (domain, host_only) = split_host(host);
    Cookie {
        name: name.into(),
        value: format!("value-of-{name}"),
        domain,
        host_only,
        path: "/".into(),
        secure: true,
        http_only: true,
        same_site: SameSite::Lax,
        expiry_ms: Some(1_800_000_000_000),
        creation_ms: 1_700_000_000_000,
        last_access_ms: 1_700_000_000_000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_only_cookie_goes_to_its_host_alone() {
        let c = sample("user_session", "github.com");
        assert!(c.applies_to("github.com"));
        assert!(c.applies_to("GitHub.com"));
        assert!(!c.applies_to("gist.github.com"));
        assert!(!c.applies_to("notgithub.com"));
    }

    #[test]
    fn a_domain_cookie_goes_to_subdomains() {
        let c = sample("rtFa", ".sharepoint.com");
        assert!(c.applies_to("contoso.sharepoint.com"));
        assert!(c.applies_to("sharepoint.com"));
        assert!(!c.applies_to("evilsharepoint.com"));
        let tld = sample("x", ".com");
        assert!(!tld.applies_to("github.com"));
    }

    #[test]
    fn dates_read_as_utc() {
        assert_eq!(format_ms(0), "1970-01-01 00:00 UTC");
        assert_eq!(format_ms(1_798_761_600_000), "2027-01-01 00:00 UTC");
        assert_eq!(format_ms(32_503_680_000_000), "3000-01-01 00:00 UTC");
    }
}
