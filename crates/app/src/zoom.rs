//! How large a picture is drawn in its file tab (`file.rs`), and where it's
//! scrolled: fitted to the tab, or at a zoom of its own, stepped by the
//! bar's menu and the keys, or anything between from a pinch or the wheel.
//! Whatever changes it, one point of the picture stays where it is on
//! screen: the one under the fingers or the pointer, or in the tab's middle.

use gpui::{
    Bounds, Context, Div, PinchEvent, Pixels, Point, ScrollDelta, ScrollEvent, ScrollHandle, Size,
    TouchPhase, point, prelude::*, px,
};
use std::{cell::Cell, rc::Rc};

/// The zooms a step goes through, 1 being the picture's own size.
const STEPS: [f32; 14] = [
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1., 1.25, 1.5, 2., 3., 4., 6., 8.,
];

/// The room left around a picture.
pub const PADDING: f32 = 12.;

/// A picture in a tab, both by their sizes: what the zoom works out from.
#[derive(Clone, Copy, Debug)]
struct Sizes {
    tab: Size<Pixels>,
    picture: Size<Pixels>,
}

impl Sizes {
    /// The zoom that fits the picture in the tab: never over its own size.
    fn fit(&self) -> f32 {
        let room =
            |tab: Pixels, picture: Pixels| (f32::from(tab) - 2. * PADDING) / f32::from(picture);
        room(self.tab.width, self.picture.width)
            .min(room(self.tab.height, self.picture.height))
            .clamp(0.001, 1.)
    }

    /// The least it zooms out to: the first step, or fitted if that's less.
    fn least(&self) -> f32 {
        STEPS[0].min(self.fit())
    }

    fn clamp(&self, zoom: f32) -> f32 {
        zoom.clamp(self.least(), STEPS[STEPS.len() - 1])
    }

    /// The next step in or out from `zoom`, or `zoom` at the last one.
    fn step(&self, zoom: f32, closer: bool) -> f32 {
        let next = match closer {
            true => STEPS.iter().copied().find(|s| *s > zoom + 0.001),
            false => (STEPS.iter().copied().rev())
                .chain([self.least()])
                .find(|s| *s < zoom - 0.001),
        };
        next.unwrap_or(zoom)
    }

    /// Where the picture's corner is in the tab at `zoom`, unscrolled:
    /// centered while there's room, or after the padding.
    fn corner(&self, zoom: f32) -> Point<Pixels> {
        let side = |tab: Pixels, picture: Pixels| ((tab - picture * zoom) / 2.).max(px(PADDING));
        point(
            side(self.tab.width, self.picture.width),
            side(self.tab.height, self.picture.height),
        )
    }

    /// Where the picture, zoomed `from` one zoom `to` another and scrolled
    /// to `offset`, is scrolled for what's `at` a point of the tab to stay
    /// there, as far as it scrolls.
    fn scrolled(
        &self,
        from: f32,
        to: f32,
        offset: Point<Pixels>,
        at: Point<Pixels>,
    ) -> Point<Pixels> {
        let (was, is) = (self.corner(from), self.corner(to));
        let side = |at: Pixels, was: Pixels, is: Pixels, offset: Pixels, tab, picture: Pixels| {
            let kept = (at - was - offset) * (to / from);
            let past: Pixels = picture * to + px(2. * PADDING) - tab;
            (at - is - kept).clamp(-past.max(px(0.)), px(0.))
        };
        let Sizes { tab, picture } = *self;
        point(
            side(at.x, was.x, is.x, offset.x, tab.width, picture.width),
            side(at.y, was.y, is.y, offset.y, tab.height, picture.height),
        )
    }
}

/// A picture's zoom and place in its tab.
#[derive(Default)]
pub struct Zoom {
    /// None while it's fitted, following the tab's size.
    zoom: Option<f32>,
    pub scroll: ScrollHandle,
    /// Where it was scrolled as it was let go, put back once it's decoded
    /// again.
    kept: Option<Point<Pixels>>,
    /// The picture's own size, once decoded.
    pub picture: Option<Size<Pixels>>,
    /// The tab's area for it in the window, as last laid out.
    pub tab: Rc<Cell<Bounds<Pixels>>>,
    pinch: Option<Pinch>,
}

/// Two fingers moving apart or together: worked out from where they began
/// each time, so the point under them comes back to them once there's room,
/// after a while with the picture kept centered or at its edge.
#[derive(Clone, Copy)]
struct Pinch {
    /// The zoom it began at, and where the picture was scrolled.
    zoom: f32,
    offset: Point<Pixels>,
    /// How far apart the fingers are, 1 being as they began.
    spread: f32,
}

impl Zoom {
    fn sizes(&self) -> Option<Sizes> {
        let tab = self.tab.get().size;
        let picture = self.picture?;
        let drawn = |s: Size<Pixels>| s.width > px(0.) && s.height > px(0.);
        (drawn(tab) && drawn(picture)).then_some(Sizes { tab, picture })
    }

    /// Its zoom, unless it's fitted.
    pub fn own(&self) -> Option<f32> {
        self.zoom
    }

    /// The zoom it's drawn at, once that's known.
    pub fn drawn(&self) -> Option<f32> {
        self.zoom.or_else(|| Some(self.sizes()?.fit()))
    }

    /// What the bar says: `Fit · 32%`, or `150%`.
    pub fn label(&self) -> String {
        let percent = self.drawn().map(percent);
        match (self.zoom, percent) {
            (None, Some(percent)) => format!("Fit · {percent}"),
            (_, percent) => percent.unwrap_or_else(|| "Fit".into()),
        }
    }

    pub fn can_step(&self, closer: bool) -> bool {
        (self.sizes().zip(self.drawn())).is_some_and(|(s, zoom)| s.step(zoom, closer) != zoom)
    }

    /// Zooms to `zoom`, or fits it with none, around `at` in the window, or
    /// the tab's middle.
    pub fn set(&mut self, zoom: Option<f32>, at: Option<Point<Pixels>>) {
        let Some(from) = self.drawn().filter(|_| self.sizes().is_some()) else {
            return;
        };
        let offset = self.offset();
        match zoom {
            Some(to) => self.zoom_from(from, offset, to, at),
            None => (self.zoom, self.kept) = (None, None),
        }
    }

    /// Where it's scrolled, or will be once it's decoded again.
    fn offset(&self) -> Point<Pixels> {
        match self.zoom {
            Some(_) => self.kept.unwrap_or_else(|| self.scroll.offset()),
            None => Point::default(),
        }
    }

    /// Zooms `to` a zoom what was `from` one and scrolled to `offset`,
    /// around `at` in the window, or the tab's middle.
    fn zoom_from(&mut self, from: f32, offset: Point<Pixels>, to: f32, at: Option<Point<Pixels>>) {
        let Some(sizes) = self.sizes() else { return };
        let to = sizes.clamp(to);
        let tab = self.tab.get();
        let at = at.unwrap_or_else(|| tab.center()) - tab.origin;
        self.scroll.set_offset(sizes.scrolled(from, to, offset, at));
        self.zoom = Some(to);
        self.kept = None;
    }

    pub fn step(&mut self, closer: bool) {
        if let Some((sizes, zoom)) = self.sizes().zip(self.drawn()) {
            self.set(Some(sizes.step(zoom, closer)), None);
        }
    }

    /// A click on the picture: at its own size around the point clicked, or
    /// fitted again.
    pub fn toggle(&mut self, at: Point<Pixels>) {
        self.set(self.zoom.is_none().then_some(1.), Some(at));
    }

    /// Two fingers on a touchpad moved apart or together by `delta`, as a
    /// part of how far apart they began.
    pub fn pinch(&mut self, delta: f32, phase: TouchPhase, at: Point<Pixels>) {
        let Some(zoom) = self.drawn() else { return };
        let mut pinch = match (phase, self.pinch) {
            (TouchPhase::Started, _) | (_, None) => Pinch {
                zoom,
                offset: self.offset(),
                spread: 1.,
            },
            (_, Some(pinch)) => pinch,
        };
        pinch.spread = (pinch.spread + delta).max(0.01);
        if delta != 0. {
            self.zoom_from(
                pinch.zoom,
                pinch.offset,
                pinch.zoom * pinch.spread,
                Some(at),
            );
        }
        self.pinch = (phase != TouchPhase::Ended).then_some(pinch);
    }

    /// The wheel turned, or two fingers moved, with the key that zooms held.
    pub fn wheel(&mut self, delta: ScrollDelta, at: Point<Pixels>) {
        let Some(zoom) = self.drawn() else { return };
        // A notch of the wheel is three lines: about a quarter closer.
        let by = match delta {
            ScrollDelta::Lines(lines) => lines.y * 0.075,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) * 0.004,
        };
        if by != 0. {
            self.set(Some(zoom * by.exp()), Some(at));
        }
    }

    /// Keeps its place while the picture is let go. One let go again before
    /// it's drawn has been scrolled elsewhere meanwhile.
    pub fn keep_place(&mut self) {
        if self.zoom.is_some() {
            let offset = self.scroll.offset();
            self.kept.get_or_insert(offset);
        }
    }

    /// Puts back the place kept, the picture being decoded again.
    pub fn put_back(&mut self) {
        if let Some(offset) = self.kept.take() {
            self.scroll.set_offset(offset);
        }
    }
}

/// `el`, zooming the picture in the view's `zoom` with a pinch over it, and
/// with the wheel or two fingers while Ctrl is held, or Cmd on macOS.
pub fn zooms<V: 'static>(el: Div, zoom: fn(&mut V) -> &mut Zoom, cx: &mut Context<V>) -> Div {
    el.on_pinch(cx.listener(move |v, ev: &PinchEvent, _, cx| {
        zoom(v).pinch(ev.delta, ev.phase, ev.position);
        cx.notify();
    }))
    .on_scroll(cx.listener(move |v, ev: &ScrollEvent, _, cx| {
        if ev.modifiers.secondary(cx) {
            zoom(v).wheel(ev.delta, ev.position);
            cx.stop_propagation();
            cx.notify();
        }
    }))
}

pub fn percent(zoom: f32) -> String {
    format!("{}%", (zoom * 100.).round().max(1.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn sizes(tab: (f32, f32), picture: (f32, f32)) -> Sizes {
        let of = |(w, h)| size(px(w), px(h));
        Sizes {
            tab: of(tab),
            picture: of(picture),
        }
    }

    /// A picture 2000 by 1000 in a tab 824 by 624 at (100, 50) in the
    /// window: fitted, that's 40%.
    fn zoom() -> Zoom {
        let zoom = Zoom {
            picture: Some(size(px(2000.), px(1000.))),
            ..Default::default()
        };
        zoom.tab.set(Bounds {
            origin: point(px(100.), px(50.)),
            size: size(px(824.), px(624.)),
        });
        zoom
    }

    /// The point of the picture, in its own pixels, that's drawn `at` a
    /// point of the window.
    fn under(zoom: &Zoom, at: Point<Pixels>) -> (f32, f32) {
        let drawn = zoom.drawn().unwrap();
        let offset = zoom
            .own()
            .map_or(Point::default(), |_| zoom.scroll.offset());
        let corner = zoom.tab.get().origin + zoom.sizes().unwrap().corner(drawn) + offset;
        let from = at - corner;
        (f32::from(from.x) / drawn, f32::from(from.y) / drawn)
    }

    #[track_caller]
    fn assert_near((x, y): (f32, f32), (to_x, to_y): (f32, f32)) {
        let near = (x - to_x).abs() < 0.1 && (y - to_y).abs() < 0.1;
        assert!(near, "({x}, {y}) isn't ({to_x}, {to_y})");
    }

    #[test]
    fn fitted_shrinks_to_the_tab_and_never_grows() {
        assert_eq!(sizes((824., 624.), (2000., 1000.)).fit(), 0.4);
        assert_eq!(sizes((824., 624.), (1000., 2400.)).fit(), 0.25);
        assert_eq!(sizes((824., 624.), (64., 64.)).fit(), 1.);
    }

    #[test]
    fn steps_go_on_from_between_and_stop_at_the_ends() {
        let s = sizes((824., 624.), (2000., 1000.));
        assert_eq!(s.step(0.4, true), 0.5);
        assert_eq!(s.step(0.4, false), 0.33);
        assert_eq!(s.step(1., true), 1.25);
        assert_eq!(s.step(1., false), 0.75);
        assert_eq!(s.step(8., true), 8.);
        assert_eq!(s.step(0.1, false), 0.1);
        // One that only fits under the first step goes down to fitted.
        let large = sizes((824., 624.), (16000., 1000.));
        assert_eq!(large.step(0.1, false), 0.05);
        assert_eq!(large.step(0.05, false), 0.05);
        assert_eq!(large.step(0.05, true), 0.1);
    }

    #[test]
    fn a_zoom_stays_within_its_ends() {
        let mut z = zoom();
        z.set(Some(100.), None);
        assert_eq!(z.own(), Some(8.));
        assert!(!z.can_step(true) && z.can_step(false));
        z.set(Some(0.0001), None);
        assert_eq!(z.own(), Some(0.1));
        assert!(z.can_step(true) && !z.can_step(false));
    }

    #[test]
    fn a_pinch_keeps_the_point_under_the_fingers() {
        let (mut z, at) = (zoom(), point(px(400.), px(300.)));
        let held = under(&z, at);
        z.pinch(0., TouchPhase::Started, at);
        assert_eq!(z.own(), None, "fingers down but not moved");
        for _ in 0..10 {
            z.pinch(0.2, TouchPhase::Moved, at);
            // Sideways there's room at once; it's lower than the tab, and
            // centered, for the first few.
            assert_near((under(&z, at).0, 0.), (held.0, 0.));
        }
        assert_near(under(&z, at), held);
        z.pinch(0., TouchPhase::Ended, at);
        // Three times as far apart as they began, from 40%.
        assert!((z.own().unwrap() - 1.2).abs() < 0.001);

        // The next one goes on from there, and out again.
        z.pinch(0., TouchPhase::Started, at);
        z.pinch(-0.25, TouchPhase::Moved, at);
        assert!((z.own().unwrap() - 0.9).abs() < 0.001);
        assert_near(under(&z, at), held);
    }

    #[test]
    fn a_pinch_past_an_end_comes_back_as_the_fingers_do() {
        let (mut z, at) = (zoom(), point(px(400.), px(300.)));
        z.set(Some(4.), None);
        z.pinch(0., TouchPhase::Started, at);
        z.pinch(2., TouchPhase::Moved, at);
        assert_eq!(z.own(), Some(8.));
        z.pinch(-2., TouchPhase::Moved, at);
        assert_eq!(z.own(), Some(4.));
    }

    #[test]
    fn the_wheel_keeps_the_point_under_the_pointer() {
        let (mut z, at) = (zoom(), point(px(600.), px(350.)));
        z.set(Some(1.), None);
        let held = under(&z, at);
        z.wheel(ScrollDelta::Lines(point(0., 3.)), at);
        assert!((1.2..1.3).contains(&z.own().unwrap()));
        assert_near(under(&z, at), held);
        z.wheel(ScrollDelta::Lines(point(0., -3.)), at);
        assert!((z.own().unwrap() - 1.).abs() < 0.001);
        assert_near(under(&z, at), held);
    }

    #[test]
    fn a_step_keeps_the_middle() {
        let mut z = zoom();
        let middle = z.tab.get().center();
        let held = under(&z, middle);
        for _ in 0..6 {
            z.step(true);
            assert_near(under(&z, middle), held);
        }
        assert_eq!(z.own(), Some(1.5));
    }

    #[test]
    fn a_picture_scrolls_no_further_than_its_edge() {
        let mut z = zoom();
        z.set(Some(2.), Some(point(px(140.), px(170.))));
        // Zoomed out around the far corner, the near edge would come in.
        z.set(Some(0.5), Some(point(px(900.), px(600.))));
        let offset = z.scroll.offset();
        assert!(offset.x <= px(0.) && offset.y <= px(0.), "{offset:?}");
        assert!(offset.x >= px(-(2000. * 0.5 + 24. - 824.)), "{offset:?}");
        assert_eq!(offset.y, px(0.), "it's lower than the tab");
    }

    #[test]
    fn a_click_goes_between_fitted_and_its_own_size() {
        let (mut z, at) = (zoom(), point(px(500.), px(362.)));
        let held = under(&z, at);
        z.toggle(at);
        assert_eq!(z.own(), Some(1.));
        assert_near(under(&z, at), held);
        z.toggle(at);
        assert_eq!(z.own(), None);
        z.set(Some(3.), None);
        z.toggle(at);
        assert_eq!(z.own(), None, "fitted from any zoom");
    }

    #[test]
    fn the_place_kept_comes_back() {
        let mut z = zoom();
        z.set(Some(2.), None);
        let at = z.scroll.offset();
        z.keep_place();
        z.scroll.set_offset(Point::default());
        z.keep_place();
        z.put_back();
        assert_eq!(z.scroll.offset(), at);
        assert_eq!(z.own(), Some(2.));
    }

    #[test]
    fn the_bar_says_fit_and_how_large_that_is() {
        let mut z = zoom();
        assert_eq!(z.label(), "Fit · 40%");
        z.set(Some(1.5), None);
        assert_eq!(z.label(), "150%");
        assert_eq!(Zoom::default().label(), "Fit");
    }
}
