//! A window's content scale: how many UIKit points one GPUI pixel covers.
//!
//! UIKit measures a window in points, and a display has a fixed number of
//! device pixels to a point. GPUI measures it in logical pixels. At content
//! scale `s` a GPUI pixel is `s` points, so GPUI lays out a window `1 / s` as
//! large and draws it with `s` times the display's scale factor: everything it
//! draws grows by `s`, rasterized at the display's own resolution.
//!
//! The crate's own state is in points; values are converted here as they
//! cross to or from GPUI. The text caret and the inline field's label stay in
//! GPUI pixels, as reported, and are converted on use, so they follow a change.
//! At `ContentScale::ONE` every conversion returns its argument unchanged.
//!
//! std only, so host tests include this file by path
//! (`tests/content_scale.rs`).

/// Points per GPUI pixel, finite and within `MIN..=MAX`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ContentScale(f32);

impl ContentScale {
    pub(crate) const ONE: Self = Self(1.0);
    pub(crate) const MIN: f32 = 1.0;
    pub(crate) const MAX: f32 = 3.0;

    /// `None` for a value that is not finite or not within `MIN..=MAX`.
    pub(crate) fn new(scale: f32) -> Option<Self> {
        (Self::MIN..=Self::MAX)
            .contains(&scale)
            .then_some(Self(scale))
    }

    pub(crate) fn get(self) -> f32 {
        self.0
    }

    /// A length or coordinate in UIKit points, in GPUI pixels.
    pub(crate) fn to_logical(self, points: f64) -> f32 {
        // GPUI's geometry is f32.
        (points / f64::from(self.0)) as f32
    }

    /// A length or coordinate in GPUI pixels, in UIKit points.
    pub(crate) fn to_points(self, logical: f32) -> f64 {
        f64::from(logical) * f64::from(self.0)
    }

    /// Device pixels per GPUI pixel on a display with `display` device pixels
    /// per point.
    pub(crate) fn scale_factor(self, display: f32) -> f32 {
        display * self.0
    }

    /// The last device pixel edge at or before `logical`, in points.
    pub(crate) fn snap_down(self, logical: f32, display: f32) -> f32 {
        self.snap(logical, display, f32::floor)
    }

    /// The first device pixel edge at or after `logical`, in points.
    pub(crate) fn snap_up(self, logical: f32, display: f32) -> f32 {
        self.snap(logical, display, f32::ceil)
    }

    /// Rounds on the grid GPUI draws on (its own scale factor), then divides
    /// by the display's scale alone to give points. Without a usable display
    /// scale there is no grid to snap to.
    fn snap(self, logical: f32, display: f32, round: fn(f32) -> f32) -> f32 {
        if display.is_finite() && display > 0.0 {
            round(logical * self.scale_factor(display)) / display
        } else {
            logical * self.0
        }
    }
}
