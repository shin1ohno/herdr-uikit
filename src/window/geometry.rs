//! A window's geometry as UIKit reports it, and the conversion from UIKit's
//! rectangles and transform to the numbers of [`WindowGeometry`].
//!
//! Plain arithmetic in points, with no UIKit types, so host tests can run it
//! (`tests/window_geometry.rs`).

/// What UIKit reports for a window at the time of the call, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowGeometry {
    /// Width and height of the scene's effective geometry.
    pub scene: (f64, f64),
    /// Width and height of the UIWindow's bounds.
    pub window: (f64, f64),
    /// Horizontal and vertical scale of the UIWindow's transform; 1 and 1
    /// without one.
    pub window_scale: (f64, f64),
    /// Width and height of the drawing view's bounds.
    pub view: (f64, f64),
    /// Width and height of the bounds of the scene's screen.
    pub screen: (f64, f64),
    /// Pixels per point of that screen.
    pub screen_scale: f64,
    /// Whether that screen is not the device's main screen.
    pub external_screen: bool,
}

/// The values UIKit holds, as read: sizes of rectangles, the window's
/// transform as `CGAffineTransform`'s `a`, `b`, `c` and `d`, and the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub scene: (f64, f64),
    pub window: (f64, f64),
    pub window_transform: [f64; 4],
    pub view: (f64, f64),
    pub screen: (f64, f64),
    pub screen_scale: f64,
    pub external_screen: bool,
}

impl Reading {
    /// The contract's numbers. A transform's horizontal scale is the length
    /// of its first column `(a, b)` and the vertical one the length of its
    /// second `(c, d)`, so a rotation does not count as a scale.
    pub fn geometry(self) -> WindowGeometry {
        let [a, b, c, d] = self.window_transform;
        WindowGeometry {
            scene: self.scene,
            window: self.window,
            window_scale: (a.hypot(b), c.hypot(d)),
            view: self.view,
            screen: self.screen,
            screen_scale: self.screen_scale,
            external_screen: self.external_screen,
        }
    }
}
