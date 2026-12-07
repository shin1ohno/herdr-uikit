//! A window's content scale: how large one GPUI pixel is in UIKit points.

use gpui::AnyWindowHandle;
use objc2::MainThreadMarker;

use crate::window::content_scale::ContentScale;

/// Draws everything in `window` `scale` times as large: text, boxes and
/// spacing, at the display's full resolution. Windows open at 1.0, where one
/// GPUI pixel is one UIKit point.
///
/// At `scale`, GPUI sees a window of its size in points divided by `scale`,
/// with a scale factor of the display's times `scale`. Bounds, insets
/// ([`window_control_insets`](crate::window_control_insets) too), pointer and
/// touch positions, scroll distances and the caret all follow, so the app
/// keeps working in one unit, GPUI pixels. That is also the unit of every
/// length the app passes to this crate, font sizes included: the frame, clip
/// and style of the native inline field, the anchor, size and style of the
/// native search panel, and the native edit menu's position. A native field
/// given the font size of a GPUI label matches that label at every scale.
/// System UI keeps its own size: the keyboard and its bars, the edit menu, the
/// pointer, and `gpui::PlatformDisplay`, whose bounds stay in points.
///
/// The change is made on the next main-queue turn, never inside the caller's
/// GPUI update; the last value set before it wins. One layout pass then gives
/// GPUI the new size, scale factor and insets, runs the window's bounds
/// observers, and redraws every view. Setting the value already asked for
/// does nothing, so an app may set it from each render. Present a native field
/// or panel before or after a change, not in the same update: its rectangle
/// would be measured at one scale and shown at the other.
///
/// Returns whether `scale` is accepted. A value that is not finite or not
/// within 1.0 to 3.0 is refused, not clamped, and changes nothing. So is a
/// call off the main thread or for a window in no live scene. A window the
/// system has not given its scene yet is such a window, also in its first
/// render: set the scale from each render, or again until it is accepted.
pub fn set_window_content_scale(window: AnyWindowHandle, scale: f32) -> bool {
    let (Some(mtm), Some(scale)) = (MainThreadMarker::new(), ContentScale::new(scale)) else {
        return false;
    };
    crate::window::set_window_content_scale(window, scale, mtm)
}

/// The content scale `window` is drawn with now, the one its GPUI size and
/// scale factor were computed with. A value just given to
/// [`set_window_content_scale`] shows here once it is in force, which the
/// window's bounds observers hear of. 1.0 for a window in no live scene and
/// off the main thread.
pub fn window_content_scale(window: AnyWindowHandle) -> f32 {
    MainThreadMarker::new()
        .and_then(|mtm| crate::window::window_content_scale(window, mtm))
        .unwrap_or(ContentScale::ONE)
        .get()
}
