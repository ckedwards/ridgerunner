//! The light theme and the dark one. The app follows the system's appearance
//! and switches when it changes.

use gpui::{App, Global, Hsla, WindowAppearance, rgb};
use term::Colors;

#[derive(Clone, Copy)]
#[allow(
    dead_code,
    reason = "the run states' colours are for the state dots, next"
)]
pub struct Theme {
    pub dark: bool,
    /// Behind the content: terminals, files.
    pub bg: Hsla,
    /// The title bar, the run strip and the run's tab row.
    pub chrome: Hsla,
    /// The selected tab, a hovered row.
    pub raised: Hsla,
    pub hover: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub bright: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub accent: Hsla,
    /// Run states, as small still dots.
    pub working: Hsla,
    pub input: Hsla,
    pub done: Hsla,
    pub idle: Hsla,
    pub error: Hsla,
    /// Changes: the letters in the tree, and a diff's lines.
    pub added: Hsla,
    pub modified: Hsla,
    pub deleted: Hsla,
    pub renamed: Hsla,
    /// A folder with changes below it.
    pub folder: Hsla,
    pub added_bg: Hsla,
    pub deleted_bg: Hsla,
    /// The selected row.
    pub select: Hsla,
    pub terminal: Colors,
}

impl Global for Theme {}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn rgb8(h: u32) -> term::Rgb {
    term::Rgb {
        r: (h >> 16) as u8,
        g: (h >> 8) as u8,
        b: h as u8,
    }
}

fn ansi(hexes: [u32; 16]) -> [term::Rgb; 16] {
    hexes.map(rgb8)
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: c(0x16181c),
            chrome: c(0x111317),
            raised: c(0x22262d),
            hover: c(0x2a2f37),
            border: c(0x2b3038),
            text: c(0xc9d1d9),
            bright: c(0xeef1f5),
            muted: c(0x7d8590),
            faint: c(0x545b66),
            accent: c(0x5b9cff),
            working: c(0x6c8fbf),
            input: c(0xe5b454),
            done: c(0x7fbf6a),
            idle: c(0x5c6370),
            error: c(0xe06c75),
            added: c(0x98c379),
            modified: c(0xe5c07b),
            deleted: c(0xe06c75),
            renamed: c(0x61afef),
            folder: c(0xd7b98a),
            added_bg: gpui::hsla(101. / 360., 0.4, 0.58, 0.12),
            deleted_bg: gpui::hsla(355. / 360., 0.65, 0.65, 0.13),
            select: c(0x2d3a52),
            terminal: Colors {
                foreground: rgb8(0xc9d1d9),
                background: rgb8(0x16181c),
                cursor: rgb8(0xc9d1d9),
                ansi: ansi([
                    0x1e2127, 0xe06c75, 0x98c379, 0xd19a66, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
                    0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xeef1f5,
                ]),
                dark: true,
            },
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg: c(0xffffff),
            chrome: c(0xf3f4f6),
            raised: c(0xffffff),
            hover: c(0xe8eaee),
            border: c(0xdadde3),
            text: c(0x24292f),
            bright: c(0x0d1117),
            muted: c(0x6e7781),
            faint: c(0x9aa1ab),
            accent: c(0x2f6fdb),
            working: c(0x4a72b0),
            input: c(0xc98a10),
            done: c(0x3f8f3a),
            idle: c(0x9aa1ab),
            error: c(0xcf3b4a),
            added: c(0x1a7f37),
            modified: c(0x9a6700),
            deleted: c(0xcf222e),
            renamed: c(0x0550ae),
            folder: c(0x8a5a00),
            added_bg: gpui::hsla(130. / 360., 0.6, 0.45, 0.13),
            deleted_bg: gpui::hsla(355. / 360., 0.75, 0.55, 0.12),
            select: c(0xdbe7fb),
            terminal: Colors {
                foreground: rgb8(0x24292f),
                background: rgb8(0xffffff),
                cursor: rgb8(0x24292f),
                ansi: ansi([
                    0x24292f, 0xcf222e, 0x116329, 0x8a5a00, 0x0550ae, 0x8250df, 0x1b7c83, 0x6e7781,
                    0x57606a, 0xa40e26, 0x1a7f37, 0x9a6700, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f,
                ]),
                dark: false,
            },
        }
    }

    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
        }
    }

    /// gpui-component's theme, for the editor, to match: light or dark,
    /// and the terminal's font.
    pub fn apply_to_components(&self, window: Option<&mut gpui::Window>, cx: &mut App) {
        use gpui_kit::component::{Theme as Components, ThemeMode};
        let mode = if self.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Components::change(mode, window, cx);
        let theme = Components::global_mut(cx);
        theme.mono_font_family = crate::changes::mono();
        // 9pt, as the terminal draws.
        theme.mono_font_size = gpui::px(12.);
        theme.background = self.bg;
    }

    pub fn get(cx: &App) -> Self {
        *cx.global::<Self>()
    }
}
