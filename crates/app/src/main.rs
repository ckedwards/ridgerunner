//! Ridgerunner: a desktop app for running and supervising coding agents
//! across many workspaces. See `docs/design.md`.
//!
//! ridge [place…]
//!
//! Each place is a workspace: a folder on this machine, or `<target>:<folder>`
//! with a target as in [`link::Target`], such as `ssh:devbox:/srv/api` or
//! `ssh:devbox/docker:web:/workspace`. With none, the current folder. The
//! add-workspace field will replace these arguments.

mod host;
mod link;
mod theme;
mod window;
mod workspace;

use gpui::{App, Bounds, Entity, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use host::Host;
use link::{Daemon, Target};
use std::sync::Arc;
use theme::Theme;
use window::Root;
use workspace::Workspace;

/// A workspace named on the command line.
struct Place {
    target: Target,
    path: String,
}

impl Place {
    /// `/folder`, or `<target>:/folder`: the target ends at the last `:`
    /// that starts an absolute path.
    fn parse(text: &str) -> Result<Self, String> {
        let (target, path) = match text.rfind(":/") {
            _ if text.starts_with('/') => (Target::parse("local")?, text),
            Some(at) => (Target::parse(&text[..at])?, &text[at + 1..]),
            None => {
                return Err(format!("{text:?} isn't a folder (/path) or <target>:/path"));
            }
        };
        let path = match path.trim_end_matches('/') {
            "" => "/",
            trimmed => trimmed,
        };
        Ok(Self {
            target,
            path: path.into(),
        })
    }
}

/// The app's build of `ridged`: `RIDGED`, else the one built in this
/// repository for musl.
fn daemon() -> Result<Daemon, String> {
    let path = std::env::var("RIDGED").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/x86_64-unknown-linux-musl/release/ridged"
        )
        .into()
    });
    Daemon::load(&path).map_err(|e| {
        format!(
            "ridged at {path}: {e}. Build it with \
             `cargo build --release -p daemon --target x86_64-unknown-linux-musl`, \
             or point RIDGED at it."
        )
    })
}

fn main() {
    let fail = |message: String| -> ! {
        eprintln!("ridge: {message}");
        std::process::exit(2)
    };
    let mut places: Vec<Place> = std::env::args()
        .skip(1)
        .map(|arg| Place::parse(&arg))
        .collect::<Result<_, _>>()
        .unwrap_or_else(|e| fail(e));
    if places.is_empty() {
        let here = std::env::current_dir().unwrap_or_else(|e| fail(e.to_string()));
        places.push(Place::parse(&here.to_string_lossy()).unwrap_or_else(|e| fail(e)));
    }
    let daemon = Arc::new(daemon().unwrap_or_else(|e| fail(e)));

    application().run(move |cx: &mut App| {
        cx.set_global(Theme::for_appearance(cx.window_appearance()));
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some("ridgerunner".into()),
                ..Default::default()
            },
            move |window, cx| {
                let colors = Theme::get(cx).terminal;
                let mut hosts: Vec<Entity<Host>> = Vec::new();
                let workspaces = places
                    .iter()
                    .map(|place| {
                        let host = match hosts.iter().find(|h| h.read(cx).target == place.target) {
                            Some(host) => host.clone(),
                            None => {
                                let host = cx
                                    .new(|cx| Host::new(place.target.clone(), daemon.clone(), cx));
                                hosts.push(host.clone());
                                host
                            }
                        };
                        Workspace::new(host, place.path.clone(), colors, cx)
                    })
                    .collect();
                cx.new(|cx| Root::new(workspaces, window, cx))
            },
        )
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_parse() {
        let local = Place::parse("/home/me/ridgerunner/").unwrap();
        assert!(local.target.hops.is_empty());
        assert_eq!(local.path, "/home/me/ridgerunner");
        let remote = Place::parse("ssh:devbox/docker:web:/workspace").unwrap();
        assert_eq!(remote.target.hops.len(), 2);
        assert_eq!(remote.path, "/workspace");
        assert!(Place::parse("relative/path").is_err());
    }
}
