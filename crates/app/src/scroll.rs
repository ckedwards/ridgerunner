//! Scrolling areas inside others. GPUI scrolls every area under the
//! pointer at once, so without this a box that scrolls inside the
//! transcript scrolls the transcript with it.

use gpui::{App, ScrollEvent, ScrollHandle, Window, px};

/// For `on_scroll` on an area that scrolls inside another: while it
/// has more than it shows, it keeps the wheel, and the area it's in stays
/// where it is. One that fits lets the wheel through.
///
/// A div's own scrolling runs before its `on_scroll`, and an inner
/// area's before the outer's, so stopping the wheel here scrolls this area
/// and no other.
pub fn own_wheel(handle: &ScrollHandle) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + use<> {
    let handle = handle.clone();
    move |_, _, cx| {
        let more = handle.max_offset();
        if more.x > px(0.) || more.y > px(0.) {
            cx.stop_propagation();
        }
    }
}
