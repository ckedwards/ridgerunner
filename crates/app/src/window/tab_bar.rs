//! The window's three rows of tabs, the workspaces in the title bar, a
//! workspace's runs and a run's own tabs, behave alike: tabs that don't fit
//! scroll sideways, by the wheel, a touchpad or a thin scrollbar along the
//! row's bottom, as VS Code's; the one shown is kept in view; and a tab moves
//! by dragging, as in Chrome: it follows the mouse along its row only, the
//! others sliding out of its way as it passes their middles, and settles into
//! its place when let go. Held near an end, it scrolls the row that way.
//! Sent to an end of the row from its menu, a tab slides there with the row
//! scrolling along, so it ends in view.
//!
//! The drag is the app's own, not GPUI's, whose preview follows the mouse in
//! both directions and doesn't animate: the mouse going down on a tab, then
//! moving and going up anywhere in the window, tracked through listeners on
//! the window while it's held. Until it has moved a few pixels it's a click.

use super::*;
use gpui::{DispatchPhase, MouseMoveEvent, MouseUpEvent, canvas};
use std::hash::{Hash, Hasher};

/// Which of the window's rows of tabs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Bar {
    /// The workspaces, in the title bar, after the overview's tab.
    Workspaces,
    /// The active workspace's runs, under it.
    Runs,
    /// The tabs on the active run's bench.
    Tabs,
}

/// How far the mouse moves along the row, held down on a tab, before the
/// tab is dragged rather than clicked, in pixels.
const DRAG_THRESHOLD: f32 = 4.;
/// How long a tab takes to slide to its new place, as in Chrome.
const SLIDE: Duration = Duration::from_millis(150);
/// How much longer than a slide the row takes to scroll with a tab sent to
/// an end, for each pixel it scrolls, in seconds, and the longest it takes.
const GLIDE_PER_PX: f32 = 0.000_15;
const GLIDE_MAX: Duration = Duration::from_millis(350);
/// How near an end of the row a dragged tab scrolls it, in pixels.
const DRAG_EDGE: f32 = 48.;
/// The fastest a dragged tab scrolls the row, in pixels a frame.
const DRAG_SPEED: f32 = 14.;
/// The height of the scrollbar, and the shortest its thumb gets.
const THUMB: f32 = 4.;
const THUMB_MIN: f32 = 24.;

/// A row of tabs' scrolling and dragging.
pub(super) struct TabBar {
    scroll: ScrollHandle,
    /// The tab last brought into view, with what it was brought into view
    /// for: what the row showed and how wide it was.
    in_view: Cell<Option<u64>>,
    /// What the row shows: another workspace's runs, or another run's tabs,
    /// drop a drag and any tab sliding.
    shows: Cell<Option<u64>>,
    /// The time the row was last drawn for, by [`Bars::tend`]: its scrolling
    /// and its tabs are all drawn where they are at this one time. Were each
    /// to read the clock, a frame held up between them would draw a tab
    /// further along than the row has scrolled with it, out of view.
    drawn: Instant,
    /// While a dragged tab is held near an end of the row, how fast the row
    /// scrolls that way, in pixels a frame: less than 0 to the start.
    edge_speed: f32,
    /// Scrolls the row while a dragged tab is held near one of its ends.
    edge_scrolling: Option<gpui::Task<()>>,
    /// Where the mouse went down on the scrollbar, and the row's offset
    /// then, while its thumb is dragged.
    thumb_grab: Option<(Pixels, Pixels)>,
    /// The mouse held down on a tab.
    press: Option<Press>,
    /// Tabs sliding to their places, by their place in the row.
    slides: Vec<Option<Slide>>,
    /// A tab let go, by its new place, drawn over the others until it has
    /// settled.
    settling: Option<usize>,
    /// The row scrolling with a tab sent to an end of it.
    glide: Option<Glide>,
    /// Set as a tab is sent to an end: the next [`TabBar::keep_in_view`]
    /// takes the tab shown where it is, rather than scrolling back to it,
    /// as the one sent is the one to keep in view.
    adopt: Cell<bool>,
}

/// The mouse held down on a tab.
struct Press {
    /// The tab, by its place in the row.
    from: usize,
    /// Where the mouse went down, and where it is now, across the window.
    down: Pixels,
    at: Pixels,
    /// Once it has moved far enough to drag the tab.
    drag: Option<Drag>,
}

/// A tab being dragged along its row.
struct Drag {
    /// Every tab of the row, as it stood when the drag began.
    spans: Vec<Span>,
    /// How far into the tab the mouse went down.
    grab: f32,
    /// The place it would take, let go now.
    to: usize,
}

/// A tab along its row: from the start of the row's first tab, whether or
/// not the row is scrolled.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Span {
    pub left: f32,
    pub width: f32,
}

impl Span {
    fn right(&self) -> f32 {
        self.left + self.width
    }

    fn middle(&self) -> f32 {
        self.left + self.width / 2.
    }
}

/// A tab sliding from one offset from its place in the row to another over
/// `time`, easing out as it nears it; or the row scrolling, for a [`Glide`].
#[derive(Clone, Copy, PartialEq, Debug)]
struct Slide {
    from: f32,
    to: f32,
    start: Instant,
    time: Duration,
}

impl Slide {
    fn at(&self, now: Instant) -> f32 {
        let t = (now.saturating_duration_since(self.start).as_secs_f32() / self.time.as_secs_f32())
            .clamp(0., 1.);
        self.from + (self.to - self.from) * ease_out(t)
    }

    fn done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.time
    }
}

/// The row scrolling with a tab sent to an end of it: its offset sliding,
/// as the tabs do and in step with them.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Glide {
    offset: Slide,
    /// The offset last set: another means the row was scrolled meanwhile,
    /// by the wheel or its scrollbar, and the glide gives way.
    set: f32,
}

/// Where a row `width` wide, scrolled to `offset` (0 or less) of `max`,
/// scrolls to bring a tab moved to `span` into view: none when it's in view
/// already; to the row's start or end when it's `first` or `last`, as a tab
/// sent to an end of the row; else as little as it takes.
pub(super) fn follow_offset(
    span: Span,
    first: bool,
    last: bool,
    offset: f32,
    max: f32,
    width: f32,
) -> Option<f32> {
    let seen = (-offset, -offset + width);
    if span.left >= seen.0 - 0.5 && span.right() <= seen.1 + 0.5 {
        return None;
    }
    let to = match span.left < seen.0 {
        true if first => 0.,
        true => -span.left,
        false if last => -max,
        false => width - span.right(),
    };
    Some(to.clamp(-max, 0.))
}

/// How long the row takes to scroll `distance` pixels with a tab sent to an
/// end: a slide's time, a little longer for a long way, and never long.
pub(super) fn glide_time(distance: f32) -> Duration {
    (SLIDE + Duration::from_secs_f32(distance.abs() * GLIDE_PER_PX)).min(GLIDE_MAX)
}

/// A cubic ease out: quick to leave, slow to arrive.
fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// The place a tab dragged from `from` by `dx` takes: past each tab its far
/// edge has passed the middle of.
pub(super) fn slot(spans: &[Span], from: usize, dx: f32) -> usize {
    let Some(tab) = spans.get(from) else {
        return from;
    };
    let (left, right) = (tab.left + dx, tab.right() + dx);
    let after = (from + 1..spans.len())
        .take_while(|&j| right > spans[j].middle())
        .count();
    if after > 0 {
        return from + after;
    }
    let before = (0..from)
        .rev()
        .take_while(|&j| left < spans[j].middle())
        .count();
    from - before
}

/// How far each tab of the row moves when the one at `from` goes to `to`,
/// the spaces between them kept: what the others slide toward as it's
/// dragged, and where the dragged one settles.
pub(super) fn shifts(spans: &[Span], from: usize, to: usize) -> Vec<f32> {
    let n = spans.len();
    if from >= n || to >= n {
        return vec![0.; n];
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.remove(from);
    order.insert(to, from);
    let gap = |k: usize| spans[k + 1].left - spans[k].right();
    let mut shifts = vec![0.; n];
    let mut left = spans[0].left;
    for (k, &tab) in order.iter().enumerate() {
        shifts[tab] = left - spans[tab].left;
        left += spans[tab].width + if k + 1 < n { gap(k) } else { 0. };
    }
    shifts
}

/// How far a tab dragged from `from` is drawn from its place, the mouse
/// wanting its left edge at `left`: kept within the part of the row in
/// sight, from `seen.0` to `seen.1`, and between the row's ends.
pub(super) fn drag_offset(spans: &[Span], from: usize, left: f32, seen: (f32, f32)) -> f32 {
    let Some(tab) = spans.get(from) else {
        return 0.;
    };
    let left = left.min(seen.1 - tab.width).max(seen.0);
    let first = spans.first().map_or(tab.left, |s| s.left);
    let last = spans.last().map_or(tab.right(), Span::right) - tab.width;
    left.min(last).max(first) - tab.left
}

/// Moves the item at `from` to `to`, the others between closing up.
pub(crate) fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from == to || from >= items.len() || to >= items.len() {
        return;
    }
    let item = items.remove(from);
    items.insert(to, item);
}

/// A button in a tab, such as its ×: a press on it is its own, neither
/// showing the tab nor starting to drag it, as in Chrome.
pub(super) fn own_press(button: Stateful<Div>) -> Stateful<Div> {
    button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// The scrollbar's thumb for a row `width` wide scrolled to `offset` (0 or
/// less) of `max`: its left edge and width, or none when nothing is out of
/// sight.
pub(super) fn thumb_span(offset: f32, max: f32, width: f32) -> Option<(f32, f32)> {
    if max < 0.5 || width <= 0. {
        return None;
    }
    let thumb = (width * width / (width + max)).max(THUMB_MIN).min(width);
    let left = (-offset / max).clamp(0., 1.) * (width - thumb);
    Some((left, thumb))
}

/// What's dragged for a row's scrollbar.
#[derive(Clone, Copy)]
struct Thumb(Bar);

fn hash(of: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

impl TabBar {
    pub(super) fn new() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            in_view: Cell::new(None),
            shows: Cell::new(None),
            drawn: Instant::now(),
            edge_speed: 0.,
            edge_scrolling: None,
            thumb_grab: None,
            press: None,
            slides: Vec::new(),
            settling: None,
            glide: None,
            adopt: Cell::new(false),
        }
    }

    /// The tab drawn over the others: the one dragged, or let go and not yet
    /// settled.
    pub(super) fn lifted(&self) -> Option<usize> {
        match &self.press {
            Some(Press {
                from,
                drag: Some(_),
                ..
            }) => Some(*from),
            _ => self.settling,
        }
    }

    /// Brings the tab at `at` into view when it, what the row shows (`for_`)
    /// or the row's width changes, however it was chosen. Once after a tab
    /// is sent to an end, `at` is taken where it is, as moving the one sent
    /// can change it.
    pub(super) fn keep_in_view(&self, for_: impl Hash, at: usize) {
        let width = f32::from(self.scroll.bounds().size.width).to_bits();
        let key = hash((for_, at, width));
        let was = self.in_view.replace(Some(key));
        if !self.adopt.take() && was != Some(key) {
            self.scroll.scroll_to_item(at);
        }
    }

    /// What the row shows, read as it's drawn: when it changes, a drag and
    /// the tabs sliding are dropped, as their places are another row's.
    fn shows(&mut self, what: u64) {
        if self.shows.replace(Some(what)) != Some(what) {
            self.press = None;
            self.slides.clear();
            self.settling = None;
            self.glide = None;
        }
    }

    /// Where the tab at `i` is drawn from its place in the row.
    fn offset(&self, i: usize) -> f32 {
        if let Some(Press {
            from,
            at,
            drag: Some(drag),
            ..
        }) = &self.press
            && *from == i
        {
            return self.drag_dx(*from, *at, drag);
        }
        self.slid(i)
    }

    /// How far its slide has the tab at `i` from its place in the row, as
    /// last drawn.
    fn slid(&self, i: usize) -> f32 {
        match self.slides.get(i) {
            Some(Some(slide)) => slide.at(self.drawn),
            _ => 0.,
        }
    }

    /// Whether any tab is still sliding.
    fn sliding(&self, now: Instant) -> bool {
        self.slides.iter().flatten().any(|s| !s.done(now))
    }

    /// Scrolls the row to where its glide has it at `now`, or straight to
    /// its end if `still`, and drops it once there or once the row was
    /// scrolled another way. True while it goes on.
    ///
    /// GPUI keeps the offset within the row's tabs as drawn, which the
    /// slides can draw short of its end for a moment: the glide isn't kept
    /// within that, its end was when it began, and the row being held there
    /// isn't it being scrolled another way.
    fn glide(&mut self, now: Instant, still: bool) -> bool {
        let Some(glide) = self.glide.as_mut() else {
            return false;
        };
        let offset = self.scroll.offset();
        let held = glide.set.max(-f32::from(self.scroll.max_offset().x));
        if (f32::from(offset.x) - held).abs() > 0.5 {
            self.glide = None;
            return false;
        }
        let done = still || glide.offset.done(now);
        let x = match done {
            true => glide.offset.to,
            false => glide.offset.at(now),
        };
        self.scroll.set_offset(gpui::point(px(x), offset.y));
        glide.set = x;
        if done {
            self.glide = None;
        }
        !done
    }

    /// How far the dragged tab is drawn from its place with the mouse at
    /// `at`, across the window.
    fn drag_dx(&self, from: usize, at: Pixels, drag: &Drag) -> f32 {
        let row = self.scroll.bounds();
        let scrolled = f32::from(self.scroll.offset().x);
        let start = f32::from(row.left());
        // From across the window to along the row.
        let along = |x: f32| x - start - scrolled;
        let seen = (along(start), along(start + f32::from(row.size.width)));
        drag_offset(&drag.spans, from, along(f32::from(at) - drag.grab), seen)
    }

    /// The tabs' places along the row, as last drawn, less any slide still
    /// going.
    fn spans(&self) -> Vec<Span> {
        let row = self.scroll.bounds();
        let mut spans = Vec::new();
        while let Some(b) = self.scroll.bounds_for_item(spans.len()) {
            spans.push(Span {
                left: f32::from(b.left() - row.left()) - self.slid(spans.len()),
                width: f32::from(b.size.width),
            });
        }
        spans
    }

    /// The tab at `from` taking its place at `to`, drawn `dx` from its
    /// place if it was dragged: each tab slides from where it's drawn to its
    /// place in the new order over `time`, the moved one drawn over the
    /// others until it has settled.
    fn settle(
        &mut self,
        spans: &[Span],
        from: usize,
        to: usize,
        dx: Option<f32>,
        time: Duration,
        now: Instant,
    ) {
        let shifts = shifts(spans, from, to);
        let mut slides = vec![None; spans.len()];
        for (i, shift) in shifts.into_iter().enumerate() {
            let drawn = match (i == from, dx) {
                (true, Some(dx)) => dx,
                _ => self.slid(i),
            };
            let from_place = drawn - shift;
            if from_place.abs() >= 0.5 {
                slides[crate::workspace::moved(i, from, to)] = Some(Slide {
                    from: from_place,
                    to: 0.,
                    start: now,
                    time,
                });
            }
        }
        self.slides = slides;
        self.settling = Some(to);
    }

    /// Sends the tab at `i` sliding toward `to`, from wherever it's drawn.
    fn slide(&mut self, i: usize, to: f32, now: Instant) {
        if self.slides.len() <= i {
            self.slides.resize(i + 1, None);
        }
        let from = self.slid(i);
        self.slides[i] = match (from - to).abs() < 0.5 && to == 0. {
            true => None,
            false => Some(Slide {
                from,
                to,
                start: now,
                time: SLIDE,
            }),
        };
    }
}

impl Bars for Root {
    fn bar(&self, which: Bar) -> &TabBar {
        match which {
            Bar::Workspaces => &self.bars[0],
            Bar::Runs => &self.bars[1],
            Bar::Tabs => &self.bars[2],
        }
    }

    fn bar_mut(&mut self, which: Bar) -> &mut TabBar {
        match which {
            Bar::Workspaces => &mut self.bars[0],
            Bar::Runs => &mut self.bars[1],
            Bar::Tabs => &mut self.bars[2],
        }
    }

    fn select(&mut self, which: Bar, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        match which {
            Bar::Workspaces => self.select_workspace(i, window, cx),
            // The row's places start after the lookout, which isn't in it.
            Bar::Runs => self.select_run(i + self.pinned_runs(), window, cx),
            Bar::Tabs => self.select_tab(i, window, cx),
        }
    }

    fn reorder(
        &mut self,
        which: Bar,
        from: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match which {
            Bar::Workspaces => self.reorder_workspace(from, to, window, cx),
            Bar::Runs => {
                let pinned = self.pinned_runs();
                self.reorder_run(from + pinned, to + pinned, window, cx)
            }
            Bar::Tabs => self.move_tab(from, to, window, cx),
        }
    }
}

impl Root {
    /// The active workspace's runs that stay before its row: the lookout.
    fn pinned_runs(&self) -> usize {
        self.workspace().map_or(0, |ws| ws.pinned())
    }

    /// Keeps each row's drag and slides in step with what it shows, before
    /// the rows are drawn.
    pub(super) fn tend_bars(&mut self, window: &Window, cx: &mut Context<Self>) {
        let ws = self.workspace();
        let run = ws.and_then(|ws| ws.run());
        let rows = [
            (Bar::Workspaces, hash(0), self.workspaces.len()),
            (
                Bar::Runs,
                hash(ws.map(|ws| ws.id)),
                ws.map_or(0, |ws| ws.runs.len() - ws.pinned()),
            ),
            (
                Bar::Tabs,
                hash((ws.map(|ws| ws.id), run.map(|r| r.id))),
                run.map_or(0, |r| r.tabs.len()),
            ),
        ];
        self.tend(rows, window, cx);
    }
}

/// A view with rows of tabs: the window's, or a test's.
pub(super) trait Bars: Sized + 'static {
    fn bar(&self, which: Bar) -> &TabBar;
    fn bar_mut(&mut self, which: Bar) -> &mut TabBar;
    /// Moves the row's tab at `from` to `to`, dragged there.
    fn reorder(
        &mut self,
        which: Bar,
        from: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    /// Shows the row's tab at `i`: pressed, as Chrome selects a tab as the
    /// mouse goes down on it, before it's dragged or let go.
    fn select(&mut self, which: Bar, i: usize, window: &mut Window, cx: &mut Context<Self>);

    /// The row's `i`th tab, `item`: shown as the mouse goes down on it; it
    /// moves by dragging and is drawn where its
    /// drag or its slide has it, the one lifted over the others. A button
    /// in it, such as its ×, takes its press with [`own_press`].
    fn bar_tab(
        &self,
        which: Bar,
        i: usize,
        count: usize,
        item: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bar = self.bar(which);
        let movable = count >= 2;
        let offset = bar.offset(i);
        let item = item
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    if movable {
                        this.bar_mut(which).press = Some(Press {
                            from: i,
                            down: ev.position.x,
                            at: ev.position.x,
                            drag: None,
                        });
                    }
                    this.select(which, i, window, cx);
                    // What the tab shows has the keys now: the press goes on
                    // to the window's root, which would take them.
                    window.prevent_default();
                    // Drawn again, to follow the mouse from here.
                    cx.notify();
                }),
            )
            .when(offset != 0., |d| d.relative().left(px(offset)));
        match bar.lifted() == Some(i) {
            true => deferred(item).with_priority(1).into_any_element(),
            false => item.into_any_element(),
        }
    }

    /// Keeps each row of `rows`, a bar with what it shows and how many tabs,
    /// in step before the rows are drawn: a drag or a slide is dropped with
    /// the workspace or run it was in, and a drag when a tab comes or goes
    /// under it. Asks for the next frame while any tab slides.
    fn tend<const N: usize>(
        &mut self,
        rows: [(Bar, u64, usize); N],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let still = cx.reduce_motion();
        let mut sliding = false;
        for (which, shows, count) in rows {
            let bar = self.bar_mut(which);
            bar.drawn = now;
            bar.shows(shows);
            if (bar.press.as_ref().and_then(|p| p.drag.as_ref()))
                .is_some_and(|d| d.spans.len() != count)
            {
                bar.press = None;
            }
            bar.slides.truncate(count);
            for slide in bar.slides.iter_mut() {
                if let Some(s) = slide {
                    // With motion reduced, a tab goes straight to its place.
                    if still {
                        s.from = s.to;
                    }
                    // Back in its place: a tab aside for a dragged one stays.
                    if s.done(now) && s.to == 0. || still && s.to == 0. {
                        *slide = None;
                    }
                }
            }
            if bar
                .settling
                .is_some_and(|i| bar.slides.get(i).is_none_or(Option::is_none))
            {
                bar.settling = None;
            }
            sliding |= bar.sliding(now) && !still;
            sliding |= bar.glide(now, still);
        }
        if sliding {
            window.request_animation_frame();
        }
    }

    /// A bar's row of tabs, `row`, scrolled sideways when they don't fit,
    /// with a thin scrollbar along its bottom while the mouse is over it and
    /// tabs are out of sight. The scroll offsets are those of the frame
    /// before: once this one is drawn, it's drawn again if they say
    /// otherwise.
    fn bar_row(
        &self,
        which: Bar,
        row: Stateful<Div>,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = cx.entity_id();
        let bar = self.bar(which);
        let scroll = bar.scroll.clone();
        let seen = |s: &ScrollHandle| (s.offset().x, s.max_offset().x, s.bounds().size.width);
        let drawn = seen(&scroll);
        window.on_next_frame(move |_, cx| {
            if seen(&scroll) != drawn {
                cx.notify(view);
            }
        });
        let (offset, max, width) = drawn;
        let span = thumb_span(f32::from(offset), f32::from(max), f32::from(width));
        let dragging = bar.thumb_grab.is_some() && cx.has_active_drag();
        let (shown, hovered) = (t.muted.opacity(0.4), t.muted.opacity(0.8));
        let group = SharedString::from(format!("{which:?}-strip"));
        let thumb = span.map(|(left, w)| {
            div()
                .id(SharedString::from(format!("{which:?}-thumb")))
                .absolute()
                .bottom_0()
                .left(px(left))
                .w(px(w))
                .h(px(THUMB))
                .occlude()
                .when(dragging, |d| d.bg(hovered))
                .when(!dragging, |d| {
                    d.group_hover(group.clone(), move |s| s.bg(shown))
                        .hover(move |s| s.bg(hovered))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let bar = this.bar_mut(which);
                        bar.thumb_grab = Some((ev.position.x, bar.scroll.offset().x));
                        cx.stop_propagation();
                    }),
                )
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_drag(Thumb(which), |_, _, _, cx| cx.new(|_| gpui::EmptyView))
        });
        // While a tab is held, the mouse is followed across the window: last
        // of all, so it's told of the mouse going up before the tabs, whose
        // click it stops when the tab was dragged.
        let follow = bar.press.is_some().then(|| {
            let this = cx.entity().downgrade();
            deferred(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let moved = this.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            let held = ev.pressed_button == Some(MouseButton::Left);
                            let _ = moved.update(cx, |root, cx| match held {
                                true => root.bar_drag_to(which, ev.position.x, cx),
                                // Let go where the window didn't hear it.
                                false => {
                                    root.bar_let_go(which, window, cx);
                                }
                            });
                        });
                        let up = this.clone();
                        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left {
                                return;
                            }
                            let dropped = up
                                .update(cx, |root, cx| root.bar_let_go(which, window, cx))
                                .unwrap_or(false);
                            if dropped {
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
            .with_priority(2)
        });
        div()
            .group(group)
            .relative()
            .min_w_0()
            .h_full()
            .flex()
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<Thumb>, _, cx| {
                if ev.drag(cx).0 == which {
                    this.drag_bar_thumb(which, ev.event.position.x, cx)
                }
            }))
            .child(row.overflow_x_scroll().track_scroll(&bar.scroll))
            .children(thumb)
            .children(follow)
    }

    /// The mouse, held down on one of the row's tabs, at `x`: past a few
    /// pixels the tab is dragged, the others sliding aside as it passes
    /// them, and held near an end it scrolls the row.
    fn bar_drag_to(&mut self, which: Bar, x: Pixels, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let bar = self.bar_mut(which);
        let Some((from, down, dragging)) = bar.press.as_mut().map(|press| {
            press.at = x;
            (press.from, press.down, press.drag.is_some())
        }) else {
            return;
        };
        if !dragging {
            if f32::from(x - down).abs() < DRAG_THRESHOLD {
                return;
            }
            let row = bar.scroll.bounds();
            let spans = bar.spans();
            let Some(tab) = spans.get(from) else {
                bar.press = None;
                return;
            };
            let scrolled = f32::from(bar.scroll.offset().x);
            let grab = f32::from(down - row.left()) - scrolled - tab.left;
            if let Some(press) = bar.press.as_mut() {
                press.drag = Some(Drag {
                    to: from,
                    spans,
                    grab,
                });
            }
            bar.settling = None;
        }
        self.bar_dragged(which, now, cx);
        self.bar_scroll_near_end(which, x, cx);
    }

    /// The dragged tab has moved, or the row under it: the others slide to
    /// make room where it would go.
    fn bar_dragged(&mut self, which: Bar, now: Instant, cx: &mut Context<Self>) {
        let bar = self.bar_mut(which);
        let Some((from, at)) = bar.press.as_ref().map(|p| (p.from, p.at)) else {
            return;
        };
        let Some(drag) = bar.press.as_ref().and_then(|p| p.drag.as_ref()) else {
            return;
        };
        let dx = bar.drag_dx(from, at, drag);
        let to = slot(&drag.spans, from, dx);
        if to != drag.to {
            let shifts = shifts(&drag.spans, from, to);
            for (i, shift) in shifts.into_iter().enumerate() {
                if i != from {
                    bar.slide(i, shift, now);
                }
            }
            if let Some(drag) = bar.press.as_mut().and_then(|p| p.drag.as_mut()) {
                drag.to = to;
            }
        }
        cx.notify();
    }

    /// The mouse let go of a tab: a dragged one takes its new place,
    /// sliding the rest of the way there, and true is returned, as the
    /// mouse going up is the drag's and not a click.
    fn bar_let_go(&mut self, which: Bar, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        let bar = self.bar_mut(which);
        bar.edge_speed = 0.;
        let Some(press) = bar.press.take() else {
            return false;
        };
        let Some(drag) = &press.drag else {
            return false;
        };
        let (from, to) = (press.from, drag.to);
        let dx = bar.drag_dx(from, press.at, drag);
        let spans = drag.spans.clone();
        bar.settle(&spans, from, to, Some(dx), SLIDE, now);
        if from != to {
            self.reorder(which, from, to, window, cx);
        }
        cx.notify();
        true
    }

    /// Moves the row's tab at `from` to `to` by its keys, the two sliding
    /// past each other as a drag's tabs do. Not while a tab is
    /// held.
    fn bar_nudge(
        &mut self,
        which: Bar,
        from: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bar_move(which, from, to, false, window, cx);
    }

    /// Moves the row's tab at `from` to an end of it, `to`, from its menu:
    /// sliding there as [`Bars::bar_nudge`] has it, and if its new place is
    /// out of sight, the row scrolling along with it in step, so it stays
    /// in view on its way and ends in view at its end. It's then the tab
    /// kept in view, rather than the one shown.
    fn bar_send(
        &mut self,
        which: Bar,
        from: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bar_move(which, from, to, true, window, cx);
    }

    fn bar_move(
        &mut self,
        which: Bar,
        from: usize,
        to: usize,
        follow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let still = cx.reduce_motion();
        let bar = self.bar_mut(which);
        let spans = bar.spans();
        let n = spans.len();
        if bar.press.is_some() || from == to || from >= n || to >= n {
            return;
        }
        let offset = f32::from(bar.scroll.offset().x);
        let scroll_to = follow
            .then(|| {
                let moved = Span {
                    left: spans[from].left + shifts(&spans, from, to)[from],
                    width: spans[from].width,
                };
                let (max, width) = (bar.scroll.max_offset().x, bar.scroll.bounds().size.width);
                follow_offset(
                    moved,
                    to == 0,
                    to + 1 == n,
                    offset,
                    f32::from(max),
                    f32::from(width),
                )
            })
            .flatten();
        let time = scroll_to.map_or(SLIDE, |x| glide_time(x - offset));
        if !still {
            bar.settle(&spans, from, to, None, time, now);
        }
        bar.glide = scroll_to.map(|to| Glide {
            offset: Slide {
                from: offset,
                to,
                start: now,
                time,
            },
            set: offset,
        });
        // With motion reduced, straight there.
        if still {
            bar.glide(now, true);
        }
        if follow {
            bar.adopt.set(true);
        }
        self.reorder(which, from, to, window, cx);
        cx.notify();
    }

    /// While a tab is dragged, scrolls the row when the mouse is within
    /// `DRAG_EDGE` of either end, or past it: faster the nearer the end, so
    /// a tab can be taken to a place scrolled out of sight.
    fn bar_scroll_near_end(&mut self, which: Bar, x: Pixels, cx: &mut Context<Self>) {
        let bar = self.bar_mut(which);
        let row = bar.scroll.bounds();
        let from_start = f32::from(x - row.left());
        let from_end = f32::from(row.right() - x);
        let nearness = |d: f32| ((DRAG_EDGE - d) / DRAG_EDGE).clamp(0., 1.);
        bar.edge_speed = if from_start < DRAG_EDGE {
            -nearness(from_start) * DRAG_SPEED
        } else if from_end < DRAG_EDGE {
            nearness(from_end) * DRAG_SPEED
        } else {
            0.
        };
        if bar.edge_speed == 0. || bar.edge_scrolling.is_some() {
            return;
        }
        bar.edge_scrolling = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let going = this.update(cx, |this, cx| {
                    let bar = this.bar_mut(which);
                    let dragging = bar.press.as_ref().is_some_and(|p| p.drag.is_some());
                    if bar.edge_speed == 0. || !dragging {
                        bar.edge_scrolling = None;
                        return false;
                    }
                    let (offset, max) = (bar.scroll.offset(), bar.scroll.max_offset());
                    let x = (offset.x - px(bar.edge_speed)).clamp(-max.x, px(0.));
                    if x != offset.x {
                        bar.scroll.set_offset(gpui::point(x, offset.y));
                        this.bar_dragged(which, cx.background_executor().now(), cx);
                    }
                    true
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        }));
    }

    /// Scrolls a row as its scrollbar's thumb is dragged to `x`.
    fn drag_bar_thumb(&mut self, which: Bar, x: Pixels, cx: &mut Context<Self>) {
        let bar = self.bar_mut(which);
        let Some((start, from)) = bar.thumb_grab else {
            return;
        };
        let (max, width) = (bar.scroll.max_offset().x, bar.scroll.bounds().size.width);
        let Some((_, thumb)) = thumb_span(f32::from(from), f32::from(max), f32::from(width)) else {
            return;
        };
        let travel = f32::from(width) - thumb;
        if travel <= 0. {
            return;
        }
        let moved = f32::from(x - start) * f32::from(max) / travel;
        let offset = bar.scroll.offset();
        let to = (from - px(moved)).clamp(-max, px(0.));
        if to != offset.x {
            bar.scroll.set_offset(gpui::point(to, offset.y));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tabs `widths` wide, side by side `gap` apart, from 0.
    fn row(widths: &[f32], gap: f32) -> Vec<Span> {
        let mut left = 0.;
        (widths.iter())
            .map(|&width| {
                let span = Span { left, width };
                left += width + gap;
                span
            })
            .collect()
    }

    #[test]
    fn the_thumb_is_the_share_in_sight_and_moves_with_the_row() {
        // 400 wide of 1000: the thumb is 160, from 0 to the far end.
        assert_eq!(thumb_span(0., 600., 400.), Some((0., 160.)));
        assert_eq!(thumb_span(-300., 600., 400.), Some((120., 160.)));
        assert_eq!(thumb_span(-600., 600., 400.), Some((240., 160.)));
        // Never too short to grab, and none when everything fits.
        assert_eq!(thumb_span(0., 100_000., 400.).map(|t| t.1), Some(THUMB_MIN));
        assert_eq!(thumb_span(0., 0., 400.), None);
    }

    #[test]
    fn a_dragged_tab_passes_a_neighbor_once_its_edge_passes_the_middle() {
        // a b c d, 100 wide each; b's right edge at 200, c's middle at 250.
        let spans = row(&[100., 100., 100., 100.], 0.);
        assert_eq!(slot(&spans, 1, 0.), 1);
        assert_eq!(slot(&spans, 1, 49.), 1);
        assert_eq!(slot(&spans, 1, 51.), 2);
        assert_eq!(slot(&spans, 1, 151.), 3);
        // Leftward, its left edge past a's middle at 50.
        assert_eq!(slot(&spans, 1, -49.), 1);
        assert_eq!(slot(&spans, 1, -51.), 0);
        // Tabs of different widths: a wide one passes a narrow one sooner.
        let spans = row(&[200., 60., 60.], 4.);
        // c's middle is at 200 + 4 + 60 + 4 + 30 = 298; a's right edge 200.
        assert_eq!(slot(&spans, 0, 97.), 1);
        assert_eq!(slot(&spans, 0, 99.), 2);
    }

    #[test]
    fn a_dragged_tab_stays_within_its_row() {
        // a b c d: d dragged as far left as it goes is first.
        let spans = row(&[60., 100., 100., 100.], 0.);
        assert_eq!(slot(&spans, 3, -1000.), 0);
        let mut tabs = vec!["a", "b", "c", "d"];
        move_item(&mut tabs, 3, slot(&spans, 3, -1000.));
        assert_eq!(tabs, ["d", "a", "b", "c"]);
        // Its offset is kept between the row's ends.
        let seen = (-1000., 1000.);
        assert_eq!(drag_offset(&spans, 3, -500., seen), -260.);
        assert_eq!(drag_offset(&spans, 1, 900., seen), 260. - 60.);
    }

    #[test]
    fn a_dragged_tab_stays_in_sight() {
        // The row scrolled to show 150 to 350 of it: a tab 100 wide wanted
        // at 400 is held at 250, its right edge at the row's.
        let spans = row(&[100., 100., 100., 100.], 0.);
        assert_eq!(drag_offset(&spans, 1, 400., (150., 350.)), 150.);
        assert_eq!(drag_offset(&spans, 1, 0., (150., 350.)), 50.);
    }

    #[test]
    fn the_others_slide_aside_by_the_dragged_tabs_width() {
        // a b c d with gaps of 4: b dragged past d. c and d move left by
        // b's width and its gap; b settles where d began, less the space
        // its own width leaves.
        let spans = row(&[100., 60., 100., 100.], 4.);
        assert_eq!(shifts(&spans, 1, 3), vec![0., 208., -64., -64.]);
        // d dragged to the front: the rest move right by d's width and gap.
        assert_eq!(shifts(&spans, 3, 0), vec![104., 104., 104., -272.]);
        // Not moved, nothing slides.
        assert_eq!(shifts(&spans, 2, 2), vec![0.; 4]);
    }

    /// A row of tabs, 100 wide, each with a × at its right end.
    struct Row {
        bar: TabBar,
        tabs: Vec<usize>,
        clicked: Vec<usize>,
        selected: Option<usize>,
        closed: Vec<usize>,
        /// The tab kept in view, as the row's shown one.
        kept: Option<usize>,
        /// The view's own, which takes the keys on a press anywhere in it,
        /// as the window's does.
        focus: FocusHandle,
        /// What each tab shows, by tab.
        shows: Vec<FocusHandle>,
        /// How long each frame is held up between the row being scrolled
        /// and its tabs being drawn.
        held_up: Duration,
    }

    impl Bars for Row {
        fn bar(&self, _: Bar) -> &TabBar {
            &self.bar
        }

        fn bar_mut(&mut self, _: Bar) -> &mut TabBar {
            &mut self.bar
        }

        fn reorder(
            &mut self,
            _: Bar,
            from: usize,
            to: usize,
            _: &mut Window,
            _: &mut Context<Self>,
        ) {
            move_item(&mut self.tabs, from, to);
        }

        fn select(&mut self, _: Bar, i: usize, window: &mut Window, cx: &mut Context<Self>) {
            let tab = self.tabs[i];
            self.selected = Some(tab);
            window.focus(&self.shows[tab], cx);
        }
    }

    impl Render for Row {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.tend([(Bar::Tabs, 0, self.tabs.len())], window, cx);
            // Only the clock: running what's due, as the executor's own
            // `advance_clock` does, can't be done while drawing.
            let dispatcher = cx.background_executor().dispatcher().clone();
            let clock = dispatcher.as_test().unwrap().scheduler().clock();
            clock.advance(self.held_up);
            if let Some(at) = (self.kept).and_then(|k| self.tabs.iter().position(|&t| t == k)) {
                self.bar.keep_in_view(0, at);
            }
            let count = self.tabs.len();
            let mut row = div().id("row").min_w_0().h_full().flex();
            for (i, tab) in self.tabs.clone().into_iter().enumerate() {
                let item = div()
                    .id(SharedString::from(format!("tab-{tab}")))
                    .debug_selector(move || format!("tab-{tab}"))
                    .flex_none()
                    .w(px(100.))
                    .h_full()
                    .relative()
                    .on_click(cx.listener(move |this, _, _, _| this.clicked.push(tab)))
                    .child(
                        own_press(div().id(SharedString::from(format!("close-{tab}"))))
                            .absolute()
                            .right_0()
                            .top_0()
                            .w(px(20.))
                            .h_full()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.closed.push(tab)
                            })),
                    );
                row = row.child(self.bar_tab(Bar::Tabs, i, count, item, cx));
            }
            let t = Theme::new(crate::theme::Pair::House, true);
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(
                    div()
                        .h(px(30.))
                        .flex()
                        .child(self.bar_row(Bar::Tabs, row, &t, window, cx)),
                )
                .children(
                    (self.selected).map(|tab| div().size(px(20.)).track_focus(&self.shows[tab])),
                )
        }
    }

    fn shown(cx: &mut gpui::TestAppContext) -> (Entity<Row>, &mut gpui::VisualTestContext) {
        shown_with(cx, 5, None)
    }

    /// A row of `count` tabs in a window 1000 wide, `kept` kept in view.
    fn shown_with(
        cx: &mut gpui::TestAppContext,
        count: usize,
        kept: Option<usize>,
    ) -> (Entity<Row>, &mut gpui::VisualTestContext) {
        let (row, cx) = cx.add_window_view(|_, cx| Row {
            bar: TabBar::new(),
            tabs: (0..count).collect(),
            clicked: Vec::new(),
            selected: None,
            closed: Vec::new(),
            kept,
            focus: cx.focus_handle(),
            shows: (0..count).map(|_| cx.focus_handle()).collect(),
            held_up: Duration::ZERO,
        });
        cx.simulate_resize(gpui::size(px(1000.), px(200.)));
        cx.run_until_parked();
        (row, cx)
    }

    /// The mouse held down at `from`, moved along to `to` and let go.
    fn drag(cx: &mut gpui::VisualTestContext, from: (f32, f32), to: (f32, f32), up: bool) {
        let none = gpui::Modifiers::none();
        let at = |(x, y): (f32, f32)| gpui::point(px(x), px(y));
        cx.simulate_mouse_down(at(from), MouseButton::Left, none);
        let steps = 10;
        for k in 1..=steps {
            let f = k as f32 / steps as f32;
            let x = from.0 + (to.0 - from.0) * f;
            let y = from.1 + (to.1 - from.1) * f;
            cx.simulate_mouse_move(at((x, y)), MouseButton::Left, none);
        }
        if up {
            cx.simulate_mouse_up(at(to), MouseButton::Left, none);
        }
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_dragged_tab_moves_only_along_its_row_and_takes_its_place(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown(cx);
        let top = cx.debug_bounds("tab-1").unwrap().top();
        // Tab 1 dragged right by 110 and 50 down, past tab 2's middle.
        drag(cx, (150., 15.), (260., 65.), false);
        let held = cx.debug_bounds("tab-1").unwrap();
        assert_eq!((held.left(), held.top()), (px(210.), top));
        // Tab 2 slides into the space it left, and stays there.
        cx.executor().advance_clock(SLIDE);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("tab-2").unwrap().left(), px(100.));
        cx.simulate_mouse_up(
            gpui::point(px(260.), px(65.)),
            MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        row.read_with(cx, |row, _| {
            assert_eq!(row.tabs, [0, 2, 1, 3, 4]);
            // Let go over a tab, it isn't a click.
            assert!(row.clicked.is_empty(), "{:?}", row.clicked);
            // It was shown as the mouse went down on it.
            assert_eq!(row.selected, Some(1));
        });
        // Settled into its place.
        cx.executor().advance_clock(SLIDE);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("tab-1").unwrap().left(), px(200.));
    }

    #[gpui::test]
    fn a_tab_clicked_without_moving_is_a_click(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown(cx);
        // Moved less than the threshold.
        drag(cx, (350., 15.), (352., 15.), true);
        row.read_with(cx, |row, _| {
            assert_eq!(row.tabs, [0, 1, 2, 3, 4]);
            assert_eq!(row.clicked, [3]);
        });
    }

    #[gpui::test]
    fn a_tab_is_shown_as_the_mouse_goes_down(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown(cx);
        let none = gpui::Modifiers::none();
        cx.simulate_mouse_down(gpui::point(px(250.), px(15.)), MouseButton::Left, none);
        cx.run_until_parked();
        row.read_with(cx, |row, _| assert_eq!(row.selected, Some(2)));
        // Another, once it's let go.
        cx.simulate_mouse_up(gpui::point(px(250.), px(15.)), MouseButton::Left, none);
        cx.simulate_mouse_down(gpui::point(px(50.), px(15.)), MouseButton::Left, none);
        cx.run_until_parked();
        row.read_with(cx, |row, _| assert_eq!(row.selected, Some(0)));
    }

    #[gpui::test]
    fn what_a_clicked_tab_shows_has_the_keys(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown(cx);
        let has_keys = |cx: &mut gpui::VisualTestContext, tab: usize| {
            cx.update(|window, cx| row.read(cx).shows[tab].is_focused(window))
        };
        // The first tab, others, and the one shown already.
        for (x, tab) in [(250., 2), (50., 0), (150., 1), (150., 1)] {
            let at = gpui::point(px(x), px(15.));
            cx.simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(has_keys(cx, tab), "tab {tab}, pressed");
            cx.simulate_mouse_up(at, MouseButton::Left, gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(has_keys(cx, tab), "tab {tab}, let go");
        }
        // Dragged too.
        drag(cx, (250., 15.), (360., 15.), true);
        assert!(has_keys(cx, 2), "tab 2, dragged");
    }

    #[gpui::test]
    fn a_press_on_a_tabs_close_button_is_its_own(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown(cx);
        // Pressed on tab 2's ×, moved well along, and let go back on it.
        drag(cx, (290., 15.), (450., 15.), false);
        assert_eq!(cx.debug_bounds("tab-2").unwrap().left(), px(200.));
        let none = gpui::Modifiers::none();
        let back = gpui::point(px(290.), px(15.));
        cx.simulate_mouse_move(back, MouseButton::Left, none);
        cx.simulate_mouse_up(back, MouseButton::Left, none);
        cx.run_until_parked();
        // Let go on it, the × was clicked: the tab neither moved nor was
        // shown, nor clicked itself.
        row.read_with(cx, |row, _| {
            assert_eq!(row.tabs, [0, 1, 2, 3, 4]);
            assert_eq!(row.closed, [2]);
            assert_eq!(row.selected, None);
            assert!(row.clicked.is_empty(), "{:?}", row.clicked);
        });
    }

    #[gpui::test]
    fn a_tab_moved_by_its_keys_slides_into_place(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown(cx);
        cx.update(|window, cx| {
            row.update(cx, |row, cx| row.bar_nudge(Bar::Tabs, 2, 3, window, cx))
        });
        cx.run_until_parked();
        row.read_with(cx, |row, _| assert_eq!(row.tabs, [0, 1, 3, 2, 4]));
        // Drawn from where it was, on its way to its new place.
        let left = cx.debug_bounds("tab-2").unwrap().left();
        assert!(left < px(300.), "{left:?}");
        cx.executor().advance_clock(SLIDE);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("tab-2").unwrap().left(), px(300.));
        assert_eq!(cx.debug_bounds("tab-3").unwrap().left(), px(200.));
        // Never past the row's end.
        cx.update(|window, cx| {
            row.update(cx, |row, cx| row.bar_nudge(Bar::Tabs, 4, 5, window, cx))
        });
        row.read_with(cx, |row, _| assert_eq!(row.tabs, [0, 1, 3, 2, 4]));
    }

    #[gpui::test]
    fn a_tabs_place_is_known_while_it_slides(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown(cx);
        cx.update(|window, cx| {
            row.update(cx, |row, cx| row.bar_nudge(Bar::Tabs, 2, 3, window, cx))
        });
        cx.executor().advance_clock(SLIDE / 3);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let left = cx.debug_bounds("tab-2").unwrap().left();
        assert!(px(200.) < left && left < px(300.), "{left:?}");
        // Some time after it was drawn, the next frame not drawn yet.
        cx.executor().advance_clock(SLIDE / 3);
        row.read_with(cx, |row, _| {
            for (i, span) in row.bar.spans().into_iter().enumerate() {
                assert!((span.left - i as f32 * 100.).abs() < 1., "{i}: {span:?}");
            }
        });
    }

    /// The row's scroll offset, after waiting `wait` and drawing it again.
    fn scrolled(row: &Entity<Row>, cx: &mut gpui::VisualTestContext, wait: Duration) -> f32 {
        cx.executor().advance_clock(wait);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        row.read_with(cx, |row, _| f32::from(row.bar.scroll.offset().x))
    }

    #[gpui::test]
    fn a_tab_sent_to_an_end_out_of_sight_scrolls_the_row_along(cx: &mut gpui::TestAppContext) {
        // 15 tabs, 1500 wide in 1000: 500 out of sight. Tab 2 is the one
        // shown, kept in view; sending tab 1 on changes its place.
        let (row, cx) = shown_with(cx, 15, Some(2));
        let max = row.read_with(cx, |row, _| f32::from(row.bar.scroll.max_offset().x));
        assert_eq!(max, 500.);
        assert_eq!(scrolled(&row, cx, Duration::ZERO), 0.);
        let send = |cx: &mut gpui::VisualTestContext, from, to| {
            cx.update(|window, cx| {
                row.update(cx, |row, cx| row.bar_send(Bar::Tabs, from, to, window, cx))
            });
        };
        // Each frame is held up, and the tab stays in view all the same: for
        // long enough that one drawn further along than the row has scrolled
        // would be out of view by whole pixels.
        row.update(cx, |row, _| row.held_up = Duration::from_millis(40));
        send(cx, 1, 14);
        row.read_with(cx, |row, _| assert_eq!(row.tabs[14], 1));
        // Frame by frame on its way, the row scrolls toward the end, the
        // tab in view with it.
        let partway = scrolled(&row, cx, Duration::from_millis(60));
        assert!(-max < partway && partway < 0., "{partway}");
        let frame = Duration::from_millis(16);
        for _ in 0..GLIDE_MAX.div_duration_f32(frame).ceil() as usize {
            let at = scrolled(&row, cx, frame);
            assert!(-max <= at && at <= partway, "{at}");
            let tab = cx.debug_bounds("tab-1").unwrap();
            assert!(tab.left() >= px(0.) && tab.right() <= px(1000.), "{tab:?}");
        }
        // At the end, it's at the row's end, in view, and stays there: tab
        // 2, now at 1, doesn't bring the row back.
        assert_eq!(scrolled(&row, cx, Duration::from_millis(20)), -max);
        assert_eq!(scrolled(&row, cx, Duration::from_millis(20)), -max);
        assert_eq!(cx.debug_bounds("tab-1").unwrap().right(), px(1000.));
        // Back to the front, the row scrolls to its start.
        send(cx, 14, 0);
        assert_eq!(scrolled(&row, cx, GLIDE_MAX), 0.);
        assert_eq!(cx.debug_bounds("tab-1").unwrap().left(), px(0.));
    }

    #[gpui::test]
    fn a_tab_sent_to_an_end_in_sight_moves_without_scrolling(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown_with(cx, 15, None);
        cx.update(|window, cx| row.update(cx, |row, cx| row.bar_send(Bar::Tabs, 6, 0, window, cx)));
        row.read_with(cx, |row, _| {
            assert_eq!(row.tabs[0], 6);
            assert_eq!(row.bar.glide, None);
        });
        assert_eq!(scrolled(&row, cx, SLIDE), 0.);
        assert_eq!(cx.debug_bounds("tab-6").unwrap().left(), px(0.));
    }

    #[test]
    fn a_tab_sent_out_of_sight_scrolls_the_row_to_its_end() {
        // 1500 wide in 1000, scrolled to its start: a tab moved to the end
        // takes the row to its end; one in view doesn't move it.
        let last = Span {
            left: 1400.,
            width: 100.,
        };
        assert_eq!(
            follow_offset(last, false, true, 0., 500., 1000.),
            Some(-500.)
        );
        assert_eq!(follow_offset(last, false, true, -500., 500., 1000.), None);
        // Scrolled to the end, one moved to the front takes it to its
        // start, padding and all; one in view doesn't move it.
        let first = Span {
            left: 8.,
            width: 100.,
        };
        assert_eq!(
            follow_offset(first, true, false, -500., 500., 1000.),
            Some(0.)
        );
        assert_eq!(follow_offset(first, true, false, -3., 500., 1000.), None);
        // Partly out of sight is out of sight.
        assert_eq!(
            follow_offset(last, false, true, -450., 500., 1000.),
            Some(-500.)
        );
        // Elsewhere, as little as it takes.
        let mid = Span {
            left: 1100.,
            width: 100.,
        };
        assert_eq!(
            follow_offset(mid, false, false, 0., 500., 1000.),
            Some(-200.)
        );
    }

    #[test]
    fn a_long_scroll_takes_a_little_longer_than_a_slide() {
        assert_eq!(glide_time(0.), SLIDE);
        assert!(glide_time(-400.) > SLIDE && glide_time(-400.) < GLIDE_MAX);
        assert_eq!(glide_time(400.), glide_time(-400.));
        assert_eq!(glide_time(100_000.), GLIDE_MAX);
    }

    #[gpui::test]
    fn a_tab_dragged_past_an_end_stops_there(cx: &mut gpui::TestAppContext) {
        let (row, cx) = shown(cx);
        // Tab 3 dragged far past the start is first.
        drag(cx, (350., 15.), (-400., 15.), false);
        assert_eq!(cx.debug_bounds("tab-3").unwrap().left(), px(0.));
        cx.simulate_mouse_up(
            gpui::point(px(-400.), px(15.)),
            MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        row.read_with(cx, |row, _| assert_eq!(row.tabs, [3, 0, 1, 2, 4]));
    }

    #[test]
    fn a_slide_eases_out_to_its_place() {
        let start = Instant::now();
        let slide = Slide {
            from: -100.,
            to: 0.,
            start,
            time: SLIDE,
        };
        assert_eq!(slide.at(start), -100.);
        // Most of the way at half time, as it eases out.
        let half = slide.at(start + SLIDE / 2);
        assert!((-20.0..-5.).contains(&half), "{half}");
        assert_eq!(slide.at(start + SLIDE), 0.);
        assert!(slide.done(start + SLIDE));
        assert!(!slide.done(start + SLIDE / 2));
    }
}
