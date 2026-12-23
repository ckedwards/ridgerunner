//! Telling an Entra ID sign-in apart from other pages, as the browser pane would on each
//! navigation, before the page loads.

use url::Url;

/// Entra's sign-in hosts: the public cloud, then the US government and China clouds.
const HOSTS: &[&str] = &[
    "login.microsoftonline.com",
    "login.microsoft.com",
    "login.windows.net",
    "login.microsoftonline.us",
    "login.chinacloudapi.cn",
    "login.partner.microsoftonline.cn",
];

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// A sign-in the pane would hand to the system browser.
    SignIn { flow: Flow },
    /// Anything else, with why.
    Not(&'static str),
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Flow {
    /// OAuth 2.0 or OpenID Connect: everything is in the URL.
    Authorize,
    /// SAML with the redirect binding: the request is in the URL.
    SamlRedirect,
    /// SAML with no request in the URL: most likely the POST binding, which a URL can't replay.
    SamlPost,
    /// WS-Federation.
    WsFed,
}

impl Flow {
    pub fn describe(self) -> &'static str {
        match self {
            Flow::Authorize => "OAuth 2.0 / OpenID Connect authorize",
            Flow::SamlRedirect => "SAML, redirect binding",
            Flow::SamlPost => {
                "SAML with no SAMLRequest in the URL: likely the POST binding, \
                 which opening the URL elsewhere can't replay"
            }
            Flow::WsFed => "WS-Federation",
        }
    }
}

pub fn classify(url: &Url) -> Verdict {
    if url.scheme() != "https" {
        return Verdict::Not("not https");
    }
    let Some(host) = url.host_str() else {
        return Verdict::Not("no host");
    };
    let host = host.to_ascii_lowercase();
    if !HOSTS.contains(&host.as_str()) {
        return Verdict::Not("not an Entra sign-in host");
    }
    let segments: Vec<String> = url
        .path_segments()
        .map(|s| s.map(|s| s.to_ascii_lowercase()).collect())
        .unwrap_or_default();
    let has = |name: &str| segments.iter().any(|s| s == name);
    let has_query = |name: &str| url.query_pairs().any(|(k, _)| k == name);

    let authorize = segments.windows(2).any(|w| w == ["oauth2", "authorize"])
        || segments
            .windows(3)
            .any(|w| w == ["oauth2", "v2.0", "authorize"]);
    if authorize {
        return Verdict::SignIn {
            flow: Flow::Authorize,
        };
    }
    if has("saml2") {
        let flow = if has_query("SAMLRequest") {
            Flow::SamlRedirect
        } else {
            Flow::SamlPost
        };
        return Verdict::SignIn { flow };
    }
    if has("wsfed") || has("login.srf") {
        return Verdict::SignIn { flow: Flow::WsFed };
    }
    Verdict::Not("an Entra host, but not a sign-in path (logout, metadata, an error page…)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(s: &str) -> Verdict {
        classify(&Url::parse(s).unwrap())
    }

    fn flow(s: &str) -> Option<Flow> {
        match verdict(s) {
            Verdict::SignIn { flow } => Some(flow),
            Verdict::Not(_) => None,
        }
    }

    #[test]
    fn oauth_authorize_v1_and_v2() {
        assert_eq!(
            flow("https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=x"),
            Some(Flow::Authorize)
        );
        assert_eq!(
            flow("https://login.microsoftonline.com/contoso.com/oauth2/authorize?client_id=x"),
            Some(Flow::Authorize)
        );
        assert_eq!(
            flow("https://LOGIN.MICROSOFTONLINE.US/organizations/OAuth2/V2.0/Authorize"),
            Some(Flow::Authorize)
        );
    }

    #[test]
    fn saml_bindings() {
        assert_eq!(
            flow("https://login.microsoftonline.com/0000/saml2?SAMLRequest=abc&RelayState=x"),
            Some(Flow::SamlRedirect)
        );
        assert_eq!(
            flow("https://login.microsoftonline.com/0000/saml2"),
            Some(Flow::SamlPost)
        );
    }

    #[test]
    fn wsfed() {
        assert_eq!(
            flow("https://login.microsoftonline.com/0000/wsfed?wa=wsignin1.0"),
            Some(Flow::WsFed)
        );
        assert_eq!(
            flow("https://login.microsoftonline.com/login.srf?wa=wsignin1.0"),
            Some(Flow::WsFed)
        );
    }

    #[test]
    fn not_sign_ins() {
        assert_eq!(
            verdict("http://login.microsoftonline.com/common/oauth2/v2.0/authorize"),
            Verdict::Not("not https")
        );
        assert!(matches!(
            verdict("https://login.microsoftonline.com/common/oauth2/v2.0/logout"),
            Verdict::Not(_)
        ));
        assert!(matches!(
            verdict(
                "https://login.microsoftonline.com/common/v2.0/.well-known/openid-configuration"
            ),
            Verdict::Not(_)
        ));
        assert!(matches!(
            verdict("https://github.com/login/oauth/authorize"),
            Verdict::Not(_)
        ));
        assert!(matches!(
            verdict("https://login.microsoftonline.com.evil.example/common/oauth2/authorize"),
            Verdict::Not(_)
        ));
        // A consumer Microsoft account, not Entra ID.
        assert!(matches!(
            verdict("https://login.live.com/oauth20_authorize.srf"),
            Verdict::Not(_)
        ));
    }
}
