//! Telling when a page is sent to a sign-in the pane can't pass, and what a
//! cookie handoff for it needs: the site whose session to bring, and the page
//! wanted, which the extension tests to know when the browser is signed in.
//!
//! The identity provider is Entra ID, whose Conditional Access refuses
//! Ladybird (AADSTS53000) but lets the user's own browser through. Nothing
//! else here knows a site but `return_to`, the parameter GitHub's sign-in
//! pages (and others') carry the page wanted in, and GitHub's sign-in start
//! for an enterprise or organization, which the request names.

use std::io::Read;

use base64::Engine as _;
use url::Url;

/// Entra's sign-in hosts: the public cloud, then the US government and China
/// clouds.
const HOSTS: &[&str] = &[
    "login.microsoftonline.com",
    "login.microsoft.com",
    "login.windows.net",
    "login.microsoftonline.us",
    "login.chinacloudapi.cn",
    "login.partner.microsoftonline.cn",
];

/// The parameters a site's own sign-in page carries the page wanted in, as a
/// path on the site.
const RETURN_TO: &[&str] = &["return_to", "ReturnUrl", "returnUrl"];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Flow {
    /// OAuth 2.0 or OpenID Connect: everything is in the address.
    Authorize,
    /// SAML with the redirect binding: the request is in the address.
    SamlRedirect,
    /// SAML with no request in the address: the POST binding, most likely.
    SamlPost,
    WsFed,
}

/// Whether `url` is an Entra sign-in, and which kind.
pub fn classify(url: &Url) -> Option<Flow> {
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if !HOSTS.contains(&host.as_str()) {
        return None;
    }
    let segments: Vec<String> = url
        .path_segments()
        .map(|s| s.map(|s| s.to_ascii_lowercase()).collect())
        .unwrap_or_default();
    let has = |name: &str| segments.iter().any(|s| s == name);
    let authorize = segments.windows(2).any(|w| w == ["oauth2", "authorize"])
        || segments
            .windows(3)
            .any(|w| w == ["oauth2", "v2.0", "authorize"]);
    if authorize {
        return Some(Flow::Authorize);
    }
    if has("saml2") {
        return Some(if param(url, "SAMLRequest").is_some() {
            Flow::SamlRedirect
        } else {
            Flow::SamlPost
        });
    }
    if has("wsfed") || has("login.srf") {
        return Some(Flow::WsFed);
    }
    None
}

/// Whether `url` is on an identity provider's host, a sign-in or not: such a
/// page is never the page wanted.
pub fn on_provider(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|h| HOSTS.contains(&h.to_ascii_lowercase().as_str()))
}

fn param(url: &Url, name: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

/// The site a sign-in comes back to, as the request names it: OIDC's
/// `redirect_uri`, SAML's `AssertionConsumerServiceURL`, WS-Federation's
/// `wreply`. None for a SAML POST, whose request isn't in the address.
pub fn named_site(url: &Url, flow: Flow) -> Option<String> {
    named_back(url, flow)?
        .host_str()
        .map(str::to_ascii_lowercase)
}

/// The address a sign-in comes back to, as the request names it.
fn named_back(url: &Url, flow: Flow) -> Option<Url> {
    let back = match flow {
        Flow::Authorize => param(url, "redirect_uri")?,
        Flow::SamlRedirect => consumer(&param(url, "SAMLRequest")?)?,
        Flow::WsFed => param(url, "wreply")?,
        Flow::SamlPost => return None,
    };
    let back = Url::parse(&back).ok()?;
    (back.scheme() == "https" || back.scheme() == "http").then_some(back)
}

/// Where GitHub starts a sign-in for the enterprise or organization a
/// sign-in comes back to (`…/enterprises/<slug>/saml/consume` gives
/// `…/enterprises/<slug>/sso`), on github.com or a GHE.com host. The page
/// wanted won't do in its place: an enterprise's private page is a 404 to a
/// browser signed out, not a way to its sign-in.
fn github_start(back: &Url) -> Option<String> {
    let host = back.host_str()?.to_ascii_lowercase();
    if host != "github.com" && !host.ends_with(".ghe.com") {
        return None;
    }
    let mut segments = back.path_segments()?;
    let kind = segments.next()?;
    let name = segments.next().filter(|n| !n.is_empty())?;
    matches!(kind, "enterprises" | "orgs").then(|| format!("https://{host}/{kind}/{name}/sso"))
}

/// The `AssertionConsumerServiceURL` of a redirect binding's `SAMLRequest`:
/// base64 of the deflated XML.
fn consumer(request: &str) -> Option<String> {
    let deflated = base64::engine::general_purpose::STANDARD
        .decode(request.trim())
        .ok()?;
    let mut xml = String::new();
    flate2::read::DeflateDecoder::new(deflated.as_slice())
        .read_to_string(&mut xml)
        .ok()?;
    let key = "AssertionConsumerServiceURL=\"";
    let start = xml.find(key)? + key.len();
    let end = start + xml[start..].find('"')?;
    Some(xml[start..end].replace("&amp;", "&"))
}

/// A same-site page a sign-in page of the site's own names as the one to go
/// back to.
fn return_to(url: &Url) -> Option<Url> {
    let value = RETURN_TO.iter().find_map(|name| param(url, name))?;
    let back = url.join(&value).ok()?;
    (back.host_str() == url.host_str() && back.scheme() == url.scheme()).then_some(back)
}

/// A handoff for a sign-in: the site whose cookies to bring (and its parent
/// domain's), the page to test and then open, and where the browser starts
/// the sign-in when the request names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handoff {
    pub site: String,
    pub wanted: String,
    /// The page the browser opens to sign in, if not the page wanted.
    pub start: Option<String>,
}

impl Handoff {
    /// A handoff for the site of `wanted`, a page on it.
    pub fn for_page(wanted: &str) -> Option<Self> {
        let url = Url::parse(wanted).ok()?;
        if url.scheme() != "https" && url.scheme() != "http" {
            return None;
        }
        Some(Self {
            site: url.host_str()?.to_ascii_lowercase(),
            wanted: wanted.to_string(),
            start: None,
        })
    }
}

/// Follows one page's navigations, to know the page wanted when it's sent to
/// a sign-in.
#[derive(Debug, Default)]
pub struct Tracker {
    /// The page wanted: the address the last navigation was asked for, or a
    /// `return_to` that a sign-in page of the site's named.
    wanted: Option<Url>,
    /// The `return_to` of the page now shown, for the navigation it starts
    /// (GitHub's *Continue*) to keep.
    holder: Option<Url>,
}

impl Tracker {
    /// A top-level navigation began, asked for `url`.
    pub fn load_start(&mut self, url: &str) {
        let Ok(url) = Url::parse(url) else { return };
        if on_provider(&url) {
            return;
        }
        self.wanted = Some(match (return_to(&url), &self.holder) {
            (Some(back), _) => back,
            (None, Some(held)) if held.host_str() == url.host_str() => held.clone(),
            _ => url,
        });
    }

    /// The page is now at `url`: a handoff, if it's an Entra sign-in.
    pub fn committed(&mut self, url: &str) -> Option<Handoff> {
        let url = Url::parse(url).ok()?;
        let Some(flow) = classify(&url) else {
            if !on_provider(&url) {
                self.holder = return_to(&url);
                if let Some(back) = &self.holder {
                    self.wanted = Some(back.clone());
                }
            }
            return None;
        };
        let wanted = self.wanted.clone();
        let back = named_back(&url, flow);
        let start = back.as_ref().and_then(github_start);
        let site = back
            .and_then(|b| b.host_str().map(str::to_ascii_lowercase))
            .or_else(|| wanted.as_ref()?.host_str().map(str::to_ascii_lowercase))?;
        Some(match wanted {
            Some(w) if w.host_str().is_some_and(|h| h.eq_ignore_ascii_case(&site)) => Handoff {
                site,
                wanted: w.to_string(),
                start,
            },
            // The page wanted is on another site, which sent the pane on to
            // this one: its front page stands in.
            _ => Handoff {
                wanted: format!("https://{site}/"),
                site,
                start,
            },
        })
    }

    /// The page wanted, for a handoff started by hand on the page at `shown`:
    /// the one tracked if it's on the same site, else `shown` itself.
    pub fn by_hand(&self, shown: &str) -> Option<Handoff> {
        let page = Handoff::for_page(shown)?;
        Some(match &self.wanted {
            Some(w) if w.host_str() == Some(page.site.as_str()) => Handoff {
                wanted: w.to_string(),
                ..page
            },
            _ => page,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn flow(s: &str) -> Option<Flow> {
        classify(&Url::parse(s).unwrap())
    }

    fn saml_request(acs: &str) -> String {
        let xml = format!(
            r#"<samlp:AuthnRequest xmlns:samlp="urn:oasis:names:tc:SAML:2.0:protocol" ID="_1" Version="2.0" AssertionConsumerServiceURL="{acs}"><saml:Issuer xmlns:saml="urn:oasis:names:tc:SAML:2.0:assertion">x</saml:Issuer></samlp:AuthnRequest>"#
        );
        let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(xml.as_bytes()).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(e.finish().unwrap());
        url::form_urlencoded::byte_serialize(b64.as_bytes()).collect()
    }

    #[test]
    fn entra_sign_ins_by_kind() {
        let authorize =
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=x";
        assert_eq!(flow(authorize), Some(Flow::Authorize));
        assert_eq!(
            flow("https://LOGIN.MICROSOFTONLINE.US/organizations/OAuth2/Authorize"),
            Some(Flow::Authorize)
        );
        assert_eq!(
            flow("https://login.microsoftonline.com/0000/saml2?SAMLRequest=abc"),
            Some(Flow::SamlRedirect)
        );
        assert_eq!(
            flow("https://login.microsoftonline.com/0000/saml2"),
            Some(Flow::SamlPost)
        );
        assert_eq!(
            flow("https://login.microsoftonline.com/login.srf?wa=wsignin1.0"),
            Some(Flow::WsFed)
        );
    }

    #[test]
    fn other_pages_arent_sign_ins() {
        for url in [
            "http://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            "https://login.microsoftonline.com/common/oauth2/v2.0/logout",
            "https://github.com/login/oauth/authorize",
            "https://login.microsoftonline.com.evil.example/common/oauth2/authorize",
            "https://login.live.com/oauth20_authorize.srf",
        ] {
            assert_eq!(flow(url), None, "{url}");
        }
    }

    #[test]
    fn the_site_comes_from_the_request() {
        let oidc = Url::parse(
            "https://login.microsoftonline.com/t/oauth2/authorize?redirect_uri=https%3A%2F%2Fcontoso.sharepoint.com%2F_forms%2Fdefault.aspx",
        )
        .unwrap();
        assert_eq!(
            named_site(&oidc, Flow::Authorize).as_deref(),
            Some("contoso.sharepoint.com")
        );
        let saml = Url::parse(&format!(
            "https://login.microsoftonline.com/t/saml2?SAMLRequest={}&RelayState=r",
            saml_request("https://github.com/orgs/contoso/saml/consume")
        ))
        .unwrap();
        assert_eq!(classify(&saml), Some(Flow::SamlRedirect));
        assert_eq!(
            named_site(&saml, Flow::SamlRedirect).as_deref(),
            Some("github.com")
        );
        let broken =
            Url::parse("https://login.microsoftonline.com/t/saml2?SAMLRequest=%%").unwrap();
        assert_eq!(named_site(&broken, Flow::SamlRedirect), None);
    }

    #[test]
    fn the_page_wanted_is_the_one_asked_for_before_its_redirects() {
        let mut t = Tracker::default();
        t.load_start("https://contoso.sharepoint.com/sites/eng");
        let h = t
            .committed(
                "https://login.microsoftonline.com/t/oauth2/authorize?redirect_uri=https%3A%2F%2Fcontoso.sharepoint.com%2F_forms%2Fdefault.aspx",
            )
            .unwrap();
        assert_eq!(h.site, "contoso.sharepoint.com");
        assert_eq!(h.wanted, "https://contoso.sharepoint.com/sites/eng");
    }

    #[test]
    fn a_sign_in_page_of_the_sites_own_keeps_the_page_wanted_through_continue() {
        let mut t = Tracker::default();
        t.load_start("https://github.com/contoso/api/pull/42");
        assert_eq!(
            t.committed(
                "https://github.com/orgs/contoso/sso?return_to=%2Fcontoso%2Fapi%2Fpull%2F42"
            ),
            None
        );
        // *Continue* posts to the sign-in, which sends the page to Entra.
        t.load_start("https://github.com/orgs/contoso/saml/initiate");
        let entra = format!(
            "https://login.microsoftonline.com/t/saml2?SAMLRequest={}",
            saml_request("https://github.com/orgs/contoso/saml/consume")
        );
        let h = t.committed(&entra).unwrap();
        assert_eq!(h.site, "github.com");
        assert_eq!(h.wanted, "https://github.com/contoso/api/pull/42");
    }

    #[test]
    fn a_return_to_on_another_site_is_ignored() {
        let mut t = Tracker::default();
        t.load_start("https://github.com/orgs/contoso/sso?return_to=https%3A%2F%2Fevil.example%2F");
        let h = t
            .committed("https://login.microsoftonline.com/t/saml2")
            .unwrap();
        assert_eq!(
            h.wanted,
            "https://github.com/orgs/contoso/sso?return_to=https%3A%2F%2Fevil.example%2F"
        );
    }

    #[test]
    fn a_github_sign_in_starts_at_the_enterprise_or_organization_it_names() {
        let saml = |acs: &str| {
            format!(
                "https://login.microsoftonline.com/t/saml2?SAMLRequest={}",
                saml_request(acs)
            )
        };
        let mut t = Tracker::default();
        t.load_start("https://github.com/contoso-emu/api/pull/42");
        let h = t
            .committed(&saml("https://github.com/enterprises/contoso/saml/consume"))
            .unwrap();
        assert_eq!(h.wanted, "https://github.com/contoso-emu/api/pull/42");
        assert_eq!(
            h.start.as_deref(),
            Some("https://github.com/enterprises/contoso/sso")
        );
        let h = t
            .committed(&saml("https://github.com/orgs/contoso/saml/consume"))
            .unwrap();
        assert_eq!(
            h.start.as_deref(),
            Some("https://github.com/orgs/contoso/sso")
        );
        let h = t
            .committed(&saml(
                "https://contoso.ghe.com/enterprises/contoso/saml/consume",
            ))
            .unwrap();
        assert_eq!(
            h.start.as_deref(),
            Some("https://contoso.ghe.com/enterprises/contoso/sso")
        );
        // Other sites keep the page wanted, even with a path that looks
        // like GitHub's.
        let h = t
            .committed(&saml("https://app.example.com/orgs/contoso/saml/consume"))
            .unwrap();
        assert_eq!(h.start, None);
        let h = t
            .committed(&saml("https://github.com/session/saml/consume"))
            .unwrap();
        assert_eq!(h.start, None);
    }

    #[test]
    fn a_page_wanted_on_another_site_gives_the_named_sites_front_page() {
        let mut t = Tracker::default();
        t.load_start("https://links.example.com/go/eng");
        let h = t
            .committed(
                "https://login.microsoftonline.com/t/oauth2/authorize?redirect_uri=https%3A%2F%2Fcontoso.sharepoint.com%2F_forms%2Fdefault.aspx",
            )
            .unwrap();
        assert_eq!(h.site, "contoso.sharepoint.com");
        assert_eq!(h.wanted, "https://contoso.sharepoint.com/");
    }

    #[test]
    fn a_saml_post_with_nothing_wanted_has_no_site() {
        let mut t = Tracker::default();
        assert_eq!(
            t.committed("https://login.microsoftonline.com/t/saml2"),
            None
        );
    }

    #[test]
    fn by_hand_it_takes_the_page_on_screen_or_the_one_wanted_on_its_site() {
        let mut t = Tracker::default();
        assert_eq!(
            t.by_hand("https://contoso.sharepoint.com/sites/eng"),
            Some(Handoff {
                site: "contoso.sharepoint.com".into(),
                wanted: "https://contoso.sharepoint.com/sites/eng".into(),
                start: None,
            })
        );
        t.load_start("https://github.com/contoso/api/pull/42");
        let h = t.by_hand("https://github.com/orgs/contoso/sso").unwrap();
        assert_eq!(h.wanted, "https://github.com/contoso/api/pull/42");
        assert_eq!(t.by_hand("about:blank"), None);
    }
}
