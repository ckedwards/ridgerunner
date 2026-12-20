//! A terminal for the app: libghostty-vt's screen drawn with GPUI.
//!
//! The view doesn't own a PTY. Whatever runs the program, a session in
//! `ridged` in the app, implements [`Pty`], and the app feeds the view the
//! program's output.

mod keys;
pub mod links;
mod view;

use gpui::{App, KeyBinding, NoAction};
use libghostty_vt::{Terminal, color::Palette};

pub use libghostty_vt::color::Rgb;
pub use view::{
    Link, LinkEvent, SYMBOLS_FONT, TERM, TerminalView, font_family, set_scrollback_lines,
};

/// The key context a terminal's keys are bound in.
pub const KEY_CONTEXT: &str = "Terminal";

/// Keeps Tab and Shift+Tab for the program in the terminal, for completion
/// among others: the editor's root binds them to move the focus, and a
/// binding runs before the terminal's key handler.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NoAction, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", NoAction, Some(KEY_CONTEXT)),
    ]);
}

/// Where a terminal's input goes, and the size it was last given.
pub trait Pty: Send + Sync + 'static {
    /// Bytes for the program: typing, pastes, and the terminal's answers to
    /// its queries.
    fn input(&self, bytes: &[u8]);
    /// The grid's new size, in cells.
    fn resize(&self, cols: u16, rows: u16);
    /// The size last given, for a new screen.
    fn size(&self) -> (u16, u16);
}

/// A terminal's colors: its default foreground, background and cursor, and
/// the 16 colors programs name. The other 240 are generated from them, as
/// Ghostty does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Colors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub ansi: [Rgb; 16],
    /// What a program that asks is told the scheme is.
    pub dark: bool,
}

impl Colors {
    fn apply(&self, term: &mut Terminal<'_>) -> libghostty_vt::error::Result<()> {
        let mut base = Palette::default();
        base.0[..16].copy_from_slice(&self.ansi);
        let palette = Palette::generate(Some(&base), None, self.background, self.foreground, true);
        term.set_default_fg_color(Some(self.foreground))?
            .set_default_bg_color(Some(self.background))?
            .set_default_cursor_color(Some(self.cursor))?
            .set_default_color_palette(Some(palette))?;
        Ok(())
    }
}
