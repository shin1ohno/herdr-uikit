//! Windows as UIKit scenes. Each `IosWindow` owns one `UIWindow` in one
//! `UIWindowScene`, a root view controller, and a `GpuiView` (a `UIView`
//! subclass) that hosts the renderer's `CAMetalLayer` and turns touches,
//! pointer hover and scroll, hardware key presses, and `UITextInput` editing
//! into GPUI input.
//!
//! Scenes arrive on the system's schedule, not GPUI's, so this module keeps
//! the bookkeeping between them (herdr-gpui's docs/ios.md, "Scenes and
//! windows"): the platform's scene delegate reports each scene through
//! [`scene_connected`],
//! [`scene_disconnected`], and [`scene_activation_changed`]; `IosWindow::open`
//! takes a connected scene that hosts no window yet, or asks the system for a
//! new one and attaches when it connects. A window whose scene request the
//! system refuses closes, as one whose scene disconnects does.
//!
//! | Module | Responsibility |
//! | --- | --- |
//! | `state` | The shared `Window`, its cached state, and GPUI's callbacks |
//! | `lifecycle` | Building, attaching, activating, focusing, and closing |
//! | `scene`, `requests` | Which scene hosts which window; scene requests to the system |
//! | `view` | The `GpuiView` class and what it forwards |
//! | `layout` | Size, scale, appearance, safe area, window controls, and keyboard insets |
//! | `content_scale`, `convert` | Between UIKit's points and GPUI's pixels |
//! | `frame` | The display link, frames on demand, the keyboard animation |
//! | `touch`, `pointer` | Touches and clicks; hover, scroll, and UIKit pointer shapes |
//! | `input_target`, `text_input`, `text_state` | Keyboard and text input |
//! | `direction` | The app's layout direction on the views UIKit sees |
//! | `platform_window` | `gpui::PlatformWindow` over the above |

mod client_lifetime;
pub(crate) mod content_scale;
mod convert;
mod direction;
pub(crate) mod edit_menu;
mod error;
mod frame;
mod geometry;
pub(crate) mod input_diagnostics;
mod input_target;
mod keyboard;
mod keyboard_accessory;
pub(crate) mod keyboard_bar;
mod keyboard_inset;
mod keyboard_placement;
mod layout;
mod lifecycle;
pub(crate) mod native_inline_field;
pub(crate) mod native_modal;
mod native_retirement_request;
#[cfg(all(test, target_os = "ios", target_abi = "sim", feature = "test-support"))]
mod observation_test_host;
mod platform_window;
mod pointer;
mod requests;
mod retirement;
#[cfg(feature = "test-support")]
pub mod retirement_probe;
mod root_controller;
mod scene;
mod scene_fit;
mod screen_fill;
mod state;
mod text_input;
mod text_state;
mod touch;
mod view;

#[cfg(test)]
mod tests;

use std::rc::Rc;

use gpui::{
    AnyWindowHandle, ForegroundExecutor, WindowKind, WindowParams, popup::PopupNotSupportedError,
};
use objc2::MainThreadMarker;
use objc2_ui_kit::UIApplication;

pub(crate) use self::direction::layout_direction_changed;
pub(crate) use self::error::Error;
pub use self::geometry::WindowGeometry;
pub use self::keyboard_placement::KeyboardPlacement;
pub(crate) use self::native_retirement_request::{
    complete_native_retirement, interrupt_native_retirement, legacy_interrupt_native_retirement,
    native_input_origin, request_native_edit_retirement,
};
pub(crate) use self::pointer::set_cursor_style;
pub(crate) use self::retirement::{retire_text_input_session, text_input_session_state};
pub(crate) use self::scene::{
    active_window, keyboard_bar_queue, keyboard_placement, scene_activation_changed,
    scene_connected, scene_disconnected, scene_geometry_changed, set_keyboard_accessory,
    set_keyboard_bar, set_native_edit_availability, set_window_content_scale, window_content_scale,
    window_control_insets, window_fills_screen, window_geometry, window_stack,
};
#[cfg(target_abi = "sim")]
pub(crate) use self::scene::{keyboard_placement_sample, text_input_language};
pub(crate) use self::state::Window;
#[cfg(target_abi = "sim")]
pub use self::text_input::{InputModeIndicatorState, input_mode_indicator_state};
pub(crate) use self::text_input::{named_key_char, us_shifted};
use crate::renderer;

/// A GPUI window on iPadOS. Dropping it closes the window, and its scene.
pub(crate) struct IosWindow {
    window: Rc<Window>,
}

impl IosWindow {
    pub(crate) fn open(
        handle: AnyWindowHandle,
        params: WindowParams,
        executor: ForegroundExecutor,
        renderer_context: renderer::Context,
        mtm: MainThreadMarker,
    ) -> anyhow::Result<Self> {
        check_kind(&params.kind)?;
        // Without multiple-scene support only the launch scene ever exists.
        if !scene::has_idle_scene(mtm)
            && !UIApplication::sharedApplication(mtm).supportsMultipleScenes()
        {
            return Err(crate::Error::NoScene.into());
        }
        let renderer = renderer::Renderer::new(renderer_context, false)?;
        // From here, dropping `this` tears down whatever was built.
        let this = Self {
            window: Window::new(handle, &params, executor, renderer, mtm),
        };
        this.window.install_display_link()?;
        // A scene is on screen from the moment it exists, so a window opened
        // hidden takes none until GPUI activates it.
        if params.show {
            this.window.place(params.focus);
        }
        Ok(this)
    }
}

/// Refuses the kinds of window iPadOS cannot have. An anchored popup gets
/// GPUI's own error, which tells the caller to draw it inside the window.
fn check_kind(kind: &WindowKind) -> anyhow::Result<()> {
    match kind {
        WindowKind::Normal => Ok(()),
        WindowKind::AnchoredPopup(_) => Err(PopupNotSupportedError.into()),
        WindowKind::PopUp => Err(Error::UnsupportedKind("pop-up").into()),
        WindowKind::Floating => Err(Error::UnsupportedKind("floating").into()),
        WindowKind::Dialog => Err(Error::UnsupportedKind("dialog").into()),
    }
}

impl Drop for IosWindow {
    fn drop(&mut self) {
        self.window.close();
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) use scene::{invoke_observation_selector, with_observation_registration};
