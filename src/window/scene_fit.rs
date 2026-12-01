//! Whether a window still fills its scene after the scene's geometry changed.
//!
//! A `UIWindow` made with `initWithWindowScene:` should take its scene's
//! bounds, and its root view controller's view the window's bounds. When the
//! scene grows and the window or that view keeps its old frame, nothing in
//! the drawing view changes size. UIKit then sends no `layoutSubviews`, GPUI
//! keeps drawing at the old size, and the rest of the scene stays black.
//! In TestFlight 0.1.1, an iPad window on an external display that the owner
//! had just widened showed this (yebisu task 87ef7835b9ab449a). [Inferred]
//! The black part was as wide as the window's distance from the screen's
//! left edge, so the window appears to have kept a frame from before the
//! resize.
//!
//! A window or root view can also fill its scene through a transform while
//! its bounds keep an old size. Its `frame` is then the transformed bounding
//! box, which already matches the scene, so a frame-only check sees nothing
//! to do. The drawing view is never laid out at the new size, and UIKit
//! stretches the old drawing over the scene, each axis by its own factor.
//! An iPad window on an external display that the owner resized showed a
//! 743 by 1119 pt drawing stretched 1.84 times wider than tall (yebisu
//! SH1-434). [Inferred: which layer carries the transform is not observed.]
//! So the fit also reads the bounds and the transform, and puts the
//! transform back to identity before it sets a frame.
//!
//! Plain arithmetic in points, with no UIKit types, so host tests can run it
//! (`tests/scene_fit.rs`).

/// A rectangle in points, as UIKit's `CGRect` carries it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The same size at the origin: a frame that fills a parent whose bounds
    /// are `self`.
    fn at_origin(self) -> Self {
        Self::new(0.0, 0.0, self.width, self.height)
    }

    /// Whether this is finite, with a positive width and height.
    pub fn drawable(self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite())
            && self.width > 0.0
            && self.height > 0.0
    }

    /// Whether every edge is within [`TOLERANCE`] of `other`'s.
    fn matches(self, other: Self) -> bool {
        [
            (self.x, other.x),
            (self.y, other.y),
            (self.width, other.width),
            (self.height, other.height),
        ]
        .iter()
        .all(|(a, b)| (a - b).abs() <= TOLERANCE)
    }
}

/// How far a frame may be from the one it should have, in points, before it
/// counts as left behind. UIKit rounds frames to the screen's pixels, which
/// is at most half a point at a scale of 1.
pub const TOLERANCE: f64 = 0.5;

/// How far a transform's scale and shear may be from identity's before it
/// counts as a transform.
const SCALE_TOLERANCE: f64 = 1e-6;

/// A view's affine transform, as UIKit's `CGAffineTransform` carries it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Affine {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// Within [`SCALE_TOLERANCE`] of identity on `a`, `b`, `c` and `d`, and
    /// within [`TOLERANCE`] on `tx` and `ty`. A non-finite value is not.
    fn is_identity(self) -> bool {
        let identity = Self::IDENTITY;
        [
            (self.a, identity.a),
            (self.b, identity.b),
            (self.c, identity.c),
            (self.d, identity.d),
        ]
        .iter()
        .all(|(value, want)| (value - want).abs() <= SCALE_TOLERANCE)
            && [self.tx, self.ty]
                .iter()
                .all(|value| value.abs() <= TOLERANCE)
    }
}

/// Where a window or view is: its frame in its parent, its bounds and its
/// transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub frame: Frame,
    pub bounds: Frame,
    pub transform: Affine,
}

impl Placement {
    /// Whether this fills a parent whose bounds are `target` untransformed:
    /// an identity transform, bounds of `target`'s size and a frame equal to
    /// `target`, each within its tolerance.
    fn fits(self, target: Frame) -> bool {
        self.transform.is_identity()
            && (self.bounds.width - target.width).abs() <= TOLERANCE
            && (self.bounds.height - target.height).abs() <= TOLERANCE
            && self.frame.matches(target)
    }
}

/// What to set so the window fills its scene again; `None` for a frame that
/// already fits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fit {
    /// The window's new frame, in its scene's coordinates.
    pub window: Option<Frame>,
    /// The root view's new frame, in the window's coordinates.
    pub view: Option<Frame>,
    /// Set the window's transform to identity before setting `window`; a
    /// frame set through a non-identity transform is undefined in UIKit.
    pub reset_window_transform: bool,
    /// Set the root view's transform to identity before setting `view`.
    pub reset_view_transform: bool,
}

impl Fit {
    pub fn is_empty(self) -> bool {
        self.window.is_none()
            && self.view.is_none()
            && !self.reset_window_transform
            && !self.reset_view_transform
    }
}

/// What to set after a geometry change. `scene` is the scene's coordinate
/// space bounds, `window` the window's placement in it and `view` the root
/// view's placement in the window. A placement fits only untransformed,
/// with bounds of its target's size and the target's frame; any other gets
/// its target frame, and a transformed one also gets its transform reset. A
/// scene with no drawable size (one being torn down, or a NaN from UIKit)
/// changes nothing, nor does a difference within [`TOLERANCE`].
pub fn fit(scene: Frame, window: Placement, view: Placement) -> Fit {
    if !scene.drawable() {
        return Fit::default();
    }
    let window_target = scene.at_origin();
    let view_target = window_target.at_origin();
    Fit {
        window: (!window.fits(window_target)).then_some(window_target),
        view: (!view.fits(view_target)).then_some(view_target),
        reset_window_transform: !window.transform.is_identity(),
        reset_view_transform: !view.transform.is_identity(),
    }
}

/// Every code [`codes`] returns, sorted. Each must also be in
/// `input_diagnostics::CODES`, the list a consumer allows.
pub const CODES: &[&str] = &[
    // keep-sorted start
    "scene_fit_in_place",
    "scene_fit_interactive",
    "scene_fit_view_refit",
    "scene_fit_view_transformed",
    "scene_fit_window_refit",
    "scene_fit_window_transformed",
    // keep-sorted end
];

/// The static diagnostic codes for one geometry change, each at most once
/// and sorted. `interactive` is whether the scene was being resized
/// interactively. A fit with nothing to set is `scene_fit_in_place`.
pub fn codes(fit: Fit, interactive: bool) -> Vec<&'static str> {
    let mut codes = Vec::new();
    if fit.is_empty() {
        codes.push("scene_fit_in_place");
    }
    if interactive {
        codes.push("scene_fit_interactive");
    }
    if fit.view.is_some() {
        codes.push("scene_fit_view_refit");
    }
    if fit.reset_view_transform {
        codes.push("scene_fit_view_transformed");
    }
    if fit.window.is_some() {
        codes.push("scene_fit_window_refit");
    }
    if fit.reset_window_transform {
        codes.push("scene_fit_window_transformed");
    }
    codes
}
