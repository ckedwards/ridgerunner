//! The terminal view: libghostty-vt's screen drawn with GPUI, from the
//! terminal spike (`experiments/terminal`), with its PTY behind [`Pty`] so
//! that a session in `ridged` can stand in for it.

use std::{
    io::Write,
    ops::Range,
    time::{Duration, Instant},
};

use gpui::{
    App, BorderStyle, Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase,
    ElementInputHandler, Entity, FocusHandle, Font, FontFallbacks, FontFeatures, FontStyle,
    FontWeight, Hsla, KeyDownEvent, KeyUpEvent, Modifiers, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    ShapedLine, SharedString, StrikethroughStyle, TextAlign, TextRun, UTF16Selection,
    UnderlineStyle, Window, canvas, div, fill, outline, point, prelude::*, px, size,
};
use libghostty_vt::{
    Terminal,
    color::Rgb,
    effect::{self, ClipboardMime},
    fmt::{Format, Formatter},
    key,
    mode::Mode,
    mouse, paste,
    point::{Coordinate, Point as GridPoint},
    render::{CellIterator, RenderState, RowIterator},
    report::{ColorScheme, SizeReportSize},
    screen::CellWide,
    selection::gesture::{DragEvent, Geometry, Gesture, PressEvent, ReleaseEvent},
    style::Underline,
    terminal::{CursorStyle as TermCursor, ScrollViewport},
};

use crate::links::{self, Found};
use crate::{Colors, Pty, keys};
use std::sync::Arc;

type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

pub const TERM: &str = "xterm-256color";
/// Space between the window edge and the grid, in logical pixels.
const PADDING: f32 = 4.0;
/// Lines of scrollback each new terminal keeps: a setting, 10,000 to start.
static SCROLLBACK_LINES: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(10_000);

/// Sets the scrollback of terminals opened from now on.
pub fn set_scrollback_lines(lines: usize) {
    SCROLLBACK_LINES.store(lines, std::sync::atomic::Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// The terminal's effects: what libghostty asks of its embedder
// ---------------------------------------------------------------------------

/// Answers the terminal's queries and carries its replies to the PTY.
struct Handler {
    writer: Arc<dyn Pty>,
    /// While a replay is fed: the terminal's answers to the queries in it
    /// are dropped.
    muted: bool,
    /// Which scheme to report to a program that asks.
    dark: bool,
    cols: u16,
    rows: u16,
    cell_width: u32,
    cell_height: u32,
}

impl effect::OnPtyWrite for Handler {
    fn on_pty_write(&mut self, _terminal: &Terminal<'_>, data: &[u8]) {
        if !self.muted {
            self.writer.input(data);
        }
    }
}

impl effect::OnSize for Handler {
    fn on_size(&mut self, _terminal: &Terminal<'_>) -> Option<SizeReportSize> {
        Some(SizeReportSize {
            rows: self.rows,
            columns: self.cols,
            cell_width: self.cell_width,
            cell_height: self.cell_height,
        })
    }
}

impl effect::OnDeviceAttributes for Handler {
    fn on_device_attributes(
        &mut self,
        _terminal: &Terminal<'_>,
    ) -> Option<effect::DeviceAttributes> {
        Some(effect::DeviceAttributes {
            primary: effect::PrimaryDeviceAttributes::new(
                effect::ConformanceLevel::VT220,
                &[
                    effect::DeviceAttributeFeature::COLUMNS_132,
                    effect::DeviceAttributeFeature::SELECTIVE_ERASE,
                    effect::DeviceAttributeFeature::ANSI_COLOR,
                ],
            ),
            secondary: effect::SecondaryDeviceAttributes {
                device_type: effect::DeviceType::VT220,
                firmware_version: 1,
                rom_cartridge: 0,
            },
            tertiary: effect::TertiaryDeviceAttributes::default(),
        })
    }
}

impl effect::OnXtversion for Handler {
    fn on_xtversion<'t>(&mut self, _terminal: &'t Terminal<'_>) -> Option<&'t [u8]> {
        Some(b"ridgerunner")
    }
}

impl effect::OnColorScheme for Handler {
    fn on_color_scheme(&mut self, _terminal: &Terminal<'_>) -> Option<ColorScheme> {
        Some(if self.dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        })
    }
}

// ---------------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------------

/// Cell size, in device pixels so cells sit on whole pixels, and the fonts.
#[derive(Clone)]
struct Metrics {
    scale: f32,
    font_size: Pixels,
    cell_w_dev: u32,
    cell_h_dev: u32,
    font: Font,
}

impl Metrics {
    fn cell_w(&self) -> Pixels {
        px(self.cell_w_dev as f32 / self.scale)
    }
    fn cell_h(&self) -> Pixels {
        px(self.cell_h_dev as f32 / self.scale)
    }
}

pub struct TerminalView {
    pub focus: FocusHandle,
    pty: Arc<dyn Pty>,
    term: Terminal<'static>,
    render_state: RenderState<'static>,
    row_it: RowIterator<'static>,
    cell_it: CellIterator<'static>,
    key_encoder: key::Encoder<'static>,
    key_event: key::Event<'static>,
    mouse_encoder: mouse::Encoder<'static>,
    mouse_event: mouse::Event<'static>,
    gesture: Gesture<'static>,
    press_event: PressEvent<'static>,
    release_event: ReleaseEvent<'static>,
    drag_event: DragEvent<'static>,
    started: Instant,
    /// The left button was pressed in the terminal and hasn't come up.
    left_down: bool,
    /// The buttons whose press went to the program and haven't come up,
    /// as `button_bit`s: each gets its release, once.
    sent: u8,
    family: SharedString,
    points: f32,
    metrics: Option<Metrics>,
    /// The grid's bounds in the last frame, for mapping the mouse to cells.
    grid_bounds: Bounds<Pixels>,
    /// The cursor cell in the last frame, for placing the IME's popup.
    cursor_bounds: Option<Bounds<Pixels>>,
    /// Text the input method is composing, drawn at the cursor.
    marked: Option<String>,
    /// Scroll left over from pixel deltas, in lines.
    scroll_remainder: f32,
    /// Lines of scrollback per line of trackpad movement.
    scroll_multiplier: f32,
    /// A key the app kept for itself (copy, paste), whose release the
    /// program must not see either.
    swallowed: Option<String>,
    colors: Colors,
    /// Where the pointer was last over the grid.
    pointer: Option<Point<Pixels>>,
    /// Ctrl (Cmd on macOS) was held, as last heard: what the pointer is
    /// over is a link.
    link_keys: bool,
    /// The path or address under the pointer while the keys are held.
    link: Option<Hovered>,
    /// A press opened a link: its release isn't the program's either.
    link_pressed: bool,
    /// The link last clicked, where, and its row, for a note if it leads
    /// nowhere.
    clicked: Option<(Link, Point<Pixels>, Anchor)>,
    /// What's said by the pointer when a click led nowhere.
    note: Option<Note>,
    notes: usize,
}

/// Said by the pointer for two seconds after a link clicked led nowhere:
/// "No file at" and the path looked for.
/// The row of the terminal a note belongs to: where it is in the viewport,
/// and its text, to find it again once the text has moved.
#[derive(Clone, Debug, PartialEq)]
struct Anchor {
    row: u32,
    text: String,
}

struct Note {
    lead: String,
    path: String,
    at: Point<Pixels>,
    anchor: Anchor,
    /// Restarts the fade for each note.
    id: usize,
    shown: Instant,
    /// The pointer went away from it, done with it: fading out quickly,
    /// from how faded it was then.
    leaving: Option<f32>,
    _gone: gpui::Task<()>,
    /// Its row out of sight: fading if it's still gone after a moment.
    lost: Option<gpui::Task<()>>,
}

/// How long a note shows, fading out over its last part.
const NOTE_SHOWN: Duration = Duration::from_millis(2400);
/// How quickly it fades once the pointer goes away from it.
const NOTE_LEAVING: Duration = Duration::from_millis(250);
/// How far the pointer goes from where it clicked to be done with the note.
const NOTE_AWAY: f32 = 100.;
/// How long a note's row may be out of sight before the note fades.
const NOTE_LOST: Duration = Duration::from_millis(120);

/// A note's path, given up in its middle to fit, and its left edge, in a
/// terminal `width` wide with cells `cw` wide, for a click at `x`: inside
/// the terminal, a little left of the click where it fits. Its width is
/// worked out, not measured: the path is in the terminal's font and size, a
/// cell a char, and the lead is taken at a little more than its font's
/// usual width.
fn note_fit(lead: &str, path: &str, width: f32, cw: f32, x: f32) -> (String, f32) {
    let lead = lead.chars().count() as f32 * 7.;
    // Border, padding, the dot and the gaps either side of the lead.
    let frame = 2. + 20. + 6. + 8. + 8.;
    let room = (width - 8. - frame - lead) / cw;
    let path = links::elide(path, room.max(8.) as usize);
    let wide = frame + lead + path.chars().count() as f32 * cw;
    let left = (x - 40.).min(width - 4. - wide).max(4.);
    (path, left)
}

/// A note's opacity, `t` of the way through [`NOTE_SHOWN`].
fn note_opacity(t: f32) -> f32 {
    match t {
        t if t < 0.06 => t / 0.06,
        t if t > 0.7 => ((1.0 - t) / 0.3).max(0.),
        _ => 1.0,
    }
}

/// A path or an address in a terminal's text, and the folder the shell said
/// it was in (OSC 7), for a relative path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub found: Found,
    pub pwd: Option<String>,
}

/// What a terminal asks of whoever shows it about the link under the
/// pointer, held with Ctrl (Cmd on macOS).
pub enum LinkEvent {
    /// Whether it leads anywhere: answer with [`TerminalView::link_checked`].
    /// It's underlined only once it does.
    Check(Link),
    /// Clicked: open it.
    Open(Link),
}

impl gpui::EventEmitter<LinkEvent> for TerminalView {}

/// A link's cells on screen, by column, row and width.
type LinkCells = Vec<(u16, u32, u8)>;

/// The link under the pointer: its cells on screen, and whether it leads
/// anywhere.
struct Hovered {
    cells: LinkCells,
    link: Link,
    ok: bool,
}

impl Hovered {
    fn covers(&self, at: GridPoint) -> bool {
        let GridPoint::Viewport(Coordinate { x, y }) = at else {
            return false;
        };
        (self.cells.iter()).any(|&(col, row, w)| row == y && (col..col + w as u16).contains(&x))
    }
}

/// The font the terminal falls back to for glyphs its own lacks, a prompt's
/// icons among them: Symbols Nerd Font Mono, which only has icons. The app
/// loads it (`fonts/README.md`).
pub const SYMBOLS_FONT: &[u8] = include_bytes!("../fonts/SymbolsNerdFontMono-Regular.ttf");
const SYMBOLS_FAMILY: &str = "Symbols Nerd Font Mono";

/// The terminal's font: `RIDGE_FONT`, else JetBrains Mono, which the app
/// bundles. Icons come from [`SYMBOLS_FONT`].
pub fn font_family() -> SharedString {
    std::env::var("RIDGE_FONT")
        .unwrap_or_else(|_| "JetBrains Mono".into())
        .into()
}

impl TerminalView {
    pub fn new(pty: Arc<dyn Pty>, colors: Colors, cx: &mut Context<Self>) -> Result<Self> {
        let family = font_family();
        let points = std::env::var("RIDGE_FONT_SIZE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(9.0);
        let (cols, rows) = pty.size();
        let term = new_terminal(pty.clone(), &colors, cols, rows)?;

        let mut press_event = PressEvent::new()?;
        press_event.set_repeat_interval(Duration::from_millis(500))?;

        Ok(Self {
            focus: cx.focus_handle(),
            pty,
            term,
            render_state: RenderState::new()?,
            row_it: RowIterator::new()?,
            cell_it: CellIterator::new()?,
            key_encoder: key::Encoder::new()?,
            key_event: key::Event::new()?,
            mouse_encoder: mouse::Encoder::new()?,
            mouse_event: mouse::Event::new()?,
            gesture: Gesture::new()?,
            press_event,
            release_event: ReleaseEvent::new()?,
            drag_event: DragEvent::new()?,
            started: Instant::now(),
            left_down: false,
            sent: 0,
            family,
            points,
            metrics: None,
            grid_bounds: Bounds::default(),
            cursor_bounds: None,
            marked: None,
            scroll_remainder: 0.0,
            scroll_multiplier: std::env::var("RIDGE_SCROLL_MULTIPLIER")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(3.0),
            swallowed: None,
            colors,
            pointer: None,
            link_keys: false,
            link: None,
            link_pressed: false,
            clicked: None,
            note: None,
            notes: 0,
        })
    }

    fn write_pty(&mut self, data: &[u8]) {
        if !data.is_empty() {
            self.pty.input(data);
        }
    }

    /// The session's output.
    pub fn feed(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.term.vt_write(bytes);
        self.follow_note(cx);
        self.find_link(cx);
        cx.notify();
    }

    /// A session's recent output, fed without answering its queries.
    pub fn replay(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if bytes.is_empty() {
            return;
        }
        if let Ok(h) = self.term.effect_handler_mut::<Handler>() {
            h.muted = true;
        }
        self.term.vt_write(bytes);
        if let Ok(h) = self.term.effect_handler_mut::<Handler>() {
            h.muted = false;
        }
        cx.notify();
    }

    /// Starts over with an empty terminal, for a session's replayed output
    /// after attaching again.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        let (cols, rows) = self.pty.size();
        if let Ok(term) = new_terminal(self.pty.clone(), &self.colors, cols, rows) {
            self.term = term;
            if let Some(m) = self.metrics.clone() {
                let _ = self.term.resize(cols, rows, m.cell_w_dev, m.cell_h_dev);
            }
        }
        cx.notify();
    }

    /// New colors, as when the system switches between light and dark. A
    /// program that asked to hear of it (mode 2031) is told the new scheme.
    pub fn set_colors(&mut self, colors: Colors, cx: &mut Context<Self>) {
        if colors == self.colors {
            return;
        }
        let _ = colors.apply(&mut self.term);
        if let Ok(h) = self.term.effect_handler_mut::<Handler>() {
            h.dark = colors.dark;
        }
        if self.term.mode(Mode::COLOR_SCHEME_REPORT).unwrap_or(false) {
            let scheme = if colors.dark {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            };
            let mut buf = [0u8; 16];
            if let Ok(n) = scheme.encode(&mut buf) {
                self.pty.input(&buf[..n]);
            }
        }
        self.colors = colors;
        cx.notify();
    }

    /// Typing goes to the live screen, as in other terminals.
    fn snap_to_bottom(&mut self) {
        if !self.term.viewport_active().unwrap_or(true) {
            let _ = self.term.scroll_viewport(ScrollViewport::Bottom);
        }
    }

    // --- Size ---

    fn metrics(&mut self, window: &mut Window) -> Metrics {
        let scale = window.scale_factor();
        if let Some(m) = &self.metrics
            && m.scale == scale
        {
            return m.clone();
        }
        let mut font = gpui::font(self.family.clone());
        font.features = FontFeatures::disable_ligatures();
        font.fallbacks = Some(FontFallbacks::from_fonts(vec![SYMBOLS_FAMILY.into()]));
        // Points to logical pixels, as GPUI's own text sizes are.
        let font_size = px(self.points * 96.0 / 72.0).round();
        let text = window.text_system();
        let font_id = text.resolve_font(&font);
        let advance = text
            .advance(font_id, font_size, 'M')
            .map(|s| s.width)
            .unwrap_or(font_size * 0.6);
        let ascent = text.ascent(font_id, font_size);
        let descent = text.descent(font_id, font_size).abs();
        let line = (ascent + descent).max(font_size) * 1.15;
        let m = Metrics {
            scale,
            font_size,
            cell_w_dev: (f32::from(advance) * scale).round().max(1.0) as u32,
            cell_h_dev: (f32::from(line) * scale).round().max(1.0) as u32,
            font,
        };
        self.metrics = Some(m.clone());
        m
    }

    /// Fit the grid to the element, and tell the program if it changed.
    fn fit(&mut self, bounds: Bounds<Pixels>, m: &Metrics) {
        let pad = px(PADDING);
        let cols = ((bounds.size.width - pad * 2.0) / m.cell_w())
            .floor()
            .max(1.0) as u16;
        let rows = ((bounds.size.height - pad * 2.0) / m.cell_h())
            .floor()
            .max(1.0) as u16;
        self.grid_bounds = Bounds::new(
            bounds.origin + point(pad, pad),
            size(m.cell_w() * cols as f32, m.cell_h() * rows as f32),
        );
        let (old_cols, old_rows) = (self.term.cols().unwrap_or(0), self.term.rows().unwrap_or(0));
        let handler_stale = self
            .term
            .effect_handler::<Handler>()
            .map(|h| h.cell_width != m.cell_w_dev || h.cell_height != m.cell_h_dev)
            .unwrap_or(false);
        if cols == old_cols && rows == old_rows && !handler_stale {
            return;
        }
        let _ = self.term.resize(cols, rows, m.cell_w_dev, m.cell_h_dev);
        if let Ok(h) = self.term.effect_handler_mut::<Handler>() {
            h.cols = cols;
            h.rows = rows;
            h.cell_width = m.cell_w_dev;
            h.cell_height = m.cell_h_dev;
        }
        self.pty.resize(cols, rows);
    }

    // --- Drawing ---

    fn build_frame(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Result<Frame> {
        let m = self.metrics(window);
        self.fit(bounds, &m);
        let (cw, ch) = (m.cell_w(), m.cell_h());
        let origin = self.grid_bounds.origin;
        let focused = self.focus.is_focused(window);

        let snapshot = self.render_state.update(&self.term)?;
        let colors = snapshot.colors()?;
        let default_fg = hsla(colors.foreground);
        let default_bg = hsla(colors.background);
        let cursor = snapshot.cursor()?;
        let cursor_cell = cursor
            .viewport
            .filter(|_| cursor.visible)
            .map(|v| (v.x, v.y as u32));
        let block_cursor = focused && cursor.visual_style == TermCursor::Block;

        let mut frame = Frame {
            background: default_bg,
            rects: Vec::new(),
            lines: Vec::new(),
            cursor: None,
            cursor_on_top: false,
            preedit: None,
            line_height: ch,
        };

        if let Some((cx_, cy)) = cursor_cell {
            let b = Bounds::new(
                origin + point(cw * cx_ as f32, ch * cy as f32),
                size(cw, ch),
            );
            self.cursor_bounds = Some(b);
            let color = colors.cursor.map(hsla).unwrap_or(default_fg);
            let quad = match (focused, cursor.visual_style) {
                (true, TermCursor::Block) => fill(b, color),
                (true, TermCursor::Bar) => fill(Bounds::new(b.origin, size(px(2.), ch)), color),
                (true, TermCursor::Underline) => fill(
                    Bounds::new(b.origin + point(px(0.), ch - px(2.)), size(cw, px(2.))),
                    color,
                ),
                _ => outline(b, color, BorderStyle::Solid),
            };
            frame.cursor_on_top = !block_cursor;
            frame.cursor = Some(quad);
        } else {
            self.cursor_bounds = None;
        }

        let text_system = window.text_system().clone();
        let mut row_it = self.row_it.update(&snapshot)?;
        let mut grapheme = String::with_capacity(16);
        let mut y: u32 = 0;
        while let Some(row) = row_it.next() {
            let row_y = origin.y + ch * y as f32;
            let mut cells = self.cell_it.update(row)?;
            let mut seg = Segment::default();
            let mut bg_run: Option<(u16, u16, Hsla)> = None;
            let mut x: u16 = 0;
            while let Some(cell) = cells.next() {
                let wide = cell.raw_cell()?.wide()?;
                let style = if cell.has_styling()? {
                    Some(cell.style()?)
                } else {
                    None
                };
                let mut fg = cell.fg_color()?.map(hsla).unwrap_or(default_fg);
                let mut bg = cell.bg_color()?.map(hsla);
                if style.is_some_and(|s| s.inverse) {
                    let old_bg = bg.unwrap_or(default_bg);
                    bg = Some(fg);
                    fg = old_bg;
                }
                if cell.is_selected()? {
                    let old_bg = bg.unwrap_or(default_bg);
                    bg = Some(fg);
                    fg = old_bg;
                }
                let at_cursor = cursor_cell.is_some_and(|(cx_, cy)| {
                    cy == y && (cx_ == x || (wide == CellWide::Wide && cx_ == x + 1))
                });
                if at_cursor && block_cursor {
                    fg = bg.unwrap_or(default_bg);
                }

                // Backgrounds: one rectangle per run of cells with one color.
                match (&mut bg_run, bg) {
                    (Some((_, end, color)), Some(b)) if *end == x && *color == b => *end = x + 1,
                    (run, b) => {
                        if let Some((start, end, color)) = run.take() {
                            frame.rects.push(fill(
                                Bounds::new(
                                    point(origin.x + cw * start as f32, row_y),
                                    size(cw * (end - start) as f32, ch),
                                ),
                                color,
                            ));
                        }
                        *run = b.map(|b| (x, x + 1, b));
                    }
                }

                // Text.
                if matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
                    x += 1;
                    continue;
                }
                let look = Look::new(fg, style.as_ref());
                if cell.graphemes_len()? == 0 || look.invisible {
                    seg.push(x, " ", None);
                } else {
                    grapheme.clear();
                    cell.graphemes_utf8(&mut grapheme)?;
                    if wide == CellWide::Wide {
                        // force_width would give a wide glyph one cell, so it
                        // gets a line of its own.
                        seg.flush(&mut frame, &text_system, &m, origin, row_y);
                        seg.push(x, &grapheme, Some(look));
                        seg.flush(&mut frame, &text_system, &m, origin, row_y);
                    } else {
                        seg.push(x, &grapheme, Some(look));
                    }
                }
                x += 1;
            }
            seg.flush(&mut frame, &text_system, &m, origin, row_y);
            if let Some((start, end, color)) = bg_run {
                frame.rects.push(fill(
                    Bounds::new(
                        point(origin.x + cw * start as f32, row_y),
                        size(cw * (end - start) as f32, ch),
                    ),
                    color,
                ));
            }
            y += 1;
        }
        snapshot.clean()?;

        // The link under the pointer, once it's known to lead somewhere.
        if let Some(hovered) = self.link.as_ref().filter(|h| h.ok) {
            for &(col, row, w) in &hovered.cells {
                frame.rects.push(fill(
                    Bounds::new(
                        origin + point(cw * col as f32, ch * (row + 1) as f32 - px(1.)),
                        size(cw * w as f32, px(1.)),
                    ),
                    default_fg,
                ));
            }
        }

        if let (Some(text), Some(at)) = (self.marked.as_ref(), self.cursor_bounds) {
            let run = TextRun {
                len: text.len(),
                font: m.font.clone(),
                color: default_fg,
                background_color: None,
                underline: Some(UnderlineStyle {
                    color: Some(default_fg),
                    thickness: px(1.),
                    wavy: false,
                }),
                strikethrough: None,
            };
            let line = text_system.shape_line(text.clone().into(), m.font_size, &[run], None);
            let back = fill(
                Bounds::new(at.origin, size(line.width.max(cw), ch)),
                default_bg,
            );
            frame.preedit = Some((at.origin, back, line));
        }
        Ok(frame)
    }

    // --- Keyboard ---

    fn key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = ks.modifiers;
        // Copy and paste, as Linux terminals bind them.
        if m.control && m.shift && !m.alt && !m.platform {
            match ks.key.as_str() {
                "c" => {
                    if let Some(text) = self.selection_text() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    self.swallowed = Some(ks.key.clone());
                    cx.stop_propagation();
                    return;
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        self.paste(&text, cx);
                    }
                    self.swallowed = Some(ks.key.clone());
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }
        // While the input method composes, the keys are its own.
        if self.marked.is_some() {
            return;
        }
        let Some((key, unshifted, implied_shift)) = keys::map(&ks.key) else {
            // A key outside the US-layout table (é, ß, …): its text reaches
            // the PTY through the input handler, as committed text.
            return;
        };
        let mut mods = mods(m);
        if implied_shift {
            mods |= key::Mods::SHIFT;
        }
        // Shift is consumed by text it produced ('a' → 'A').
        let text = ks.key_char.clone().filter(|_| !m.control && !m.platform);
        let consumed = if text.is_some() && mods.contains(key::Mods::SHIFT) {
            key::Mods::SHIFT
        } else {
            key::Mods::empty()
        };
        self.key_event
            .set_action(if ev.is_held {
                key::Action::Repeat
            } else {
                key::Action::Press
            })
            .set_key(key)
            .set_mods(mods)
            .set_consumed_mods(consumed)
            .set_unshifted_codepoint(unshifted)
            .set_utf8(text);
        let mut out = Vec::with_capacity(16);
        if self
            .key_encoder
            .set_options_from_terminal(&self.term)
            .encode_to_vec(&self.key_event, &mut out)
            .is_ok()
            && !out.is_empty()
        {
            self.term.set_selection(None).ok();
            self.snap_to_bottom();
            self.write_pty(&out);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn key_up(&mut self, ev: &KeyUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        // Only the Kitty protocol's event-type flag reports releases; the
        // encoder writes nothing otherwise.
        if self.swallowed.as_deref() == Some(ev.keystroke.key.as_str()) {
            self.swallowed = None;
            return;
        }
        let Some((key, unshifted, implied_shift)) = keys::map(&ev.keystroke.key) else {
            return;
        };
        let mut mods = mods(ev.keystroke.modifiers);
        if implied_shift {
            mods |= key::Mods::SHIFT;
        }
        self.key_event
            .set_action(key::Action::Release)
            .set_key(key)
            .set_mods(mods)
            .set_consumed_mods(key::Mods::empty())
            .set_unshifted_codepoint(unshifted)
            .set_utf8(None::<String>);
        let mut out = Vec::new();
        if self
            .key_encoder
            .set_options_from_terminal(&self.term)
            .encode_to_vec(&self.key_event, &mut out)
            .is_ok()
        {
            self.write_pty(&out);
        }
    }

    /// Sends `text` as if pasted, then Enter a moment later: a message to
    /// the program, such as an agent's prompt. Enter in the same write
    /// would be read as part of the paste, a new line rather than sending.
    pub fn send_message(&mut self, text: &str, cx: &mut Context<Self>) {
        self.paste(text, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |view, _| view.write_pty(b"\r"));
        })
        .detach();
    }

    fn paste(&mut self, text: &str, cx: &mut Context<Self>) {
        let mimes = [ClipboardMime::new(b"text/plain")];
        let read = |_: &[u8], w: &mut dyn Write| w.write_all(text.as_bytes());
        // A real app would ask before pasting text that could run commands
        // (Error::Rejected); the spike just pastes it.
        if self
            .term
            .paste(paste::Options::new(), &mimes, read)
            .is_err()
        {
            let _ = self
                .term
                .paste(paste::Options::new().with_allow_unsafe(true), &mimes, read);
        }
        self.snap_to_bottom();
        cx.notify();
    }

    /// The last `lines` lines of its screen and scrollback, as plain text,
    /// wrapped lines joined: for the agent to read.
    pub fn text(&self, lines: usize) -> String {
        let mut f = match Formatter::new(&self.term) {
            Ok(f) => f,
            Err(_) => return String::new(),
        };
        let formatted = (f.set_format(Format::Plain))
            .and_then(|f| f.set_trim(true))
            .and_then(|f| f.set_unwrap(true))
            .and_then(|f| f.format_alloc(None));
        let Ok(bytes) = formatted else {
            return String::new();
        };
        let text = String::from_utf8_lossy(&bytes);
        let all: Vec<&str> = text.lines().collect();
        all[all.len().saturating_sub(lines)..].join("\n")
    }

    /// The text selected in it, if any.
    pub fn selection_text(&self) -> Option<String> {
        let selection = self.term.selection().ok()??;
        let mut f = Formatter::new(&self.term).ok()?;
        f.set_format(Format::Plain)
            .ok()?
            .set_trim(true)
            .ok()?
            .set_unwrap(true)
            .ok()?
            .set_selection(Some(selection))
            .ok()?;
        let bytes = f.format_alloc(None).ok()?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        (!text.is_empty()).then_some(text)
    }

    // --- Mouse ---

    /// Device-pixel position within the element (the encoder and the
    /// selection gesture work in whole pixels, as the cell size is).
    fn local(&self, pos: Point<Pixels>, window: &Window) -> (f32, f32) {
        let s = window.scale_factor();
        let origin = self.grid_bounds.origin - point(px(PADDING), px(PADDING));
        (
            f32::from(pos.x - origin.x) * s,
            f32::from(pos.y - origin.y) * s,
        )
    }

    fn grid_point(&self, pos: Point<Pixels>) -> GridPoint {
        let m = self.metrics.as_ref();
        let (cw, ch) = m
            .map(|m| (m.cell_w(), m.cell_h()))
            .unwrap_or((px(8.), px(16.)));
        let rel = pos - self.grid_bounds.origin;
        let cols = self.term.cols().unwrap_or(1);
        let rows = self.term.rows().unwrap_or(1);
        let x = (f32::from(rel.x) / f32::from(cw)).clamp(0.0, (cols - 1) as f32) as u16;
        let y = (f32::from(rel.y) / f32::from(ch)).clamp(0.0, (rows - 1) as f32) as u32;
        GridPoint::Viewport(Coordinate { x, y })
    }

    fn selecting_allowed(&self, m: Modifiers) -> bool {
        !self.term.is_mouse_tracking().unwrap_or(false) || m.shift
    }

    fn sync_mouse_encoder(&mut self, window: &Window) {
        let Some(m) = self.metrics.clone() else {
            return;
        };
        let s = window.scale_factor();
        let pad = (PADDING * s).round() as u32;
        let size = self.grid_bounds.size;
        let _ = self
            .mouse_encoder
            .set_options_from_terminal(&self.term)
            .set_size(mouse::EncoderSize {
                screen_width: (f32::from(size.width) * s) as u32 + 2 * pad,
                screen_height: (f32::from(size.height) * s) as u32 + 2 * pad,
                cell_width: m.cell_w_dev,
                cell_height: m.cell_h_dev,
                padding_top: pad,
                padding_bottom: pad,
                padding_left: pad,
                padding_right: pad,
            })
            .map(|e| {
                e.set_track_last_cell(true);
            });
    }

    fn send_mouse(
        &mut self,
        action: mouse::Action,
        button: Option<mouse::Button>,
        pos: Point<Pixels>,
        m: Modifiers,
        any_pressed: bool,
        window: &Window,
    ) {
        self.sync_mouse_encoder(window);
        let (x, y) = self.local(pos, window);
        self.mouse_event
            .set_action(action)
            .set_button(button)
            .set_mods(mods(m))
            .set_position(mouse::Position { x, y });
        self.mouse_encoder.set_any_button_pressed(any_pressed);
        let mut out = Vec::new();
        if self
            .mouse_encoder
            .encode_to_vec(&self.mouse_event, &mut out)
            .is_ok()
        {
            self.write_pty(&out);
        }
    }

    // --- Links ---

    /// The answer to [`LinkEvent::Check`]: whether `link` leads anywhere.
    pub fn link_checked(&mut self, link: &Link, ok: bool, cx: &mut Context<Self>) {
        if let Some(hovered) = self.link.as_mut().filter(|h| h.link == *link)
            && hovered.ok != ok
        {
            hovered.ok = ok;
            cx.notify();
        }
    }

    /// The link clicked leads nowhere: says so by the pointer, as `lead` and
    /// the path looked for, such as "No file at" and `~/a/b.md`.
    pub fn link_failed(&mut self, link: &Link, lead: &str, path: &str, cx: &mut Context<Self>) {
        let Some((at, anchor)) = (self.clicked.as_ref())
            .filter(|(clicked, ..)| clicked == link)
            .map(|(_, at, anchor)| (*at, anchor.clone()))
        else {
            return;
        };
        self.notes += 1;
        self.note = Some(Note {
            lead: lead.to_string(),
            path: path.to_string(),
            at,
            anchor,
            id: self.notes,
            shown: Instant::now(),
            leaving: None,
            _gone: Self::note_gone(NOTE_SHOWN, cx),
            lost: None,
        });
        cx.notify();
    }

    /// Keeps the note by its row as the text moves, scrolled by the
    /// terminal or redrawn by the program, as Claude Code scrolls its own:
    /// to the nearest row with the same text. With the row gone from sight
    /// a moment, longer than a program takes to draw its screen, the note
    /// fades.
    fn follow_note(&mut self, cx: &mut Context<Self>) {
        let Some(anchor) = self.note.as_ref().map(|n| n.anchor.clone()) else {
            return;
        };
        let found = self.find_row(&anchor);
        let ch = self.metrics.as_ref().map(|m| m.cell_h());
        let note = self.note.as_mut().expect("a note");
        match (found, ch) {
            (Some(row), _) if row == anchor.row => note.lost = None,
            (Some(row), Some(ch)) => {
                note.at.y += ch * (row as f32 - anchor.row as f32);
                note.anchor.row = row;
                note.lost = None;
                cx.notify();
            }
            _ if note.lost.is_none() => {
                note.lost = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(NOTE_LOST).await;
                    let _ = this.update(cx, |v, cx| {
                        let Some(note) = v.note.as_mut() else { return };
                        note.lost = None;
                        let anchor = note.anchor.clone();
                        if v.find_row(&anchor).is_none() {
                            v.leave_note(None, cx);
                        } else {
                            v.follow_note(cx);
                        }
                    });
                }));
            }
            _ => {}
        }
    }

    /// The viewport's row nearest `anchor`'s with its text, if any.
    fn find_row(&self, anchor: &Anchor) -> Option<u32> {
        if self.row_text(anchor.row).as_ref() == Some(&anchor.text) {
            return Some(anchor.row);
        }
        let rows = self.term.rows().unwrap_or(0) as u32;
        (0..rows)
            .filter(|&row| self.row_text(row).as_ref() == Some(&anchor.text))
            .min_by_key(|row| row.abs_diff(anchor.row))
    }

    /// The text of the viewport's row `row`, one char a cell.
    fn row_text(&self, row: u32) -> Option<String> {
        let cols = self.term.cols().ok()?;
        let mut buf = ['\0'; 16];
        let mut text = String::new();
        for col in 0..cols {
            let g = (self.term)
                .grid_ref(GridPoint::Viewport(Coordinate { x: col, y: row }))
                .ok()?;
            text.push(match g.graphemes(&mut buf) {
                Ok(0) => ' ',
                Ok(_) => buf[0],
                Err(_) => '\u{FFFD}',
            });
        }
        Some(text)
    }

    /// Takes the note away after `after`.
    fn note_gone(after: Duration, cx: &mut Context<Self>) -> gpui::Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |v, cx| {
                v.note = None;
                cx.notify();
            });
        })
    }

    /// The pointer is at `at`, or gone from the terminal: far from where the
    /// note was clicked, the note fades out at once.
    fn leave_note(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let Some(note) = self.note.as_mut().filter(|n| n.leaving.is_none()) else {
            return;
        };
        let away = at.is_none_or(|at| {
            let d = at - note.at;
            (f32::from(d.x).powi(2) + f32::from(d.y).powi(2)).sqrt() > NOTE_AWAY
        });
        if away {
            let t = note.shown.elapsed().as_secs_f32() / NOTE_SHOWN.as_secs_f32();
            note.leaving = Some(note_opacity(t));
            note._gone = Self::note_gone(NOTE_LEAVING, cx);
            cx.notify();
        }
    }

    /// The note, over the grid by where the link was clicked: above the
    /// pointer, or below it on the top lines, and kept inside the terminal.
    fn note_element(&self) -> Option<gpui::AnyElement> {
        let note = self.note.as_ref()?;
        let m = self.metrics.as_ref()?;
        let pad = px(PADDING);
        let origin = self.grid_bounds.origin - point(pad, pad);
        let width = self.grid_bounds.size.width + pad * 2.0;
        let at = note.at - origin;
        let (path, left) = note_fit(
            &note.lead,
            &note.path,
            f32::from(width),
            f32::from(m.cell_w()),
            f32::from(at.x),
        );

        let c = &self.colors;
        let mix = |t: f32| hsla(blend(c.background, c.foreground, t));
        let gap = m.cell_h() * 1.2;
        let mut el = div()
            .absolute()
            .flex()
            .items_center()
            .gap(px(8.))
            .max_w(width - px(8.))
            .overflow_hidden()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(5.))
            .bg(mix(0.08))
            .border_1()
            .border_color(mix(0.15))
            .shadow_md()
            .text_size(px(12.))
            .text_color(mix(0.6))
            .whitespace_nowrap()
            .child(
                div()
                    .flex_none()
                    .size(px(6.))
                    .rounded_full()
                    .bg(hsla(c.ansi[1])),
            )
            .child(note.lead.clone())
            .child(
                div()
                    .font_family(self.family.clone())
                    .text_size(m.font_size)
                    .text_color(hsla(c.foreground))
                    .child(path),
            );
        el = match at.y > gap * 2.0 {
            true => el.top(at.y - gap * 2.0),
            false => el.top(at.y + gap),
        };
        el = el.left(px(left));
        let faded = match note.leaving {
            Some(from) => gpui::AnimationExt::with_animation(
                el,
                gpui::ElementId::NamedInteger("link-note-leaving".into(), note.id as u64),
                gpui::Animation::new(NOTE_LEAVING),
                move |el, t| el.opacity(from * (1.0 - t)),
            )
            .into_any_element(),
            None => gpui::AnimationExt::with_animation(
                el,
                gpui::ElementId::NamedInteger("link-note".into(), note.id as u64),
                gpui::Animation::new(NOTE_SHOWN),
                |el, t| el.opacity(note_opacity(t)),
            )
            .into_any_element(),
        };
        Some(faded)
    }

    /// Looks again at what's under the pointer, as after it moves, the keys
    /// change, or the text under it does.
    fn find_link(&mut self, cx: &mut Context<Self>) {
        let found = match self.pointer {
            Some(at) if self.link_keys && !self.left_down => self.link_at(at),
            _ => None,
        };
        let Some((cells, link)) = found else {
            if self.link.take().is_some() {
                cx.notify();
            }
            return;
        };
        match &mut self.link {
            Some(hovered) if hovered.link == link => {
                if hovered.cells != cells {
                    hovered.cells = cells;
                    cx.notify();
                }
            }
            _ => {
                let had = self.link.is_some();
                self.link = Some(Hovered {
                    cells,
                    link: link.clone(),
                    ok: false,
                });
                cx.emit(LinkEvent::Check(link));
                if had {
                    cx.notify();
                }
            }
        }
    }

    /// The path or address at `pos`, and its cells: a program's own
    /// hyperlink (OSC 8), else one read from the text of the line it's on,
    /// soft-wrapped rows joined.
    fn link_at(&self, pos: Point<Pixels>) -> Option<(LinkCells, Link)> {
        if !self.grid_bounds.contains(&pos) {
            return None;
        }
        let GridPoint::Viewport(Coordinate { x, y }) = self.grid_point(pos) else {
            return None;
        };
        let (cols, rows) = (self.term.cols().ok()?, self.term.rows().ok()? as u32);
        let at = |col: u16, row: u32| {
            self.term
                .grid_ref(GridPoint::Viewport(Coordinate { x: col, y: row }))
                .ok()
        };
        let wrap = |row: u32| {
            at(0, row)
                .and_then(|g| g.row().ok())
                .map(|r| {
                    (
                        r.is_wrapped().unwrap_or(false),
                        r.is_wrap_continuation().unwrap_or(false),
                    )
                })
                .unwrap_or((false, false))
        };
        let (mut top, mut bottom) = (y, y);
        while top > 0 && wrap(top).1 {
            top -= 1;
        }
        while bottom + 1 < rows && wrap(bottom).0 {
            bottom += 1;
        }

        // One char a cell, the second half of a wide one left out.
        let mut chars = Vec::new();
        let mut cells = Vec::new();
        let mut uris = Vec::new();
        let mut under = None;
        let mut buf = ['\0'; 16];
        for row in top..=bottom {
            for col in 0..cols {
                let Some(g) = at(col, row) else { continue };
                let wide = g.cell().and_then(|c| c.wide()).unwrap_or(CellWide::Narrow);
                if matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
                    if (col, row) == (x, y) {
                        under = chars.len().checked_sub(1);
                    }
                    continue;
                }
                if (col, row) == (x, y) {
                    under = Some(chars.len());
                }
                chars.push(match g.graphemes(&mut buf) {
                    Ok(0) => ' ',
                    Ok(_) => buf[0],
                    Err(_) => '\u{FFFD}',
                });
                cells.push((col, row, if wide == CellWide::Wide { 2 } else { 1 }));
                uris.push(hyperlink(&g));
            }
        }
        let under = under?;
        let pwd = (self.term.pwd().ok())
            .filter(|p| !p.is_empty())
            .map(|p| String::from_utf8_lossy(p).into_owned());

        if let Some(uri) = uris[under].clone() {
            let mut start = under;
            while start > 0 && uris[start - 1].as_ref() == Some(&uri) {
                start -= 1;
            }
            let mut end = under + 1;
            while end < uris.len() && uris[end].as_ref() == Some(&uri) {
                end += 1;
            }
            let found = Found::Url(uri);
            return Some((cells[start..end].to_vec(), Link { found, pwd }));
        }
        let (range, found) = links::find_at(&chars, under)?;
        Some((cells[range].to_vec(), Link { found, pwd }))
    }

    fn modifiers_changed(
        &mut self,
        ev: &ModifiersChangedEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys = ev.modifiers.secondary(cx);
        if keys != self.link_keys {
            self.link_keys = keys;
            self.find_link(cx);
        }
    }

    /// The pointer left the terminal.
    fn hover(&mut self, hovered: &bool, _window: &mut Window, cx: &mut Context<Self>) {
        if !*hovered {
            self.pointer = None;
            self.leave_note(None, cx);
            self.find_link(cx);
        }
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        // A link, held with Ctrl or Cmd, opens, whether or not the program
        // has the mouse; one not known to lead anywhere is looked for, and
        // said to be missing by the pointer.
        if ev.button == MouseButton::Left && ev.modifiers.secondary(cx) {
            let at = self.grid_point(ev.position);
            if let Some(hovered) = self.link.as_ref().filter(|h| h.covers(at)) {
                let link = hovered.link.clone();
                let anchor = match at {
                    GridPoint::Viewport(Coordinate { y, .. }) => {
                        self.row_text(y).map(|text| Anchor { row: y, text })
                    }
                    _ => None,
                };
                let Some(anchor) = anchor else { return };
                self.clicked = Some((link.clone(), ev.position, anchor));
                cx.emit(LinkEvent::Open(link));
                self.link_pressed = true;
                return;
            }
        }
        if ev.button == MouseButton::Left {
            self.left_down = true;
        }
        if ev.button == MouseButton::Left && self.selecting_allowed(ev.modifiers) {
            let (x, y) = self.local(ev.position, window);
            let cell_w = self.metrics.as_ref().map(|m| m.cell_w_dev).unwrap_or(8);
            let point = self.grid_point(ev.position);
            let started = self.started;
            let term = &self.term;
            if let Ok(grid_ref) = term.grid_ref(point) {
                let selection = self
                    .press_event
                    .set_repeat_distance(cell_w.into())
                    .and_then(|p| p.set_time(started.elapsed()))
                    .and_then(|p| p.set_position(x.into(), y.into()))
                    .and_then(|p| p.apply(&mut self.gesture, term, grid_ref));
                if let Ok(selection) = selection {
                    let _ = term.set_selection(selection);
                }
            }
            cx.notify();
            return;
        }
        // The primary selection is X11's and Wayland's; elsewhere the middle
        // button goes to the program, as any other does.
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if ev.button == MouseButton::Middle && self.selecting_allowed(ev.modifiers) {
            if let Some(text) = cx.read_from_primary().and_then(|c| c.text()) {
                self.paste(&text, cx);
            }
            return;
        }
        if let Some(button) = mouse_button(ev.button) {
            if self.term.is_mouse_tracking().unwrap_or(false) {
                self.sent |= button_bit(ev.button);
            }
            self.send_mouse(
                mouse::Action::Press,
                Some(button),
                ev.position,
                ev.modifiers,
                true,
                window,
            );
        }
    }

    /// The left button is selecting: held, and its press not the program's.
    fn is_selecting(&self) -> bool {
        self.left_down
            && self.sent & button_bit(MouseButton::Left) == 0
            && self.gesture.click_count(&self.term).unwrap_or(0) > 0
    }

    /// A button pressed in the terminal is held: the terminal has the
    /// mouse, wherever in the window it goes (`follow_drag`).
    fn dragging(&self) -> bool {
        self.left_down || self.link_pressed || self.sent != 0
    }

    /// A button released anywhere in the window. Only one pressed in the
    /// terminal comes up in it, and once.
    fn mouse_up(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let was_selecting = self.is_selecting();
        if ev.button == MouseButton::Left && self.link_pressed {
            self.link_pressed = false;
            return;
        }
        if ev.button == MouseButton::Left {
            self.left_down = false;
        }
        if ev.button == MouseButton::Left && was_selecting {
            let point = self.grid_point(ev.position);
            let grid_ref = self.term.grid_ref(point).ok();
            let _ = self
                .release_event
                .apply(&mut self.gesture, &self.term, grid_ref);
            // Selecting copies to the primary selection, as on X11.
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            if let Some(text) = self.selection_text() {
                cx.write_to_primary(ClipboardItem::new_string(text));
            }
            cx.notify();
            return;
        }
        // The program gets the release of a press it got, and no other.
        let bit = button_bit(ev.button);
        if self.sent & bit == 0 {
            return;
        }
        self.sent &= !bit;
        if let Some(button) = mouse_button(ev.button) {
            self.send_mouse(
                mouse::Action::Release,
                Some(button),
                ev.position,
                ev.modifiers,
                self.sent != 0,
                window,
            );
        }
    }

    /// The pointer moving over the terminal. While a button pressed in it
    /// is held, `drag_move` has the button's part.
    fn mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer = Some(ev.position);
        self.leave_note(Some(ev.position), cx);
        self.link_keys = ev.modifiers.secondary(cx);
        self.find_link(cx);
        if self.dragging() {
            return;
        }
        // A button held now was pressed elsewhere: the program didn't get
        // its press, so it's told only of the pointer.
        if self.term.is_mouse_tracking().unwrap_or(false) {
            self.send_mouse(
                mouse::Action::Motion,
                None,
                ev.position,
                ev.modifiers,
                false,
                window,
            );
        }
    }

    /// The pointer moving anywhere in the window while a button pressed in
    /// the terminal is held: a selection follows it outside the terminal,
    /// held to its edge, and a program with the mouse is told of it there
    /// too. With no button held now, the release came where the window
    /// didn't hear it, outside it or after another app took the pointer,
    /// and the drag ends here.
    fn drag_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.pressed_button.is_none() {
            for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
                let up = MouseUpEvent {
                    button,
                    position: ev.position,
                    modifiers: ev.modifiers,
                    click_count: 1,
                };
                self.mouse_up(&up, window, cx);
            }
            return;
        }
        if self.is_selecting() {
            let (x, y) = self.local(ev.position, window);
            let point = self.grid_point(ev.position);
            let s = window.scale_factor();
            let geometry = Geometry {
                columns: self.term.cols().unwrap_or(1).into(),
                cell_width: self.metrics.as_ref().map(|m| m.cell_w_dev).unwrap_or(8),
                padding_left: (PADDING * s).round() as u32,
                screen_height: (f32::from(self.grid_bounds.size.height) * s) as u32,
            };
            let rectangle = ev.modifiers.alt && (ev.modifiers.control || ev.modifiers.platform);
            let term = &self.term;
            if let Ok(grid_ref) = term.grid_ref(point) {
                let selection = self
                    .drag_event
                    .set_rectangle(rectangle)
                    .and_then(|d| d.set_position(x.into(), y.into()))
                    .and_then(|d| d.apply(&mut self.gesture, term, grid_ref, geometry));
                if let Ok(selection) = selection {
                    let _ = term.set_selection(selection);
                }
            }
            cx.notify();
            return;
        }
        if self.sent != 0 {
            let button = ev.pressed_button.and_then(mouse_button);
            self.send_mouse(
                mouse::Action::Motion,
                button,
                ev.position,
                ev.modifiers,
                true,
                window,
            );
        }
    }

    fn scroll(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ch = self.metrics.as_ref().map(|m| m.cell_h()).unwrap_or(px(16.));
        let tracking = self.term.is_mouse_tracking().unwrap_or(false);
        let lines = match ev.delta {
            // A wheel notch: GPUI already makes it 3 lines.
            ScrollDelta::Lines(p) => p.y,
            // A trackpad, in pixels. One line per line of movement drags
            // the scrollback too slowly, so it gets the multiplier. A program
            // with the mouse gets one wheel event per line, and scrolls by
            // its own amount for each (Claude Code: about 3 lines).
            ScrollDelta::Pixels(p) => {
                let multiplier = if tracking {
                    1.0
                } else {
                    self.scroll_multiplier
                };
                f32::from(p.y) / f32::from(ch) * multiplier
            }
        } + self.scroll_remainder;
        let whole = lines.trunc();
        self.scroll_remainder = lines - whole;
        if whole == 0.0 {
            return;
        }
        if tracking {
            let button = if whole > 0.0 {
                mouse::Button::Four
            } else {
                mouse::Button::Five
            };
            for _ in 0..(whole.abs() as usize) {
                self.send_mouse(
                    mouse::Action::Press,
                    Some(button),
                    ev.position,
                    ev.modifiers,
                    false,
                    window,
                );
                self.send_mouse(
                    mouse::Action::Release,
                    Some(button),
                    ev.position,
                    ev.modifiers,
                    false,
                    window,
                );
            }
        } else {
            // Positive y is up, into the scrollback.
            let _ = self
                .term
                .scroll_viewport(ScrollViewport::Delta(-(whole as isize)));
            self.follow_note(cx);
            self.find_link(cx);
            cx.notify();
        }
    }
}

/// The hyperlink a program put on a cell (OSC 8), if any.
fn hyperlink(g: &libghostty_vt::grid_ref::GridRef<'_>) -> Option<String> {
    let mut buf = vec![0u8; 256];
    let n = match g.hyperlink_uri(&mut buf) {
        Err(libghostty_vt::error::Error::OutOfSpace { required }) if required > buf.len() => {
            buf.resize(required, 0);
            g.hyperlink_uri(&mut buf).ok()?
        }
        result => result.ok()?,
    };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n]).into_owned())
}

fn new_terminal(
    pty: Arc<dyn Pty>,
    colors: &Colors,
    cols: u16,
    rows: u16,
) -> Result<Terminal<'static>> {
    let mut term = Terminal::new(cols, rows)?;
    let lines = SCROLLBACK_LINES.load(std::sync::atomic::Ordering::Relaxed);
    term.set_scrollback_max_lines(Some(lines))?
        .set_terminfo_name(TERM)?;
    // Width by grapheme cluster, as Ghostty does by default: without it a
    // flag or a skin-toned emoji splits into its codepoints.
    term.set_mode(Mode::GRAPHEME_CLUSTER, true)?;
    term.register_effects(Handler {
        writer: pty,
        muted: false,
        dark: colors.dark,
        cols,
        rows,
        cell_width: 1,
        cell_height: 1,
    })?
    .with_on_pty_write()?
    .with_on_size()?
    .with_on_device_attributes()?
    .with_on_xtversion()?
    .with_on_color_scheme()?;
    colors.apply(&mut term)?;
    Ok(term)
}

fn mods(m: Modifiers) -> key::Mods {
    let mut out = key::Mods::empty();
    if m.shift {
        out |= key::Mods::SHIFT;
    }
    if m.control {
        out |= key::Mods::CTRL;
    }
    if m.alt {
        out |= key::Mods::ALT;
    }
    if m.platform {
        out |= key::Mods::SUPER;
    }
    out
}

/// A drag that starts in the terminal goes on outside it. The terminal's
/// own listeners hear the mouse only over it, so these, the window's, take
/// its buttons' releases and, while one is held, its moves, wherever they
/// are. They run first, in the capture phase, and the terminal's
/// `mouse_move` lets a move they took go.
fn follow_drag(view: &Entity<TerminalView>, window: &mut Window) {
    fn held(view: &gpui::WeakEntity<TerminalView>, cx: &App) -> bool {
        view.upgrade().is_some_and(|v| v.read(cx).dragging())
    }
    let view = view.downgrade();
    window.on_mouse_event({
        let view = view.clone();
        move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && held(&view, cx) {
                let _ = view.update(cx, |v, cx| v.drag_move(ev, window, cx));
            }
        }
    });
    window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && held(&view, cx) {
            let _ = view.update(cx, |v, cx| v.mouse_up(ev, window, cx));
        }
    });
}

/// The buttons a program can be sent, as bits.
fn button_bit(b: MouseButton) -> u8 {
    match b {
        MouseButton::Left => 1,
        MouseButton::Middle => 2,
        MouseButton::Right => 4,
        _ => 0,
    }
}

fn mouse_button(b: MouseButton) -> Option<mouse::Button> {
    match b {
        MouseButton::Left => Some(mouse::Button::Left),
        MouseButton::Right => Some(mouse::Button::Right),
        MouseButton::Middle => Some(mouse::Button::Middle),
        _ => None,
    }
}

/// `a` with `t` of `b` mixed in.
fn blend(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Rgb {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
    }
}

fn hsla(c: Rgb) -> Hsla {
    gpui::rgb(((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32).into()
}

// ---------------------------------------------------------------------------
// Frames
// ---------------------------------------------------------------------------

struct Frame {
    background: Hsla,
    rects: Vec<gpui::PaintQuad>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    cursor: Option<gpui::PaintQuad>,
    /// A block cursor goes under the text, every other shape over it.
    cursor_on_top: bool,
    preedit: Option<(Point<Pixels>, gpui::PaintQuad, ShapedLine)>,
    line_height: Pixels,
}

/// How a run of text looks; consecutive cells that look the same share a run.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    fg: Hsla,
    bold: bool,
    italic: bool,
    underline: Underline,
    strikethrough: bool,
    invisible: bool,
}

impl Look {
    fn new(mut fg: Hsla, style: Option<&libghostty_vt::style::Style>) -> Self {
        let Some(s) = style else {
            return Self {
                fg,
                bold: false,
                italic: false,
                underline: Underline::None,
                strikethrough: false,
                invisible: false,
            };
        };
        if s.faint {
            fg.a *= 0.5;
        }
        Self {
            fg,
            bold: s.bold,
            italic: s.italic,
            underline: s.underline,
            strikethrough: s.strikethrough,
            invisible: s.invisible,
        }
    }

    fn decorated(&self) -> bool {
        self.underline != Underline::None || self.strikethrough
    }

    fn run(&self, len: usize, base: &Font) -> TextRun {
        let mut font = base.clone();
        if self.bold {
            font.weight = FontWeight::BOLD;
        }
        if self.italic {
            font.style = FontStyle::Italic;
        }
        TextRun {
            len,
            font,
            color: self.fg,
            background_color: None,
            underline: (self.underline != Underline::None).then_some(UnderlineStyle {
                color: Some(self.fg),
                thickness: px(1.),
                wavy: self.underline == Underline::Curly,
            }),
            strikethrough: self.strikethrough.then_some(StrikethroughStyle {
                color: Some(self.fg),
                thickness: px(1.),
            }),
        }
    }
}

/// Part of a row shaped as one line, every glyph snapped to the cell grid.
#[derive(Default)]
struct Segment {
    start: Option<u16>,
    text: String,
    runs: Vec<(usize, Look)>,
    /// Bytes up to the last cell worth drawing; trailing blanks are dropped.
    keep: usize,
}

impl Segment {
    /// Add a cell's text. `look` is `None` for a blank cell, which joins the
    /// current run unless that run draws lines through or under blanks.
    fn push(&mut self, x: u16, text: &str, look: Option<Look>) {
        self.start.get_or_insert(x);
        let blank = look.is_none();
        match (self.runs.last_mut(), look) {
            (Some((len, last)), None) if !last.decorated() => *len += text.len(),
            (Some((len, last)), Some(l)) if *last == l => *len += text.len(),
            (_, l) => {
                let look = l.unwrap_or(Look::new(Hsla::default(), None));
                self.runs.push((text.len(), look));
            }
        }
        self.text.push_str(text);
        if !blank {
            self.keep = self.text.len();
        }
    }

    fn flush(
        &mut self,
        frame: &mut Frame,
        text_system: &gpui::WindowTextSystem,
        m: &Metrics,
        origin: Point<Pixels>,
        row_y: Pixels,
    ) {
        let Some(start) = self.start.take() else {
            return;
        };
        if self.keep > 0 {
            self.text.truncate(self.keep);
            let mut runs = Vec::with_capacity(self.runs.len());
            let mut left = self.keep;
            for (len, look) in &self.runs {
                if left == 0 {
                    break;
                }
                let len = (*len).min(left);
                left -= len;
                runs.push(look.run(len, &m.font));
            }
            let line = text_system.shape_line(
                std::mem::take(&mut self.text).into(),
                m.font_size,
                &runs,
                Some(m.cell_w()),
            );
            frame
                .lines
                .push((point(origin.x + m.cell_w() * start as f32, row_y), line));
        }
        self.text.clear();
        self.runs.clear();
        self.keep = 0;
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let focus = self.focus.clone();
        let cursor = match self.link.as_ref().is_some_and(|h| h.ok) {
            true => CursorStyle::PointingHand,
            false => CursorStyle::IBeam,
        };
        let note = self.note_element();
        div()
            .id("terminal")
            .relative()
            .size_full()
            .key_context(crate::KEY_CONTEXT)
            .track_focus(&self.focus)
            .cursor(cursor)
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .on_hover(cx.listener(Self::hover))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll))
            .child(
                canvas(
                    {
                        let view = view.clone();
                        move |bounds, window, cx| {
                            view.update(cx, |this, _| this.build_frame(bounds, window))
                                .map_err(|e| e.to_string())
                        }
                    },
                    move |bounds, frame, window, cx| {
                        follow_drag(&view, window);
                        window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                        let frame = match frame {
                            Ok(frame) => frame,
                            Err(e) => {
                                eprintln!("frame failed: {e}");
                                return;
                            }
                        };
                        window.paint_quad(fill(bounds, frame.background));
                        for rect in frame.rects {
                            window.paint_quad(rect);
                        }
                        if !frame.cursor_on_top
                            && let Some(c) = frame.cursor.clone()
                        {
                            window.paint_quad(c);
                        }
                        for (at, line) in &frame.lines {
                            let _ = line.paint(
                                *at,
                                frame.line_height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                        if frame.cursor_on_top
                            && let Some(c) = frame.cursor
                        {
                            window.paint_quad(c);
                        }
                        if let Some((at, back, line)) = frame.preedit {
                            window.paint_quad(back);
                            let _ = line.paint(
                                at,
                                frame.line_height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                    },
                )
                .size_full(),
            )
            .children(note)
    }
}

// ---------------------------------------------------------------------------
// The input method: composed text arrives here
// ---------------------------------------------------------------------------

impl gpui::EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked.as_ref().map(|t| 0..t.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = None;
        self.term.set_selection(None).ok();
        self.snap_to_bottom();
        self.write_pty(text.as_bytes());
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!text.is_empty()).then(|| text.to_owned());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key that makes a path a link: Ctrl, or Cmd on macOS.
    fn link_key(cx: &mut VisualTestContext) -> Modifiers {
        cx.update(|_, cx| Modifiers::secondary_key(cx))
    }
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::sync::Mutex;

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

    /// The link events a view emitted: whether each was an open, and its
    /// link.
    type Heard = std::rc::Rc<std::cell::RefCell<Vec<(bool, Link)>>>;

    /// A terminal showing `text`, drawn, the bytes it sends its program,
    /// and the link events it emits.
    fn terminal<'a>(
        text: &str,
        cx: &'a mut TestAppContext,
    ) -> (
        Entity<TerminalView>,
        Arc<Typed>,
        Heard,
        &'a mut VisualTestContext,
    ) {
        let typed = Arc::new(Typed::default());
        let pty = typed.clone();
        let (view, cx) = cx.add_window_view(|_, cx| TerminalView::new(pty, black(), cx).unwrap());
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &LinkEvent, _| {
                heard.borrow_mut().push(match event {
                    LinkEvent::Check(link) => (false, link.clone()),
                    LinkEvent::Open(link) => (true, link.clone()),
                })
            })
            .detach();
        });
        let bytes = text.as_bytes().to_vec();
        view.update(cx, |v, cx| v.feed(&bytes, cx));
        cx.run_until_parked();
        (view, typed, events, cx)
    }

    fn black() -> Colors {
        let black = Rgb { r: 0, g: 0, b: 0 };
        Colors {
            foreground: black,
            background: black,
            cursor: black,
            ansi: [black; 16],
            dark: true,
        }
    }

    /// A window with a terminal in its right half, as one beside another
    /// pane is, and nothing in its left.
    struct Beside(Entity<TerminalView>);

    impl Render for Beside {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .child(div().w_1_2().h_full())
                .child(div().w_1_2().h_full().child(self.0.clone()))
        }
    }

    /// A terminal showing `text` beside an empty half of the window, drawn,
    /// and the bytes it sends its program.
    fn beside<'a>(
        text: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<TerminalView>, Arc<Typed>, &'a mut VisualTestContext) {
        let typed = Arc::new(Typed::default());
        let pty: Arc<dyn Pty> = typed.clone();
        let (root, cx) = cx.add_window_view(|_, cx| {
            Beside(cx.new(|cx| TerminalView::new(pty, black(), cx).unwrap()))
        });
        let view = root.read_with(cx, |b, _| b.0.clone());
        let bytes = text.as_bytes().to_vec();
        view.update(cx, |v, cx| v.feed(&bytes, cx));
        cx.run_until_parked();
        (view, typed, cx)
    }

    /// A point in the window's empty left half, level with `row`.
    fn outside(view: &Entity<TerminalView>, row: u32, cx: &mut VisualTestContext) -> Point<Pixels> {
        let at = cell(view, 0, row, cx);
        let left = view.read_with(cx, |v, _| v.grid_bounds.origin.x);
        point(left / 2., at.y)
    }

    fn sent(typed: &Typed) -> String {
        String::from_utf8(std::mem::take(&mut *typed.0.lock().unwrap())).unwrap()
    }

    /// A selection dragged out of the terminal follows the pointer to its
    /// edge, and ends where the button comes up, outside it: back over the
    /// terminal, the pointer leaves the selection as it was.
    #[gpui::test]
    fn a_selection_released_outside_the_terminal_ends_there(cx: &mut TestAppContext) {
        let (view, _, cx) = beside("hello world", cx);
        let none = Modifiers::none();
        let left = MouseButton::Left;
        let start = cell(&view, 8, 0, cx);
        cx.simulate_mouse_down(start, left, none);
        let along = cell(&view, 9, 0, cx);
        cx.simulate_mouse_move(along, left, none);
        let away = outside(&view, 0, cx);
        cx.simulate_mouse_move(away, left, none);
        let selected = view.read_with(cx, |v, _| v.selection_text());
        assert_eq!(selected.as_deref(), Some("hello wo"));

        cx.simulate_mouse_up(away, left, none);
        assert!(!view.read_with(cx, |v, _| v.dragging()));
        let back = cell(&view, 10, 0, cx);
        cx.simulate_mouse_move(back, None, none);
        cx.simulate_mouse_move(back, left, none);
        let after = view.read_with(cx, |v, _| v.selection_text());
        assert_eq!(after, selected);
    }

    /// A program with the mouse (button-event tracking, SGR) is told of a
    /// drag out of the terminal, and gets its release there, once; a
    /// release over the terminal of a press elsewhere isn't its.
    #[gpui::test]
    fn a_program_gets_a_release_outside_the_terminal(cx: &mut TestAppContext) {
        let (view, typed, cx) = beside("\x1b[?1002h\x1b[?1006h", cx);
        let none = Modifiers::none();
        let left = MouseButton::Left;
        let at = cell(&view, 2, 1, cx);
        cx.simulate_mouse_down(at, left, none);
        assert_eq!(sent(&typed), "\x1b[<0;3;2M");
        let away = outside(&view, 1, cx);
        cx.simulate_mouse_move(away, left, none);
        cx.simulate_mouse_up(away, left, none);
        let after = sent(&typed);
        assert!(after.starts_with("\x1b[<32;"), "{after:?}");
        assert_eq!(after.matches('m').count(), 1, "{after:?}");
        assert!(after.ends_with('m'), "{after:?}");
        assert!(!view.read_with(cx, |v, _| v.dragging()));

        cx.simulate_mouse_down(away, left, none);
        cx.simulate_mouse_move(at, left, none);
        cx.simulate_mouse_up(at, left, none);
        assert_eq!(sent(&typed), "");
    }

    /// A drag whose release the window never heard, as when it came
    /// outside the window or another app took the pointer, ends at the next
    /// move with no button held: the program gets the release then.
    #[gpui::test]
    fn a_drag_ends_when_the_button_is_found_up(cx: &mut TestAppContext) {
        let (view, typed, cx) = beside("\x1b[?1002h\x1b[?1006h", cx);
        let none = Modifiers::none();
        let at = cell(&view, 2, 1, cx);
        cx.simulate_mouse_down(at, MouseButton::Left, none);
        let along = cell(&view, 3, 1, cx);
        cx.simulate_mouse_move(along, MouseButton::Left, none);
        sent(&typed);
        let on = cell(&view, 4, 1, cx);
        cx.simulate_mouse_move(on, None, none);
        assert_eq!(sent(&typed), "\x1b[<0;5;2m");
        assert!(!view.read_with(cx, |v, _| v.dragging()));
    }

    /// The middle of the cell at `col` and `row`.
    fn cell(
        view: &Entity<TerminalView>,
        col: u16,
        row: u32,
        cx: &mut VisualTestContext,
    ) -> Point<Pixels> {
        view.read_with(cx, |v, _| {
            let m = v.metrics.as_ref().expect("drawn");
            v.grid_bounds.origin
                + point(
                    m.cell_w() * (col as f32 + 0.5),
                    m.cell_h() * (row as f32 + 0.5),
                )
        })
    }

    fn src_lib() -> Link {
        Link {
            found: Found::Path {
                path: "src/lib.rs".into(),
                line: Some(4),
                column: None,
            },
            pwd: None,
        }
    }

    #[gpui::test]
    fn a_link_held_with_ctrl_is_checked_then_opens(cx: &mut TestAppContext) {
        let (view, typed, events, cx) = terminal("see src/lib.rs:4 now", cx);
        let key = link_key(cx);
        let at = cell(&view, 6, 0, cx);
        let ctrl = key;

        // Without Ctrl, nothing is a link.
        cx.simulate_mouse_move(at, None, Modifiers::none());
        assert!(events.borrow().is_empty());

        cx.simulate_mouse_move(at, None, ctrl);
        assert_eq!(*events.borrow(), vec![(false, src_lib())]);
        // Moving along the same link doesn't ask again.
        let along = cell(&view, 10, 0, cx);
        cx.simulate_mouse_move(along, None, ctrl);
        assert_eq!(events.borrow().len(), 1);

        // Not yet underlined: not until it's known to lead somewhere.
        let cells = view.read_with(cx, |v, _| v.link.as_ref().filter(|h| h.ok).is_some());
        assert!(!cells);

        view.update(cx, |v, cx| v.link_checked(&src_lib(), true, cx));
        let cells = view.read_with(cx, |v, _| v.link.as_ref().map(|h| h.cells.len()));
        assert_eq!(cells, Some("src/lib.rs:4".len()));
        cx.simulate_click(at, ctrl);
        assert_eq!(events.borrow().last(), Some(&(true, src_lib())));
        assert!(typed.0.lock().unwrap().is_empty());

        // Letting go of Ctrl ends it.
        cx.simulate_modifiers_change(Modifiers::none());
        assert!(view.read_with(cx, |v, _| v.link.is_none()));
    }

    /// A program that takes the mouse, as Claude Code does, doesn't get a
    /// click that opened a link, and still gets the rest.
    #[gpui::test]
    fn a_link_opens_over_a_program_with_the_mouse(cx: &mut TestAppContext) {
        let (view, typed, events, cx) = terminal("\x1b[?1000hsee src/lib.rs:4 now", cx);
        let key = link_key(cx);
        let at = cell(&view, 6, 0, cx);
        cx.simulate_mouse_move(at, None, key);
        view.update(cx, |v, cx| v.link_checked(&src_lib(), true, cx));
        cx.simulate_click(at, key);
        assert_eq!(events.borrow().last(), Some(&(true, src_lib())));
        assert!(typed.0.lock().unwrap().is_empty());

        let first = cell(&view, 0, 0, cx);
        cx.simulate_click(first, Modifiers::none());
        assert!(!typed.0.lock().unwrap().is_empty());
    }

    /// A program's own hyperlink (OSC 8) is the link, over the text it's on.
    #[gpui::test]
    fn a_programs_hyperlink(cx: &mut TestAppContext) {
        let text = "go \x1b]8;;https://example.com/x\x1b\\click here\x1b]8;;\x1b\\ ok";
        let (view, _, events, cx) = terminal(text, cx);
        let key = link_key(cx);
        let at = cell(&view, 5, 0, cx);
        cx.simulate_mouse_move(at, None, key);
        let url = Link {
            found: Found::Url("https://example.com/x".into()),
            pwd: None,
        };
        assert_eq!(*events.borrow(), vec![(false, url)]);
        let cells = view.read_with(cx, |v, _| v.link.as_ref().map(|h| h.cells.len()));
        assert_eq!(cells, Some("click here".len()));
    }

    /// A click on a path that names no file: it's looked for all the same,
    /// the program doesn't get it, and a note says so by the pointer, then
    /// goes.
    #[gpui::test]
    fn a_missing_file_is_said_by_the_pointer(cx: &mut TestAppContext) {
        let (view, typed, events, cx) = terminal("see src/lib.rs:4 now", cx);
        let key = link_key(cx);
        let at = cell(&view, 6, 0, cx);
        cx.simulate_mouse_move(at, None, key);
        view.update(cx, |v, cx| v.link_checked(&src_lib(), false, cx));
        cx.simulate_click(at, key);
        assert_eq!(events.borrow().last(), Some(&(true, src_lib())));
        assert!(typed.0.lock().unwrap().is_empty());

        let path = "~/code/app/src/lib.rs";
        view.update(cx, |v, cx| {
            v.link_failed(&src_lib(), "No file at", path, cx)
        });
        let note = view.read_with(cx, |v, _| v.note.as_ref().map(|n| (n.path.clone(), n.at)));
        assert_eq!(note, Some((path.to_string(), at)));

        cx.executor().advance_clock(NOTE_SHOWN);
        cx.run_until_parked();
        assert!(view.read_with(cx, |v, _| v.note.is_none()));
    }

    /// The text moves under the note, as Claude Code scrolling its own
    /// screen moves it: the note moves with its row, and fades once the row
    /// is gone.
    #[gpui::test]
    fn a_note_keeps_to_its_row(cx: &mut TestAppContext) {
        let (view, _, _, cx) = terminal("one\r\ntwo\r\nsee src/lib.rs:4 now\r\nfour", cx);
        let key = link_key(cx);
        let at = cell(&view, 6, 2, cx);
        cx.simulate_mouse_move(at, None, key);
        view.update(cx, |v, cx| v.link_checked(&src_lib(), false, cx));
        cx.simulate_click(at, key);
        view.update(cx, |v, cx| v.link_failed(&src_lib(), "No file at", "x", cx));
        let note_at = |cx: &mut VisualTestContext| {
            view.read_with(cx, |v, _| {
                v.note.as_ref().map(|n| (n.at, n.leaving.is_some()))
            })
        };

        // Redrawn two rows up, as a program with the mouse scrolls.
        let feed = |bytes: &str, cx: &mut VisualTestContext| {
            let bytes = bytes.as_bytes().to_vec();
            view.update(cx, |v, cx| v.feed(&bytes, cx));
            cx.run_until_parked();
        };
        feed("\x1b[2J\x1b[Hsee src/lib.rs:4 now\r\nfour", cx);
        assert_eq!(note_at(cx), Some((cell(&view, 6, 0, cx), false)));

        // Drawn again over several writes, the row missing between them.
        feed("\x1b[2J\x1b[Hblank", cx);
        feed("\x1b[2J\x1b[Hzero\r\nsee src/lib.rs:4 now", cx);
        cx.executor().advance_clock(NOTE_LOST);
        cx.run_until_parked();
        assert_eq!(note_at(cx), Some((cell(&view, 6, 1, cx), false)));

        // Gone from the screen: the note fades.
        feed("\x1b[2J\x1b[Hsomething else", cx);
        cx.executor().advance_clock(NOTE_LOST);
        cx.run_until_parked();
        assert_eq!(note_at(cx).map(|(_, leaving)| leaving), Some(true));
    }

    /// A link's answer comes after another link was clicked: no note.
    #[gpui::test]
    fn a_late_answer_for_another_link_says_nothing(cx: &mut TestAppContext) {
        let (view, _, _, cx) = terminal("see src/lib.rs:4 now", cx);
        let other = Link {
            found: Found::Url("https://example.com".into()),
            pwd: None,
        };
        view.update(cx, |v, cx| v.link_failed(&other, "No file at", "x", cx));
        assert!(view.read_with(cx, |v, _| v.note.is_none()));
    }

    /// Clicked near the right of the narrow agent sidebar: the note keeps
    /// inside it, its path shortened to fit.
    #[test]
    fn a_note_fits_inside_the_terminal() {
        let path =
            "~/Work/ridgerunner.worktrees/feat-open-references/docs/handoffs/language-detection.md";
        let (shown, left) = note_fit("No file at", path, 380., 7.2, 330.);
        let wide = 44. + 70. + shown.chars().count() as f32 * 7.2;
        assert!(left >= 4. && left + wide <= 376., "{left} + {wide} in 380");
        assert!(shown.ends_with("language-detection.md"), "{shown}");
        // With room, a little left of the click.
        let (shown, left) = note_fit("No file at", "src/a.rs", 1200., 7.2, 300.);
        assert_eq!((shown.as_str(), left), ("src/a.rs", 260.));
    }

    /// Moving away from where it was clicked, or out of the terminal, is
    /// done with the note: it goes at once rather than after two seconds.
    #[gpui::test]
    fn a_note_goes_when_the_pointer_goes_away(cx: &mut TestAppContext) {
        let (view, _, _, cx) = terminal("see src/lib.rs:4 now", cx);
        let key = link_key(cx);
        let at = cell(&view, 6, 0, cx);
        cx.simulate_mouse_move(at, None, key);
        cx.simulate_click(at, key);
        view.update(cx, |v, cx| v.link_failed(&src_lib(), "No file at", "x", cx));

        // Nearby: it stays.
        cx.simulate_mouse_move(at + point(px(30.), px(10.)), None, Modifiers::none());
        assert!(view.read_with(cx, |v, _| {
            v.note.as_ref().is_some_and(|n| n.leaving.is_none())
        }));

        cx.simulate_mouse_move(at + point(px(200.), px(40.)), None, Modifiers::none());
        assert!(view.read_with(cx, |v, _| {
            v.note.as_ref().is_some_and(|n| n.leaving.is_some())
        }));
        cx.executor().advance_clock(NOTE_LEAVING);
        cx.run_until_parked();
        assert!(view.read_with(cx, |v, _| v.note.is_none()));
    }
}
