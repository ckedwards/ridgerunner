//! Text that may be cut off with "…", and its full value in a tooltip on
//! hover, as macOS's expansion tooltips and Chrome's tabs show it. The
//! tooltip comes only while the text is cut: one repeating what's on screen
//! already is noise. Whether it's cut is known from the layout: the text's
//! shaped width against its box's, after prepaint. See `docs/design/layout.md`,
//! "The look".

use gpui::{
    AnyElement, AnyView, App, AvailableSpace, Bounds, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Render, SharedString, Stateful, Style,
    Styled, Window, canvas, div, prelude::*, px,
};
use gpui_kit::component::tooltip::Tooltip;
use std::{cell::Cell, rc::Rc};

/// The widest a tooltip of full text gets before its text wraps.
const TOOLTIP_MAX: f32 = 420.;

/// One line of text, cut with "…" at its end where its box is too narrow,
/// and what its tooltip shows then.
#[derive(Clone)]
pub struct Clipped {
    shown: SharedString,
    full: SharedString,
    cut: Rc<Cell<bool>>,
}

impl Clipped {
    pub fn new(text: impl Into<SharedString>) -> Self {
        let shown = text.into();
        Self {
            full: shown.clone(),
            shown,
            cut: Rc::default(),
        }
    }

    /// For a value shown in part, such as a file's name out of its path:
    /// its tooltip gives the whole of it.
    pub fn full(mut self, full: impl Into<SharedString>) -> Self {
        self.full = full.into();
        self
    }

    /// The text in its box. The caller sizes the box (`flex_1().min_w_0()`,
    /// `max_w`, ...) and colors the text, but gives it no padding: the box's
    /// width is the room the text has. Its tooltip goes on an element with
    /// an id, this box with `el` or the row it's in with `tooltip`.
    pub fn text(&self) -> Div {
        let (shown, cut) = (self.shown.clone(), self.cut.clone());
        div().min_w_0().truncate().child(self.shown.clone()).child(
            canvas(
                move |bounds, window, _| {
                    cut.set(cut_off(
                        text_width(&shown, window),
                        bounds.size.width.into(),
                    ))
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    /// The text in its box, with its tooltip on it, for text in no element
    /// with an id of its own.
    pub fn el(&self, id: impl Into<ElementId>) -> Stateful<Div> {
        self.text().id(id).tooltip(self.tooltip())
    }

    /// The full value in a tooltip, for `.tooltip(...)` on an element with an
    /// id, such as the row the text is in, so the row keeps its own click
    /// and hover. It shows nothing while the text fits.
    pub fn tooltip(&self) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        tooltip_of(vec![self.clone()])
    }
}

impl Clipped {
    /// The text, which in a narrow row shortens down to `least` wide before
    /// what's beside it gives way, and otherwise takes its whole width. Its
    /// tooltip goes on the row, as for `text`. `text` in a `min_w` box can't
    /// do that: toward the least width of the row it's in, it counts as its
    /// whole text, so the row can't shrink; and a row with its overflow
    /// hidden, which can, squeezes past what's beside it and cuts it off.
    pub fn shortening(&self, least: Pixels) -> Shortening {
        Shortening {
            text: self.clone(),
            least,
            shown: None,
        }
    }
}

/// A `Clipped` that counts as `least` wide, or its own width when that's
/// less, toward its row's least width, and as its whole width otherwise.
pub struct Shortening {
    text: Clipped,
    least: Pixels,
    /// The text, laid out in the width the row gave it.
    shown: Option<AnyElement>,
}

impl Element for Shortening {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let whole = px(text_width(&self.text.shown, window));
        let height = window.text_style().line_height_in_pixels(window.rem_size());
        // Short text never stretches to `least`.
        let least = self.least.min(whole);
        let mut layout = Style::default();
        layout.min_size.width = least.into();
        let id = window.request_measured_layout(layout, move |known, space, _, _| {
            let width = match space.width {
                AvailableSpace::MinContent => least,
                _ => whole,
            };
            gpui::size(known.width.unwrap_or(width), known.height.unwrap_or(height))
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut shown = self.text.text().w(bounds.size.width).into_any_element();
        shown.layout_as_root(bounds.size.map(Into::into), window, cx);
        shown.prepaint_at(bounds.origin, window, cx);
        self.shown = Some(shown);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(shown) = &mut self.shown {
            shown.paint(window, cx);
        }
    }
}

/// One tooltip for several texts in one element, such as a row's title and
/// its branch: the full value of each that's cut, a line each, or nothing
/// when all fit. Texts showing parts of one value give it once.
pub fn tooltip_of(texts: Vec<Clipped>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        let mut lines: Vec<&str> = Vec::new();
        for text in texts.iter().filter(|t| t.cut.get()) {
            if !lines.contains(&text.full.as_ref()) {
                lines.push(&text.full);
            }
        }
        if lines.is_empty() {
            return cx.new(|_| Nothing).into();
        }
        let text = lines
            .iter()
            .map(|line| break_points(line))
            .collect::<Vec<_>>()
            .join("\n");
        Tooltip::new(text)
            .max_w(px(TOOLTIP_MAX))
            .text_size(px(12.5))
            .build(window, cx)
    }
}

/// A tooltip with nothing in it, for text that fits.
struct Nothing;

impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The width `text` takes in one line, in the text style it's drawn in.
fn text_width(text: &str, window: &mut Window) -> f32 {
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    // Shaped as a single line, as it's drawn.
    let line: SharedString = text.replace('\n', " ").into();
    let run = style.to_run(line.len());
    let width: Pixels = window
        .text_system()
        .shape_line(line, size, &[run], None)
        .width;
    width.into()
}

/// Whether text `text` wide is cut off in a box `room` wide. A box sized to
/// its text is as wide as the text rounded up, so any width over the box's
/// is cut; the slack is for floating point, not for guessing.
fn cut_off(text: f32, room: f32) -> bool {
    text > room + 0.01
}

/// `text` with a place to break after each `/`, `-` and `_` within it, so a
/// path or branch name too long for a tooltip's line wraps between its parts
/// rather than in the middle of one. The breaks are zero-width spaces.
fn break_points(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if matches!(c, '/' | '-' | '_') && chars.peek().is_some_and(|next| !next.is_whitespace()) {
            out.push('\u{200B}');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::TypeId;

    const LONG: &str = "fix(app): line the stack panel and ⋯ menu up with the chip's edge";

    /// Texts laid out as the app lays them: one in a box sized to it, one
    /// in a row too narrow for it, one in a row wide enough.
    struct Texts([Clipped; 3]);

    impl Render for Texts {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let [own, narrow, wide] = &self.0;
            let row = |w: f32| div().w(px(w)).h(px(20.)).flex().text_size(px(12.5));
            div()
                .flex()
                .flex_col()
                .child(row(800.).child(own.el("own").flex_none()))
                .child(row(120.).child(narrow.el("narrow").flex_1()))
                .child(row(800.).child(wide.el("wide").flex_1()))
        }
    }

    fn window<'a>(
        cx: &'a mut gpui::TestAppContext,
        texts: [&str; 3],
    ) -> ([Clipped; 3], &'a mut gpui::VisualTestContext) {
        cx.update(gpui_kit::init);
        let texts = texts.map(Clipped::new);
        let shown = texts.clone();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| Texts(shown));
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.simulate_resize(gpui::size(px(900.), px(600.)));
        cx.run_until_parked();
        (texts, cx)
    }

    fn laid_out(cx: &mut gpui::TestAppContext, texts: [&str; 3]) -> [Clipped; 3] {
        window(cx, texts).0
    }

    /// The box painted over the window once the mouse has rested on the
    /// row `row` long enough for a tooltip, if any: the widest quad that
    /// wasn't there before, in pixels.
    fn tooltip_after_hovering(
        row: f32,
        cx: &mut gpui::VisualTestContext,
    ) -> Option<gpui::Size<f32>> {
        let quads = |cx: &mut gpui::VisualTestContext| cx.update(|w, _| w.painted_quads());
        let before: Vec<_> = quads(cx).iter().map(|q| q.bounds).collect();
        cx.simulate_mouse_move(
            gpui::point(px(60.), px(row * 20. + 10.)),
            None,
            Default::default(),
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        let scale = cx.update(|w, _| w.scale_factor());
        quads(cx)
            .into_iter()
            .filter(|q| !before.contains(&q.bounds))
            .map(|q| q.bounds.size)
            .max_by(|a, b| a.width.0.total_cmp(&b.width.0))
            .map(|size| gpui::size(size.width.0 / scale, size.height.0 / scale))
    }

    #[gpui::test]
    fn hovering_cut_text_shows_it_whole_and_wrapped(cx: &mut gpui::TestAppContext) {
        let longer = format!("{LONG}, {LONG}");
        let ([_, narrow, _], cx) = window(cx, ["fits", &longer, "fits"]);
        assert!(narrow.cut.get());
        let tooltip = tooltip_after_hovering(1., cx).expect("a tooltip");
        assert!(tooltip.width <= TOOLTIP_MAX, "{tooltip:?}");
        assert!(tooltip.height > 30., "long text wraps: {tooltip:?}");
    }

    #[gpui::test]
    fn hovering_text_that_fits_shows_nothing(cx: &mut gpui::TestAppContext) {
        let ([own, ..], cx) = window(cx, [LONG, "short", "short"]);
        assert!(!own.cut.get());
        assert_eq!(tooltip_after_hovering(0., cx), None);
    }

    #[gpui::test]
    fn only_text_too_wide_for_its_box_is_cut(cx: &mut gpui::TestAppContext) {
        let [own, narrow, wide] = laid_out(cx, [LONG, LONG, LONG]);
        assert!(!own.cut.get(), "a box sized to its text");
        assert!(narrow.cut.get(), "a row too narrow");
        assert!(!wide.cut.get(), "a row wide enough");
    }

    #[gpui::test]
    fn the_tooltip_says_nothing_while_the_text_fits(cx: &mut gpui::TestAppContext) {
        let [own, narrow, _] = laid_out(cx, [LONG, LONG, "short"]);
        let window = cx.add_empty_window();
        let built = |clip: &Clipped, cx: &mut gpui::VisualTestContext| {
            let tooltip = clip.tooltip();
            cx.update(|window, cx| tooltip(window, cx).entity_type())
        };
        assert_eq!(built(&own, window), TypeId::of::<Nothing>());
        assert_eq!(built(&narrow, window), TypeId::of::<Tooltip>());
    }

    /// Shortening text in a row too narrow for it, and in one wide enough.
    struct Rows([Clipped; 2]);

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let [narrow, wide] = &self.0;
            let row = |w: f32| div().w(px(w)).h(px(20.)).flex().text_size(px(12.5));
            div()
                .flex()
                .flex_col()
                .child(row(120.).child(narrow.shortening(px(40.))))
                .child(row(800.).child(wide.shortening(px(40.))))
        }
    }

    #[gpui::test]
    fn shortened_text_is_cut_only_where_it_shortens(cx: &mut gpui::TestAppContext) {
        let texts = [LONG, LONG].map(Clipped::new);
        let shown = texts.clone();
        let (_, cx) = cx.add_window_view(|_, _| Rows(shown));
        cx.run_until_parked();
        let [narrow, wide] = texts;
        assert!(narrow.cut.get(), "a row too narrow");
        assert!(!wide.cut.get(), "a row wide enough");
    }

    #[test]
    fn text_wider_than_its_box_is_cut() {
        assert!(cut_off(240.5, 220.));
        assert!(cut_off(220.5, 220.));
    }

    #[test]
    fn text_that_fits_its_box_is_not_cut() {
        assert!(!cut_off(120., 220.));
        // A box sized to its text is the text's width rounded up.
        assert!(!cut_off(219.3, 220.));
        assert!(!cut_off(220., 220.));
    }

    #[test]
    fn a_path_breaks_after_its_slashes() {
        assert_eq!(
            break_points("crates/app/src/window.rs"),
            "crates/\u{200B}app/\u{200B}src/\u{200B}window.rs"
        );
    }

    #[test]
    fn a_branch_breaks_after_its_dashes_and_underscores() {
        assert_eq!(
            break_points("feat/full-text_on"),
            "feat/\u{200B}full-\u{200B}text_\u{200B}on"
        );
    }

    #[test]
    fn no_break_is_added_at_the_end_or_before_a_space() {
        assert_eq!(break_points("a-"), "a-");
        assert_eq!(break_points("a - b"), "a - b");
        assert_eq!(break_points("/"), "/");
    }

    #[test]
    fn prose_is_left_as_it_is() {
        let title = "fix(app): fit the chip to its branch, with no empty space after it";
        assert_eq!(break_points(title), title);
    }
}
