//! Scrolling areas inside others. GPUI scrolls every area under the
//! pointer at once, so without this a box that scrolls inside the
//! transcript scrolls the transcript with it.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, Pixels, ScrollEvent, ScrollHandle, Window, px};

/// The two `on_scroll` listeners that keep the wheel in an area that
/// scrolls up and down inside another: while the area can still move the
/// way the wheel turns, the wheel is its own and the area it's in stays
/// where it is; at its end, or if it fits, the wheel goes on to the area
/// it's in.
///
/// `look` goes on the area's content, the scrolling div's child, whose
/// listener runs first: it sees where the area is before the wheel moves
/// it. `hold` goes on the scrolling div itself, whose own scrolling runs
/// before it, and an inner area's before the outer's: it stops the wheel
/// there if `look` found the area could move.
pub fn own_wheel(handle: &ScrollHandle) -> (Listener, Listener) {
    let keep = Rc::new(Cell::new(false));
    let look = {
        let (handle, keep) = (handle.clone(), keep.clone());
        Box::new(move |event: &ScrollEvent, _: &mut Window, _: &mut App| {
            // Only which way: the area moves by its own line height.
            let way = event.delta.pixel_delta(px(1.)).y;
            keep.set(moves(handle.offset().y, handle.max_offset().y, way));
        }) as Listener
    };
    let hold = Box::new(move |_: &ScrollEvent, _: &mut Window, cx: &mut App| {
        if keep.replace(false) {
            cx.stop_propagation();
        }
    }) as Listener;
    (look, hold)
}

/// A wheel listener, for `on_scroll`.
pub type Listener = Box<dyn Fn(&ScrollEvent, &mut Window, &mut App) + 'static>;

/// Whether an area scrolled to `offset` (0 at the top, `-most` at the
/// bottom) moves by a wheel's `delta` (less than 0 down).
fn moves(offset: Pixels, most: Pixels, delta: Pixels) -> bool {
    let slack = px(0.5);
    if delta < px(0.) {
        offset > -most + slack
    } else if delta > px(0.) {
        offset < -slack
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inner_area_keeps_the_wheel_until_its_end() {
        let (most, down, up) = (px(200.), px(-30.), px(30.));
        // At the top: down is its own, up goes on to the area it's in.
        assert!(moves(px(0.), most, down));
        assert!(!moves(px(0.), most, up));
        // Midway: both ways are its own.
        assert!(moves(px(-100.), most, down));
        assert!(moves(px(-100.), most, up));
        // At the bottom: down goes on, up is its own.
        assert!(!moves(px(-200.), most, down));
        assert!(moves(px(-200.), most, up));
        // One that fits keeps nothing.
        assert!(!moves(px(0.), px(0.), down));
        assert!(!moves(px(0.), px(0.), up));
    }
}
