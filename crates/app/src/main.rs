//! Ridgerunner: a desktop app for running and supervising coding agents
//! across many workspaces. See `docs/design.md`.
//!
//! ridge [place…]
//!
//! Opens the saved workspaces. Each place named adds one, as the
//! add-workspace field would: a folder here, `host:folder` over SSH, or a
//! target and its folder, such as `ssh:devbox/docker:web:/workspace`.

mod attention;
mod changes;
mod file;
mod host;
mod link;
mod look;
mod markdown;
mod split;
mod state;
mod theme;
mod window;
mod workspace;

use gpui::{App, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use link::{Daemon, parse_place};
use std::sync::Arc;
use theme::Theme;
use window::Root;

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
    // A relative folder on the command line is this machine's, from here.
    let here = std::env::current_dir().unwrap_or_default();
    let places: Vec<_> = std::env::args()
        .skip(1)
        .map(|arg| match parse_place(&arg) {
            Ok(place) => Ok(place),
            Err(_) if !arg.contains(':') => {
                let path = here.join(&arg);
                let path = std::fs::canonicalize(&path).unwrap_or(path);
                parse_place(&path.to_string_lossy())
            }
            Err(e) => Err(e),
        })
        .collect::<Result<_, _>>()
        .unwrap_or_else(|e| fail(e));
    let daemon = Arc::new(daemon().unwrap_or_else(|e| fail(e)));
    let state = state::load();

    application()
        .with_assets(look::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            file::bind_keys(cx);
            theme::load_fonts(cx);
            // The window applies the setting; this is for until it opens.
            let theme = Theme::for_appearance(state.theme, cx.window_appearance());
            cx.set_global(theme);
            theme.apply_to_components(None, cx);
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            // Through gpui-kit, whose root view the editor's inputs need.
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some("ridgerunner".into()),
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| Root::new(state, places, daemon, window, cx)),
            )
            .detach_and_log_err(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            cx.activate(true);
        });
}
