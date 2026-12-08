//! What UIKit reports for a window's size, read at the call.

use gpui::AnyWindowHandle;
use objc2::MainThreadMarker;

use crate::window::WindowGeometry;

/// The sizes UIKit holds for `window` now, in points: scene, window, drawing
/// view and screen, the window's transform scale, and whether the screen is
/// an external one. Nothing is cached and nothing is set. `None` off the main
/// thread and for a window in no live scene.
pub fn window_geometry(window: AnyWindowHandle) -> Option<WindowGeometry> {
    crate::window::window_geometry(window, MainThreadMarker::new()?)
}
