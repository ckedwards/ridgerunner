//! Browser pages for the app's tabs: Ladybird, in a host process of its own,
//! drawn in GPUI. The host is zgx's, built with Ladybird by
//! `engine/ladybird/build.py`; see `engine/README.md`.
//!
//! One [`Engine`] starts the host when the first page opens, with one
//! profile, so a sign-in survives a restart. Each [`PageView`] is a page in
//! it, with its frames copied out of shared memory and drawn as an image.

mod host;
mod keys;
mod passkey;
mod protocol;
mod view;
pub mod webdriver;

use std::path::PathBuf;

pub use view::{Engine, PageEvent, PageView, Palette};

/// The Ladybird install: `LADYBIRD_DIR`, else the newest complete one in the
/// build script's cache.
pub fn install_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LADYBIRD_DIR") {
        return Some(dir.into());
    }
    let cache = PathBuf::from(std::env::var_os("HOME")?).join(".cache/ridgerunner-ladybird");
    let mut installs: Vec<_> = std::fs::read_dir(cache)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(".complete").exists())
        .collect();
    installs.sort_by_key(|p| {
        std::fs::metadata(p.join(".complete"))
            .and_then(|m| m.modified())
            .ok()
    });
    installs.pop()
}
