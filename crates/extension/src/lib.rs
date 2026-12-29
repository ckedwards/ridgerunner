//! The Ridgerunner browser extension, for Chrome, Edge and Firefox, and its
//! native messaging helper, `ridgerunner-extension-host`. The extension's
//! files are in `extensions/browser/` at the repository's top, shipped with
//! the app (as `web/` beside the helper); this crate holds what the app
//! and the helper share: native messaging's framing, the cookies it carries,
//! registering the helper with the browsers, the socket the app asks the
//! helper through, and telling who's at the other end of it.
//!
//! Its one use so far is the cookie handoff: a site's session from the
//! user's browser for the pane, as `docs/design/pages.md` says.

pub mod cookie;
pub mod framing;
pub mod github;
pub mod install;
pub mod link;
pub mod peer;
