//! Ridgerunner: a desktop app for running and supervising coding agents
//! across many workspaces. See `docs/design/README.md`.
//!
//! ridge [place…]
//!
//! Opens the saved workspaces. Each place named adds one, as the
//! add-workspace field would: a folder here, `host:folder` over SSH, or a
//! target and its folder, such as `ssh:devbox/docker:web:/workspace`.

mod attention;
mod changes;
mod checks;
mod clipped;
mod commands;
mod field;
mod file;
mod file_icon;
mod find;
mod fixes;
mod handoff;
mod host;
mod link;
mod look;
mod markdown;
mod memory;
mod menu;
mod new_file;
mod page_tab;
mod pdf;
mod scroll;
mod shortcuts;
mod source_find;
mod split;
mod state;
mod status;
mod sticky;
mod sync;
mod tabs;
mod terminal_link;
mod theme;
mod waxwing;
mod window;
mod workspace;
mod zoom;

use gpui::{App, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use link::{Daemon, parse_place};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use theme::Theme;
use window::Root;

/// The app's builds of `ridged`, one for each platform it has, as
/// `ridged-<platform>` in a folder, each with `waxwing-<platform>` beside it
/// if it's there: `RIDGED_DIR`, else the release's the app
/// runs from (`browser::bundled`). Without either, as when it's run from the
/// repository, the release builds in its `target/`.
fn daemon() -> Result<Daemon, String> {
    let folder = std::env::var_os("RIDGED_DIR")
        .map(PathBuf::from)
        .or_else(|| browser::bundled("ridged"));
    let loaded = match &folder {
        Some(folder) => Daemon::load(
            |p| folder.join(format!("ridged-{}", p.name)),
            |p| folder.join(format!("waxwing-{}", p.name)),
        ),
        None => {
            let built = |p: &link::Platform, name: &str| {
                Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
                    .join(p.target)
                    .join("release")
                    .join(name)
            };
            Daemon::load(|p| built(p, "ridged"), |p| built(p, "waxwing"))
        }
    };
    loaded.map_err(|e| match folder {
        Some(folder) => format!("ridged in {}: {e}", folder.display()),
        None => format!(
            "ridged: {e} in target/. Build it with \
             `cargo build --release -p daemon --target <target>` for {}, \
             or point RIDGED_DIR at a folder of ridged-<platform> builds.",
            link::PLATFORMS
                .iter()
                .map(|p| p.target)
                .collect::<Vec<_>>()
                .join(" or ")
        ),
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
    let mut store = state::Store::open();
    let (state, notice) = store.load();

    application()
        .with_assets(look::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            bind_keys(cx);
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
                move |window, cx| {
                    cx.new(|cx| Root::new(state, store, notice, places, daemon, window, cx))
                },
            )
            .detach_and_log_err(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            cx.activate(true);
        });
}

/// The app's key bindings, after the editor crate's, which they override,
/// on the shortcuts' defaults until the window applies those saved.
fn bind_keys(cx: &mut App) {
    term::bind_keys(cx);
    browser::bind_keys(cx);
    window::bind_keys(cx);
    shortcuts::apply(shortcuts::Keys::default(), cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use std::sync::Mutex;
    use term::{Colors, Pty, Rgb, TerminalView};

    #[derive(Default)]
    struct Typed(Mutex<Vec<u8>>);

    impl Pty for Typed {
        fn input(&self, bytes: &[u8]) {
            self.0.lock().unwrap().extend_from_slice(bytes);
        }
        fn resize(&self, _: u16, _: u16) {}
        fn size(&self) -> (u16, u16) {
            (80, 24)
        }
    }

    /// Tab and Shift+Tab reach the program, for completion, rather than the
    /// editor's root moving the focus with them.
    #[gpui::test]
    fn tab_reaches_the_terminal(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let typed = Arc::new(Typed::default());
        let pty = typed.clone();
        let black = Rgb { r: 0, g: 0, b: 0 };
        let colors = Colors {
            foreground: black,
            background: black,
            cursor: black,
            ansi: [black; 16],
            dark: true,
        };
        let terminal = std::cell::RefCell::new(None);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| TerminalView::new(pty, colors, cx).unwrap());
            *terminal.borrow_mut() = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let terminal = terminal.into_inner().unwrap();
        cx.update(|window, cx| window.focus(&terminal.read(cx).focus.clone(), cx));
        cx.simulate_keystrokes("tab shift-tab");
        assert_eq!(&*typed.0.lock().unwrap(), b"\t\x1b[Z");
    }
}
