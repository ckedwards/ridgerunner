//! A cookie as the extension reads it from the user's browser, and the
//! `Set-Cookie` line that gives the pane's jar the same one.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    /// Not said: the browser's default.
    Default,
    None,
    Strict,
    Lax,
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
    /// Milliseconds since the epoch; none for a session cookie.
    pub expiry_ms: Option<i64>,
}

impl Cookie {
    /// A `cookies.Cookie` as Chrome and Firefox give it: `domain` with a
    /// leading dot for a domain cookie, `expirationDate` in seconds (with a
    /// fraction in Chrome), none for a session cookie.
    pub fn from_extension(v: &Value) -> Result<Self, String> {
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
        })
    }

    /// Whether a request to `site` (a host) carries this cookie.
    pub fn applies_to(&self, site: &str) -> bool {
        let site = site.to_ascii_lowercase();
        if site == self.domain {
            return true;
        }
        // Never one on a bare suffix such as `com`, which no browser takes.
        !self.host_only && self.domain.contains('.') && site.ends_with(&format!(".{}", self.domain))
    }

    /// The URL a response that set this cookie came from, on `site` when the
    /// cookie applies to it, and the `Set-Cookie` line it carried.
    pub fn set_cookie(&self, site: &str) -> (String, String) {
        let host = if self.applies_to(site) {
            site.to_ascii_lowercase()
        } else {
            self.domain.clone()
        };
        let mut line = format!("{}={}; Path={}", self.name, self.value, self.path);
        if !self.host_only {
            line.push_str(&format!("; Domain={}", self.domain));
        }
        if let Some(ms) = self.expiry_ms {
            line.push_str(&format!("; Expires={}", http_date(ms)));
        }
        if self.secure {
            line.push_str("; Secure");
        }
        if self.http_only {
            line.push_str("; HttpOnly");
        }
        match self.same_site {
            SameSite::Default => {}
            SameSite::None => line.push_str("; SameSite=None"),
            SameSite::Strict => line.push_str("; SameSite=Strict"),
            SameSite::Lax => line.push_str("; SameSite=Lax"),
        }
        (format!("https://{host}/"), line)
    }
}

/// A time as HTTP writes it: `Fri, 01 Jan 2027 00:00:00 GMT`.
pub fn http_date(ms: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{}, {d:02} {} {y:04} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(m - 1) as usize],
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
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

#[cfg(test)]
pub(crate) fn sample(name: &str, host: &str) -> Cookie {
    let (domain, host_only) = match host.strip_prefix('.') {
        Some(d) => (d.to_string(), false),
        None => (host.to_string(), true),
    };
    Cookie {
        name: name.into(),
        value: format!("value-of-{name}"),
        domain,
        host_only,
        path: "/".into(),
        secure: true,
        http_only: true,
        same_site: SameSite::Lax,
        expiry_ms: Some(1_798_761_600_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
    fn the_cookies_apis_objects_are_read() {
        let c = Cookie::from_extension(&chrome("user_session", "github.com", json!({}))).unwrap();
        assert_eq!(c.domain, "github.com");
        assert!(c.host_only && c.secure && c.http_only);
        assert_eq!(c.same_site, SameSite::Lax);
        assert_eq!(c.expiry_ms, Some(1_800_000_000_250));

        let d = Cookie::from_extension(&chrome(
            "sso",
            ".example.com",
            json!({"sameSite": "no_restriction", "httpOnly": false}),
        ))
        .unwrap();
        assert_eq!((d.domain.as_str(), d.host_only), ("example.com", false));
        assert_eq!(d.same_site, SameSite::None);

        let s = Cookie::from_extension(&chrome(
            "_gh_sess",
            "github.com",
            json!({"session": true, "sameSite": "unspecified"}),
        ))
        .unwrap();
        assert_eq!((s.expiry_ms, s.same_site), (None, SameSite::Default));

        assert!(Cookie::from_extension(&json!({"name": "x"})).is_err());
    }

    #[test]
    fn a_host_only_cookie_goes_to_its_host_alone() {
        let c = sample("user_session", "github.com");
        assert!(c.applies_to("github.com") && c.applies_to("GitHub.com"));
        assert!(!c.applies_to("gist.github.com") && !c.applies_to("notgithub.com"));
        let d = sample("sso", ".example.com");
        assert!(d.applies_to("app.example.com") && d.applies_to("example.com"));
        assert!(!d.applies_to("evilexample.com"));
        assert!(!sample("x", ".com").applies_to("github.com"));
    }

    #[test]
    fn each_becomes_the_line_its_server_would_have_sent() {
        let (url, line) = sample("user_session", "github.com").set_cookie("github.com");
        assert_eq!(url, "https://github.com/");
        assert_eq!(
            line,
            "user_session=value-of-user_session; Path=/; Expires=Fri, 01 Jan 2027 00:00:00 GMT; Secure; HttpOnly; SameSite=Lax"
        );

        let mut domain = sample("rtFa", ".sharepoint.com");
        domain.same_site = SameSite::None;
        let (url, line) = domain.set_cookie("contoso.sharepoint.com");
        assert_eq!(url, "https://contoso.sharepoint.com/");
        assert!(line.contains("; Domain=sharepoint.com"), "{line}");
        assert!(line.ends_with("; SameSite=None"), "{line}");

        let mut session = sample("_gh_sess", "github.com");
        (session.expiry_ms, session.same_site, session.http_only) =
            (None, SameSite::Default, false);
        assert_eq!(
            session.set_cookie("github.com").1,
            "_gh_sess=value-of-_gh_sess; Path=/; Secure"
        );
    }

    #[test]
    fn dates_are_http_dates() {
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(
            http_date(1_798_761_600_000),
            "Fri, 01 Jan 2027 00:00:00 GMT"
        );
        assert_eq!(http_date(951_782_400_000), "Tue, 29 Feb 2000 00:00:00 GMT");
    }
}
