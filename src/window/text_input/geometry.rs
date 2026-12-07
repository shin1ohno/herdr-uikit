//! Rectangles between GPUI and UIKit for the IME candidate window, the
//! dictation and caps lock indicators, and the software keyboard's caret
//! avoidance.
//!
//! GPUI's window coordinates and the points of the `GPUIView`, which this view
//! reports as its `textInputView`, share an origin and differ by the window's
//! content scale. The display's scale factor snaps rectangles outward to whole
//! device pixels so UIKit's indicators line up with what GPUI drew.

use gpui::{Bounds, Pixels, Point, px};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};

use crate::window::content_scale::ContentScale;

/// UIKit's caret is two points wide at every content scale; GPUI reports a
/// zero-width range.
const CARET_WIDTH: f64 = 2.0;

/// `bounds` as a UIKit rectangle, snapped outward to the device-pixel grid of
/// a display with `scale_factor` device pixels per point.
pub(super) fn rect(bounds: Bounds<Pixels>, scale_factor: f32, content: ContentScale) -> CGRect {
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let right = left + bounds.size.width.as_f32().max(0.0);
    let bottom = top + bounds.size.height.as_f32().max(0.0);
    let down = |logical| content.snap_down(logical, scale_factor);
    let up = |logical| content.snap_up(logical, scale_factor);
    let (left, top) = (down(left), down(top));
    let (right, bottom) = (up(right), up(bottom));
    CGRect::new(
        CGPoint::new(CGFloat::from(left), CGFloat::from(top)),
        CGSize::new(CGFloat::from(right - left), CGFloat::from(bottom - top)),
    )
}

/// The caret at the start of `bounds`, as wide as UIKit draws one.
pub(super) fn caret(bounds: Bounds<Pixels>, scale_factor: f32, content: ContentScale) -> CGRect {
    let mut caret = bounds;
    caret.size.width = px(content.to_logical(CARET_WIDTH));
    rect(caret, scale_factor, content)
}

/// A point UIKit reports in the `textInputView`, in GPUI window coordinates.
pub(super) fn point(point: CGPoint, content: ContentScale) -> Point<Pixels> {
    gpui::point(
        px(content.to_logical(point.x)),
        px(content.to_logical(point.y)),
    )
}

/// The point at the middle of the line `lines` away from the caret in
/// `caret`, for moving up and down by lines.
pub(super) fn line_point(caret: Bounds<Pixels>, lines: isize) -> Option<Point<Pixels>> {
    let height = caret.size.height.as_f32();
    if height <= 0.0 {
        return None;
    }
    // Line counts from UIKit are small; precision loss past 2^24 lines is moot.
    #[allow(clippy::cast_precision_loss, reason = "line counts are small")]
    let lines = lines as f32;
    let y = caret.origin.y.as_f32() + height * (lines + 0.5);
    Some(gpui::point(caret.origin.x, px(y)))
}
