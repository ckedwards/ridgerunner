//! The themes: twelve, in six pairs of a dark one and a light one, from
//! `identity/assets/themes.js`. The app follows the system's appearance
//! within the chosen pair, and switches when it changes. Also the fonts,
//! which are bundled, and the colors that follow from a theme's own.

use gpui::{App, Global, Hsla, Rgba, SharedString, WindowAppearance, rgb};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use term::Colors;

/// A dark theme and a light one, as the setting offers them.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Pair {
    #[default]
    House,
    Warm,
    Green,
    Bloom,
    Wool,
    Contrast,
}

impl Pair {
    pub const ALL: [Pair; 6] = [
        Pair::House,
        Pair::Warm,
        Pair::Green,
        Pair::Bloom,
        Pair::Wool,
        Pair::Contrast,
    ];
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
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
    /// The one accent: where you are and what you'd press.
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
    /// A run set to close once its work is merged: the terminal's magenta.
    pub merged: Hsla,
    /// A folder with changes below it.
    pub folder: Hsla,
    pub added_bg: Hsla,
    pub deleted_bg: Hsla,
    /// The selected row.
    pub select: Hsla,
    /// The cursor in the app's own prompts, the same in every theme.
    pub blaze: Hsla,
    /// Layered ridges for an empty view, farthest first.
    pub ridges: [Hsla; 6],
    pub terminal: Colors,
}

impl Global for Theme {}

/// The interface's font.
pub const UI_FONT: &str = "Atkinson Hyperlegible Next";
/// Headings' font: for the app's own headings only, in capitals.
pub const HEADING_FONT: &str = "National Park";

/// Terminals', files' and diffs' font: `RIDGE_FONT`, else JetBrains Mono.
pub fn mono() -> SharedString {
    term::font_family()
}

/// The fonts the app draws with, from `identity/fonts/`, so it looks the same
/// whatever is installed; markdown pages get them too. All are under the SIL
/// Open Font License 1.1.
pub const FONTS: [(&str, &[u8]); 8] = {
    macro_rules! font {
        ($file:literal) => {
            (
                $file,
                include_bytes!(concat!("../../../identity/fonts/", $file)),
            )
        };
    }
    [
        font!("atkinson-hyperlegible-next-400-normal.ttf"),
        // For the italic of a preview in Files and of a scratchpad
        // not saved yet: without it, italic draws upright.
        font!("atkinson-hyperlegible-next-400-italic.ttf"),
        font!("atkinson-hyperlegible-next-600-normal.ttf"),
        font!("jetbrains-mono-400-normal.ttf"),
        font!("jetbrains-mono-400-italic.ttf"),
        font!("jetbrains-mono-700-normal.ttf"),
        font!("national-park-600-normal.ttf"),
        font!("national-park-800-normal.ttf"),
    ]
};

pub fn load_fonts(cx: &App) {
    let mut fonts: Vec<_> = FONTS
        .iter()
        .map(|(_, bytes)| Cow::Borrowed(*bytes))
        .collect();
    // The terminal's icons, which it falls back to.
    fonts.push(Cow::Borrowed(term::SYMBOLS_FONT));
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("ridge: the bundled fonts didn't load: {e}");
    }
}

/// The blaze orange of the wordmark's cursor.
const BLAZE: u32 = 0xe8743b;

/// A theme as the identity states it: the rest follows from these.
struct Def {
    name: &'static str,
    dark: bool,
    /// The high-contrast pair, whose derived colors are stronger.
    high: bool,
    bg: u32,
    chrome: u32,
    raised: u32,
    hover: u32,
    border: u32,
    text: u32,
    bright: u32,
    muted: u32,
    faint: u32,
    accent: u32,
    working: u32,
    input: u32,
    done: u32,
    idle: u32,
    error: u32,
    /// black red green yellow blue magenta cyan white, then the bright eight.
    ansi: [u32; 16],
}

/// In pairs, dark then light, in [`Pair`]'s order. Copied from
/// `identity/assets/themes.js`, where the contrast check runs.
#[rustfmt::skip]
const DEFS: [Def; 12] = [
    Def {
        name: "Dark",
        dark: true,
        high: false,
        bg: 0x131a21,
        chrome: 0x0e141a,
        raised: 0x1d2731,
        hover: 0x253241,
        border: 0x26323e,
        text: 0xc5d0da,
        bright: 0xeef3f7,
        muted: 0x8493a1,
        faint: 0x566472,
        accent: 0x6fb1e4,
        working: 0x6f9bc8,
        input: 0xe8b04f,
        done: 0x7fbf7a,
        idle: 0x5b6875,
        error: 0xe8705f,
        ansi: [
            0x1b242d, 0xe8705f, 0x8fc27e, 0xe0b060, 0x6fa8dc, 0xc58fd0, 0x6cc0c0, 0xb4c0cb,
            0x5f6d7b, 0xf08b7b, 0xa6d394, 0xf0c77a, 0x8fc1ee, 0xd9a8e2, 0x88d6d4, 0xeef3f7,
        ],
    },
    Def {
        name: "Light",
        dark: false,
        high: false,
        bg: 0xfbfcfd,
        chrome: 0xeef2f5,
        raised: 0xffffff,
        hover: 0xe2e8ee,
        border: 0xd3dbe2,
        text: 0x22303c,
        bright: 0x0c1722,
        muted: 0x5f6f80,
        faint: 0x94a1ad,
        accent: 0x2468a8,
        working: 0x3f6fa6,
        input: 0xb87a08,
        done: 0x39853f,
        idle: 0x94a1ad,
        error: 0xc8402f,
        ansi: [
            0x22303c, 0xc03a2b, 0x2f7a36, 0x8a6000, 0x2463a8, 0x8a4aa8, 0x1b7a80, 0x6b7b8a,
            0x556473, 0xa52a1e, 0x1f6a2a, 0x7a5400, 0x1a6fc2, 0x9a54bc, 0x117f85, 0x8c99a5,
        ],
    },
    Def {
        name: "Brown Mountain",
        dark: true,
        high: false,
        bg: 0x17130f,
        chrome: 0x110e0b,
        raised: 0x241e18,
        hover: 0x2f2720,
        border: 0x30281f,
        text: 0xd6cbbd,
        bright: 0xf6efe4,
        muted: 0x978a7d,
        faint: 0x65594e,
        accent: 0xf2894a,
        working: 0x7fa7c0,
        input: 0xf2c84b,
        done: 0x9cbf6a,
        idle: 0x6b5f53,
        error: 0xe8605a,
        ansi: [
            0x241e18, 0xe8605a, 0x9cbf6a, 0xe6b450, 0x7fa7c9, 0xc792b0, 0x7fbfae, 0xc4b8a9,
            0x74685c, 0xf07f74, 0xb4d483, 0xf5cd72, 0x9bbfe0, 0xdcaecb, 0x9ad6c5, 0xf6efe4,
        ],
    },
    Def {
        name: "Sourwood",
        dark: false,
        high: false,
        bg: 0xfdf9f0,
        chrome: 0xf3ecdd,
        raised: 0xfffdf7,
        hover: 0xe9e0cd,
        border: 0xdcd1ba,
        text: 0x33291d,
        bright: 0x1a130a,
        muted: 0x716349,
        faint: 0xa59880,
        accent: 0xa5540f,
        working: 0x3f6f8f,
        input: 0xa87400,
        done: 0x4f7f2e,
        idle: 0xa59880,
        error: 0xbf3b2b,
        ansi: [
            0x33291d, 0xb8372b, 0x467626, 0x8a6000, 0x2f6696, 0x8f4a7f, 0x1f7a70, 0x766852,
            0x5e5140, 0x9c2a20, 0x3a6a1e, 0x765200, 0x2474ae, 0xa05490, 0x148074, 0x93866f,
        ],
    },
    Def {
        name: "Black Balsam",
        dark: true,
        high: false,
        bg: 0x101814,
        chrome: 0x0b120f,
        raised: 0x1a2620,
        hover: 0x22312a,
        border: 0x24332b,
        text: 0xc3d1c8,
        bright: 0xecf4ee,
        muted: 0x82958a,
        faint: 0x54665d,
        accent: 0x7fd9c4,
        working: 0x79a8d0,
        input: 0xe8b860,
        done: 0x9ccc6a,
        idle: 0x5a6c62,
        error: 0xe87868,
        ansi: [
            0x1a2620, 0xe87868, 0x9ccc6a, 0xe0b860, 0x79a8d0, 0xc59ad0, 0x6fd0be, 0xb3c2b8,
            0x63766b, 0xf29385, 0xb4dc88, 0xefcd80, 0x98c0e4, 0xd9b3e2, 0x8fe3d2, 0xecf4ee,
        ],
    },
    Def {
        name: "Dogwood",
        dark: false,
        high: false,
        bg: 0xfcfdfa,
        chrome: 0xeff3ec,
        raised: 0xffffff,
        hover: 0xe3eadf,
        border: 0xd3dccf,
        text: 0x25302a,
        bright: 0x0f1812,
        muted: 0x5f6e65,
        faint: 0x96a39b,
        accent: 0x1a7462,
        working: 0x3d6e9c,
        input: 0xa87600,
        done: 0x4c8a2a,
        idle: 0x96a39b,
        error: 0xc0392f,
        ansi: [
            0x25302a, 0xc0392f, 0x3b7a27, 0x876200, 0x2a6a9e, 0x9a4a84, 0x17786a, 0x6a796f,
            0x55645a, 0xa32a22, 0x2f6e1e, 0x735300, 0x1f74b4, 0xa85892, 0x0d8274, 0x8d9a92,
        ],
    },
    Def {
        name: "Roan",
        dark: true,
        high: false,
        bg: 0x18141c,
        chrome: 0x120f15,
        raised: 0x251f2b,
        hover: 0x302838,
        border: 0x30293a,
        text: 0xd2c9d8,
        bright: 0xf4eef7,
        muted: 0x94899e,
        faint: 0x63586c,
        accent: 0xe884be,
        working: 0x8f9fe0,
        input: 0xecb65a,
        done: 0x86c58a,
        idle: 0x675d70,
        error: 0xee6a66,
        ansi: [
            0x251f2b, 0xee6a66, 0x86c58a, 0xe6b860, 0x8fa4e6, 0xe07ab8, 0x70c8cc, 0xc0b6c8,
            0x71667a, 0xf58a84, 0xa0d8a2, 0xf2cc80, 0xacbcf2, 0xee9ccc, 0x8edde0, 0xf4eef7,
        ],
    },
    Def {
        name: "Laurel",
        dark: false,
        high: false,
        bg: 0xfdfbfc,
        chrome: 0xf4eef1,
        raised: 0xffffff,
        hover: 0xeadfe5,
        border: 0xdfd2d9,
        text: 0x30262c,
        bright: 0x180f14,
        muted: 0x70616a,
        faint: 0xa3959c,
        accent: 0xa2366c,
        working: 0x4f62b0,
        input: 0xa87400,
        done: 0x3b8442,
        idle: 0xa3959c,
        error: 0xc43c32,
        ansi: [
            0x30262c, 0xc0392f, 0x327a39, 0x876200, 0x3f5cb0, 0xa83a72, 0x17777e, 0x76686f,
            0x5e5057, 0xa22a22, 0x256e2c, 0x735200, 0x4668c6, 0xb84884, 0x0d7d85, 0x93868d,
        ],
    },
    Def {
        name: "Camp Blanket",
        dark: true,
        high: false,
        bg: 0x2b2a29,
        chrome: 0x373634,
        raised: 0x42403e,
        hover: 0x4d4b48,
        border: 0x595753,
        text: 0xe9e3d5,
        bright: 0xfdf9ef,
        muted: 0xaaa69c,
        faint: 0x7b7872,
        accent: 0xf0854f,
        working: 0x94a8c4,
        input: 0xf0c35a,
        done: 0x9dbb73,
        idle: 0x807d76,
        error: 0xee6a5c,
        ansi: [
            0x42403e, 0xe86e62, 0xa3bf7a, 0xe3b95e, 0x93a9c9, 0xc99ab8, 0x8fbfb5, 0xcfc9bb,
            0x8c8982, 0xf58a7c, 0xbbd494, 0xf0cd80, 0xafc3de, 0xdcb3cd, 0xa8d5cb, 0xfdf9ef,
        ],
    },
    Def {
        name: "Gray Wool",
        dark: false,
        high: false,
        bg: 0xd9d7d2,
        chrome: 0xc9c7c1,
        raised: 0xe6e4df,
        hover: 0xbdbbb4,
        border: 0xa9a69f,
        text: 0x201f1d,
        bright: 0x0b0b0a,
        muted: 0x54514c,
        faint: 0x85827c,
        accent: 0x91300c,
        working: 0x3f5068,
        input: 0x7a5500,
        done: 0x3f6a1f,
        idle: 0x85827c,
        error: 0xa01f24,
        ansi: [
            0x262523, 0xa01f24, 0x3a6519, 0x735000, 0x2f4f7c, 0x7d3f6b, 0x12665d, 0xb3b0a9,
            0x55524d, 0x871a1e, 0x2f5913, 0x604300, 0x28598f, 0x864478, 0x0b665f, 0x7a7771,
        ],
    },
    Def {
        name: "High Contrast",
        dark: true,
        high: true,
        bg: 0x000000,
        chrome: 0x000000,
        raised: 0x1f1f1f,
        hover: 0x303030,
        border: 0x8c8c8c,
        text: 0xffffff,
        bright: 0xffffff,
        muted: 0xc6c6c6,
        faint: 0x9a9a9a,
        accent: 0xff9550,
        working: 0x79b8ff,
        input: 0xffd24a,
        done: 0x6fe07a,
        idle: 0xa0a0a0,
        error: 0xff7b72,
        ansi: [
            0x2b2b2b, 0xff7b72, 0x6fe07a, 0xffd24a, 0x79b8ff, 0xe6a3ff, 0x5fe3e3, 0xe0e0e0,
            0xa0a0a0, 0xffa198, 0x9af0a0, 0xffe27a, 0xa9d1ff, 0xf0c2ff, 0x9af2f2, 0xffffff,
        ],
    },
    Def {
        name: "High Contrast Light",
        dark: false,
        high: true,
        bg: 0xffffff,
        chrome: 0xffffff,
        raised: 0xe4e4e4,
        hover: 0xd0d0d0,
        border: 0x595959,
        text: 0x000000,
        bright: 0x000000,
        muted: 0x3a3a3a,
        faint: 0x595959,
        accent: 0x8f2f00,
        working: 0x0040b0,
        input: 0x8a5a00,
        done: 0x0b6b1f,
        idle: 0x6e6e6e,
        error: 0xb00020,
        ansi: [
            0x000000, 0xb00020, 0x0b5c1a, 0x6b4a00, 0x0040b0, 0x7a2a9a, 0x005a66, 0xb0b0b0,
            0x4a4a4a, 0x8f0018, 0x08501a, 0x5c3f00, 0x0033a0, 0x6a1f8a, 0x004d59, 0x6e6e6e,
        ],
    },
];

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// As `#rrggbb`, or `rgba(…)` when not opaque.
fn hex(h: Hsla) -> String {
    let c = Rgba::from(h);
    let b = |v: f32| (v * 255.).round() as u8;
    if c.a < 1. {
        format!("rgba({}, {}, {}, {:.2})", b(c.r), b(c.g), b(c.b), c.a)
    } else {
        format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
    }
}

fn rgb8(h: u32) -> term::Rgb {
    term::Rgb {
        r: (h >> 16) as u8,
        g: (h >> 8) as u8,
        b: h as u8,
    }
}

/// `a` with `k` of `b` mixed in, channel by channel in sRGB, rounded, as
/// `themes.js` mixes.
fn mix(a: u32, b: u32, k: f32) -> u32 {
    let ch = |h: u32, s: u32| ((h >> s) & 0xff) as f32;
    [16, 8, 0].iter().fold(0, |out, &s| {
        let v = (ch(a, s) * (1. - k) + ch(b, s) * k).round() as u32;
        out | (v.min(255) << s)
    })
}

/// `a` with `k` of `b` mixed in, in Oklab, as CSS's `color-mix(in oklab)`.
fn mix_oklab(a: u32, b: u32, k: f32) -> Hsla {
    let (a, b) = (oklab(a), oklab(b));
    let lab: [f32; 3] = std::array::from_fn(|i| a[i] * (1. - k) + b[i] * k);
    let [r, g, b] = from_oklab(lab);
    Rgba { r, g, b, a: 1. }.into()
}

fn oklab(hex: u32) -> [f32; 3] {
    let lin = |s: u32| {
        let v = ((hex >> s) & 0xff) as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(16), lin(8), lin(0));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let srgb = |v: f32| {
        let v = v.clamp(0., 1.);
        if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    };
    [
        srgb(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        srgb(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_),
        srgb(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
    ]
}

impl Def {
    /// The theme, with what follows from the stated colors worked out by
    /// the rule at the end of `themes.js`: the changes view's colors are the
    /// terminal's, so a diff in a file and one in a terminal agree.
    fn theme(&self) -> Theme {
        let a = &self.ansi;
        let select = match (self.high, self.dark) {
            (true, true) => 0.4,
            (true, false) => 0.25,
            (false, true) => 0.2,
            (false, false) => 0.18,
        };
        let tint = if self.high { 0.22 } else { 0.13 };
        let faded = |hex: u32| Hsla { a: tint, ..c(hex) };
        Theme {
            name: self.name,
            dark: self.dark,
            bg: c(self.bg),
            chrome: c(self.chrome),
            raised: c(self.raised),
            hover: c(self.hover),
            border: c(self.border),
            text: c(self.text),
            bright: c(self.bright),
            muted: c(self.muted),
            faint: c(self.faint),
            accent: c(self.accent),
            working: c(self.working),
            input: c(self.input),
            done: c(self.done),
            idle: c(self.idle),
            error: c(self.error),
            added: c(a[2]),
            modified: c(a[3]),
            deleted: c(a[1]),
            renamed: c(a[4]),
            merged: c(a[5]),
            folder: c(mix(a[3], self.muted, 0.4)),
            added_bg: faded(a[2]),
            deleted_bg: faded(a[1]),
            select: c(mix(self.bg, self.accent, select)),
            blaze: c(BLAZE),
            ridges: [0.1, 0.18, 0.27, 0.37, 0.48, 0.6].map(|k| mix_oklab(self.bg, self.accent, k)),
            terminal: Colors {
                foreground: rgb8(self.text),
                background: rgb8(self.bg),
                cursor: rgb8(self.text),
                ansi: a.map(rgb8),
                dark: self.dark,
            },
        }
    }
}

impl Theme {
    pub fn new(pair: Pair, dark: bool) -> Self {
        DEFS[pair as usize * 2 + usize::from(!dark)].theme()
    }

    /// The pair's theme for the system's appearance.
    pub fn for_appearance(pair: Pair, appearance: WindowAppearance) -> Self {
        let dark = match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => true,
            WindowAppearance::Light | WindowAppearance::VibrantLight => false,
        };
        Self::new(pair, dark)
    }

    /// The terminal's palette by number, as `#rrggbb`.
    fn ansi_hex(&self, i: usize) -> String {
        let c = self.terminal.ansi[i];
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    }

    /// The theme as CSS variables, for a markdown page.
    pub fn page_css(&self) -> String {
        let mut vars = vec![
            ("bg", hex(self.bg)),
            ("subtle", hex(self.raised)),
            ("border", hex(self.border)),
            ("text", hex(self.text)),
            ("bright", hex(self.bright)),
            ("muted", hex(self.muted)),
            ("link", hex(self.accent)),
            ("added", hex(self.added)),
            ("deleted", hex(self.deleted)),
            ("added-bg", hex(self.added_bg)),
            ("deleted-bg", hex(self.deleted_bg)),
        ];
        vars.extend(self.syntax().into_iter().map(|(k, v)| match k {
            "comment" => ("s-comment", v),
            "keyword" => ("s-keyword", v),
            "string" => ("s-string", v),
            "escape" => ("s-escape", v),
            "number" => ("s-number", v),
            "function" => ("s-function", v),
            "type" => ("s-type", v),
            "variable" => ("s-variable", v),
            "property" => ("s-property", v),
            "punctuation" => ("s-punctuation", v),
            "title" => ("s-title", v),
            _ => ("s-link", v),
        }));
        let scheme = if self.dark { "dark" } else { "light" };
        let body: String = vars.iter().map(|(k, v)| format!("--{k}:{v};")).collect();
        // The background here too, not only in the page's stylesheet, so
        // its first paint is in it.
        format!(":root{{color-scheme:{scheme};{body}background:var(--bg)}}")
    }

    /// The colors of what a browser page's view draws itself: its
    /// background, which covers a markdown page while it loads, is the
    /// page's own.
    pub fn page_palette(&self) -> browser::Palette {
        browser::Palette {
            bg: self.bg,
            raised: self.raised,
            hover: self.hover,
            border: self.border,
            text: self.text,
            bright: self.bright,
            accent: self.accent,
            select: self.select,
            error: self.error,
            cursor: self.blaze,
        }
    }

    /// Code's colors, from the terminal's palette, so code in a file and in
    /// a terminal agree: keywords magenta, strings green, numbers and
    /// constants yellow, functions blue, types cyan, comments muted.
    pub fn syntax(&self) -> Vec<(&'static str, String)> {
        let a = |i| self.ansi_hex(i);
        vec![
            ("comment", hex(self.muted)),
            ("keyword", a(5)),
            ("string", a(2)),
            ("escape", a(6)),
            ("number", a(3)),
            ("function", a(4)),
            ("type", a(6)),
            ("variable", a(1)),
            ("property", hex(self.text)),
            ("punctuation", hex(self.muted)),
            ("title", hex(self.bright)),
            ("link", hex(self.accent)),
        ]
    }

    /// The editor's highlighting, from [`Self::syntax`].
    fn highlight(&self) -> gpui_kit::component::highlighter::HighlightTheme {
        let s: std::collections::HashMap<_, _> = self.syntax().into_iter().collect();
        let plain = |k: &str| serde_json::json!({ "color": s[k] });
        let italic = |k: &str| serde_json::json!({ "color": s[k], "font_style": "italic" });
        // Each of tree-sitter's names, and which of `syntax` it takes.
        #[rustfmt::skip]
        let names = [
            ("attribute", "number"), ("boolean", "number"), ("constant", "number"),
            ("number", "number"), ("constructor", "type"), ("enum", "type"),
            ("type", "type"), ("variant", "type"), ("embedded", "property"),
            ("property", "property"), ("function", "function"), ("tag", "function"),
            ("keyword", "keyword"), ("label", "keyword"), ("preproc", "keyword"),
            ("punctuation.list_marker", "keyword"), ("punctuation.special", "keyword"),
            ("link_text", "link"), ("operator", "punctuation"),
            ("punctuation", "punctuation"), ("punctuation.bracket", "punctuation"),
            ("punctuation.delimiter", "punctuation"), ("string", "string"),
            ("text.code.span", "string"), ("text.literal", "string"),
            ("string.escape", "escape"), ("string.regex", "escape"),
            ("string.special", "escape"), ("string.special.symbol", "escape"),
            ("tag.doctype", "comment"), ("variable.special", "variable"),
        ];
        let mut syntax: serde_json::Map<_, _> = (names.iter())
            .map(|(name, k)| (name.to_string(), plain(k)))
            .collect();
        for name in ["comment", "comment_doc", "link_uri"] {
            syntax.insert(name.into(), italic("comment"));
        }
        syntax.insert(
            "emphasis".into(),
            serde_json::json!({ "font_style": "italic" }),
        );
        syntax.insert(
            "emphasis.strong".into(),
            serde_json::json!({ "font_weight": 700 }),
        );
        syntax.insert(
            "title".into(),
            serde_json::json!({ "color": s["title"], "font_weight": 700 }),
        );
        let json = serde_json::json!({
            "name": self.name,
            "appearance": if self.dark { "dark" } else { "light" },
            "style": {
                "editor.background": hex(self.bg),
                "editor.foreground": hex(self.text),
                "editor.active_line.background": hex(self.raised),
                "editor.line_number": hex(self.faint),
                "editor.active_line_number": hex(self.muted),
                "editor.invisible": hex(self.faint),
                "error": hex(self.error),
                "warning": hex(self.input),
                "info": hex(self.working),
                "success": hex(self.done),
                "hint": hex(self.muted),
                "created": hex(self.added),
                "modified": hex(self.modified),
                "deleted": hex(self.deleted),
                "syntax": syntax,
            },
        });
        serde_json::from_value(json).expect("the highlight theme is written to its schema")
    }

    /// gpui-component's theme, for the editor, to match: its colors, its
    /// highlighting and the fonts.
    pub fn apply_to_components(&self, window: Option<&mut gpui::Window>, cx: &mut App) {
        use gpui_kit::component::{Theme as Components, ThemeMode};
        let mode = if self.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Components::change(mode, window, cx);
        // Through `update`, so the tokens the components paint their
        // backgrounds from, such as the find bar's, take these colors too.
        Components::update(cx, |theme| self.set_components(theme));
    }

    fn set_components(&self, theme: &mut gpui_kit::component::Theme) {
        theme.font_family = UI_FONT.into();
        theme.mono_font_family = mono();
        // 9pt, as the terminal draws.
        theme.mono_font_size = gpui::px(12.);
        theme.highlight_theme = std::sync::Arc::new(self.highlight());
        theme.background = self.bg;
        theme.foreground = self.text;
        theme.border = self.border;
        theme.input = self.border;
        theme.ring = self.accent;
        // Blaze orange, as the identity draws the cursor of the app's own
        // fields, the editor's with them.
        theme.caret = self.blaze;
        theme.selection = self.select;
        theme.muted = self.raised;
        theme.muted_foreground = self.muted;
        theme.accent = self.hover;
        theme.accent_foreground = self.bright;
        theme.primary = self.accent;
        theme.primary_foreground = self.bg;
        theme.popover = self.raised;
        theme.popover_foreground = self.text;
        // The find bar's buttons, and the fold arrows: their icons, and
        // their backgrounds hovered, pressed and on.
        theme.secondary = self.raised;
        theme.secondary_foreground = self.text;
        theme.secondary_hover = self.hover;
        theme.secondary_active = self.hover;
        theme.button = self.raised;
        theme.button_foreground = self.text;
        theme.button_hover = self.hover;
        theme.button_active = self.hover;
        theme.link = self.accent;
        theme.scrollbar = gpui::transparent_black();
        theme.scrollbar_thumb = Hsla {
            a: 0.5,
            ..self.faint
        };
        theme.scrollbar_thumb_hover = self.faint;
    }

    pub fn get(cx: &App) -> Self {
        *cx.global::<Self>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pair_has_a_dark_theme_and_a_light_one() {
        for pair in Pair::ALL {
            assert!(Theme::new(pair, true).dark);
            assert!(!Theme::new(pair, false).dark);
        }
        assert_eq!(Theme::new(Pair::Warm, true).name, "Brown Mountain");
        assert_eq!(Theme::new(Pair::Warm, false).name, "Sourwood");
        assert_eq!(
            Theme::new(Pair::Contrast, false).name,
            "High Contrast Light"
        );
    }

    #[test]
    fn the_themes_are_the_identitys() {
        let js = include_str!("../../../identity/assets/themes.js");
        let table = &js[..js.find("// The changes view's colors").unwrap()];
        let blocks: Vec<&str> = table.split("\n  {\n").skip(1).collect();
        assert_eq!(blocks.len(), DEFS.len(), "as many themes as themes.js");
        let hex = |s: &str| u32::from_str_radix(&s[..6], 16).unwrap();
        for (block, def) in blocks.iter().zip(&DEFS) {
            let value = |k: &str| {
                let key = format!("\n    {k}: ");
                let at = block.find(&key).unwrap_or_else(|| panic!("{k} in {block}"));
                &block[at + key.len()..]
            };
            let name = value("name");
            assert!(name.starts_with(&format!("\"{}\"", def.name)), "{name}");
            assert_eq!(value("dark").starts_with("true"), def.dark, "{}", def.name);
            assert_eq!(block.contains("\n    high: true"), def.high, "{}", def.name);
            #[rustfmt::skip]
            let colors = [
                ("bg", def.bg), ("chrome", def.chrome), ("raised", def.raised),
                ("hover", def.hover), ("border", def.border), ("text", def.text),
                ("bright", def.bright), ("muted", def.muted), ("faint", def.faint),
                ("accent", def.accent), ("working", def.working), ("input", def.input),
                ("done", def.done), ("idle", def.idle), ("error", def.error),
            ];
            for (k, mine) in colors {
                assert_eq!(hex(&value(k)[2..]), mine, "{}'s {k}", def.name);
            }
            let ansi = value("ansi");
            let ansi = &ansi[..ansi.find(']').unwrap()];
            let theirs: Vec<u32> = ansi.split("\"#").skip(1).map(hex).collect();
            assert_eq!(theirs, def.ansi, "{}'s ansi", def.name);
        }
    }

    #[test]
    fn mixes_as_the_identity_does() {
        // themes.js: Dark's folder is its yellow with 40% of muted.
        assert_eq!(mix(0xe0b060, 0x8493a1, 0.4), 0xbba47a);
        // CSS: color-mix(in oklab, white 50%, black) is about #636363.
        let gray = Rgba::from(mix_oklab(0x000000, 0xffffff, 0.5));
        assert!((gray.r - 0x63 as f32 / 255.).abs() < 0.01, "{gray:?}");
        // The ends are the colors themselves.
        let ends = Rgba::from(mix_oklab(0x131a21, 0x6fb1e4, 1.));
        assert!((ends.b - 0xe4 as f32 / 255.).abs() < 0.005, "{ends:?}");
    }

    #[test]
    fn a_page_gets_the_theme_as_css() {
        let css = Theme::new(Pair::House, true).page_css();
        assert!(
            css.starts_with(":root{color-scheme:dark;--bg:#131a21;"),
            "{css}"
        );
        assert!(css.contains("--s-keyword:#c58fd0;"), "{css}");
        assert!(
            css.contains("--added-bg:rgba(143, 194, 126, 0.13);"),
            "{css}"
        );
    }

    /// What covers a markdown page while it loads, and the area under its
    /// view, is the page's own background, in every theme.
    #[test]
    fn a_loading_page_is_covered_in_its_own_background() {
        for pair in Pair::ALL {
            for dark in [true, false] {
                let t = Theme::new(pair, dark);
                let css = t.page_css();
                let bg = css.split("--bg:").nth(1).and_then(|r| r.split(';').next());
                assert_eq!(bg, Some(hex(t.page_palette().bg).as_str()), "{css}");
                let scheme = if dark { "dark" } else { "light" };
                assert!(
                    css.starts_with(&format!(":root{{color-scheme:{scheme};"))
                        && css.ends_with("background:var(--bg)}"),
                    "{css}"
                );
            }
        }
    }

    #[test]
    fn the_editor_gets_the_themes_highlighting() {
        for pair in Pair::ALL {
            for dark in [true, false] {
                let t = Theme::new(pair, dark);
                let h = t.highlight();
                assert!(h.keyword.is_some() && h.comment_doc.is_some() && h.type_.is_some());
                assert_eq!(h.style.editor_background, Some(t.bg));
            }
        }
    }
}
