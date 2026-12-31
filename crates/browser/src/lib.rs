//! Browser pages for the app's tabs: Ladybird, in a host process of its own,
//! drawn in GPUI. The host is zgx's, built with Ladybird by
//! `engine/ladybird/build.py`; see `engine/README.md`.
//!
//! One [`Engine`] starts the host when the first page opens, with one
//! profile, so a sign-in survives a restart. Each [`PageView`] is a page in
//! it, with its frames copied out of shared memory and drawn as an image.

mod console;
mod host;
mod keys;
mod passkey;
mod protocol;
pub mod sign_in;
mod title;
mod view;

use std::path::PathBuf;

use gpui::{App, KeyBinding, NoAction};

pub use view::{Dialog, Engine, PageEvent, PageView, Palette};

/// The key context a page's keys are bound in.
pub const KEY_CONTEXT: &str = "Page";

/// Keeps Tab and Shift+Tab for the page, to move between its fields: the
/// editor's root binds them to move the focus, and a binding runs before the
/// page's key handler.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NoAction, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", NoAction, Some(KEY_CONTEXT)),
    ]);
}

/// RGBA pixels as a PNG, in base64, as screenshots go to the agent.
pub fn png_base64(width: u32, height: u32, rgba: Vec<u8>) -> Result<String, String> {
    use base64::Engine as _;
    let image =
        image::RgbaImage::from_raw(width, height, rgba).ok_or("the frame's size is wrong")?;
    let mut png = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| format!("can't make the screenshot: {e}"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(png.into_inner()))
}

/// The Ladybird install: `LADYBIRD_DIR`, else the one in the release the app
/// runs from, else the newest complete one in the build script's cache
/// (`~/.cache`, or `~/Library/Caches` on macOS).
pub fn install_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LADYBIRD_DIR") {
        return Some(dir.into());
    }
    if let Some(dir) = bundled("ladybird") {
        return Some(dir);
    }
    let caches = if cfg!(target_os = "macos") {
        "Library/Caches"
    } else {
        ".cache"
    };
    let cache = PathBuf::from(std::env::var_os("HOME")?)
        .join(caches)
        .join("ridgerunner-ladybird");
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

/// One of the install's programs: in `bin/` on Linux, and on macOS in
/// `MacOS/`, beside the `Resources/` LibWebView looks for from there.
pub fn program(install: &std::path::Path, name: &str) -> PathBuf {
    let folder = if cfg!(target_os = "macos") {
        "MacOS"
    } else {
        "bin"
    };
    install.join(folder).join(name)
}

/// A folder of the release the app runs from, if it runs from one:
/// `Ridgerunner.app/Contents/Resources/<name>` on macOS, and
/// `<prefix>/libexec/ridgerunner/<name>` beside `<prefix>/bin/ridge`
/// elsewhere. Found from the app's own path with links resolved, so a `ridge`
/// on the PATH that links to it finds them too.
pub fn bundled(name: &str) -> Option<PathBuf> {
    let exe = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    let prefix = exe.parent()?.parent()?;
    let folder = if cfg!(target_os = "macos") {
        prefix.join("Resources").join(name)
    } else {
        prefix.join("libexec/ridgerunner").join(name)
    };
    folder.is_dir().then_some(folder)
}
