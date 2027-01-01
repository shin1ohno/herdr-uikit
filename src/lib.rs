//! GPUI's platform for iPadOS, on UIKit.
//!
//! GPUI ships no iOS platform, but `gpui::Application::with_platform` accepts
//! any [`gpui::Platform`], so this crate supplies one and Herdr UI selects it on
//! `target_os = "ios"` in place of `gpui_platform::application()`. The Metal
//! renderer and the Core Text text system are ported from GPUI's macOS crates
//! (`NOTICE.md`); the application lifecycle, windows, displays, and input are
//! UIKit's.
//!
//! UIKit owns the process: [`gpui::Platform::run`] enters `UIApplicationMain`
//! and never returns. Windows are scenes. GPUI's launch callback runs when the
//! first `UIWindowScene` connects, so the first `open_window` has a scene to
//! draw in; later windows ask the system for another scene. Every UIKit call
//! happens on the main thread, which `objc2::MainThreadMarker` proves.
//!
//! Native editing commands synthesize the usual GPUI Command-key events.
//! Consumers can read [`native_edit_action()`] in their synchronous input
//! callback to distinguish [`NativeEditAction::Paste`] (and Copy, Cut, SelectAll)
//! from an otherwise identical physical key. The origin is scoped to key-down
//! and key-up, restores on unwinding, and does not change event handling or the
//! unhandled-paste fallback.
//!
//! The crate is empty on every other target. FFI modules allow `unsafe_code`
//! for themselves only, and every `unsafe` block states its invariants in a
//! `// SAFETY:` comment.
#![cfg(target_os = "ios")]

mod application;
mod background_task;
mod before_input;
mod content_scale;
mod dispatcher;
mod display;
mod display_link;
mod error;
mod gpui_call;
mod key_routing;
mod keyboard_bar;
mod layout_direction;
mod mac_titlebar;
mod menu;
mod native_edit_action;
mod native_edit_availability;
mod native_edit_menu;
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub mod native_edit_observer;
mod native_inline_field;
mod native_operation;
mod native_retirement_request;
mod native_search;
mod platform;
mod renderer;
mod scene_fallback;
mod text_input_retirement;
mod text_system;
mod window;
mod window_controls;
mod window_geometry;

pub use background_task::BackgroundTask;
pub use before_input::run_before_next_input;
pub use content_scale::{set_window_content_scale, window_content_scale};
pub use error::{Error, Result};
pub use keyboard_bar::{
    KeyboardAccessory, KeyboardArrows, KeyboardBar, KeyboardBarItem, KeyboardBarMenuEntry,
    KeyboardBarPresses, KeyboardPlacement, keyboard_bar_presses, keyboard_placement,
    set_keyboard_accessory, set_keyboard_bar,
};
#[cfg(target_abi = "sim")]
pub use keyboard_bar::{keyboard_placement_sample, text_input_language};
pub use layout_direction::{LayoutDirection, layout_direction, set_layout_direction};
pub use mac_titlebar::ios_app_on_mac;
pub use menu::set_menu_subtitles;
pub use native_edit_action::{NativeEditAction, native_edit_action};
pub use native_edit_availability::{NativeEditAvailability, set_native_edit_availability};
pub use native_edit_menu::{
    EDIT_MENU_IDENTIFIER_PREFIX, EDIT_MENU_PROPERTY_KEY, NativeEditMenuStatus, NativeEditMenuToken,
    RevokeReason, dismiss_native_edit_menu, native_edit_menu_status, native_edit_menu_token,
    present_native_edit_menu,
};
pub use native_inline_field::{
    NativeInlineDismissReason, NativeInlineFieldError, NativeInlineFieldEvent,
    NativeInlineFieldEvents, NativeInlineFieldHandle, NativeInlineFieldIdentifiers,
    NativeInlineFieldRequest, NativeInlineFieldStyle, present_native_inline_field,
};
#[cfg(all(target_abi = "sim", feature = "test-support"))]
pub use native_inline_field::{
    NativeInlineFieldState, native_inline_field_press, native_inline_field_state,
};
pub use native_retirement_request::{
    NativeHardwareHold, NativeInputOrigin, NativeRetirementCancellation,
    NativeRetirementInterruption, NativeRetirementOutcome, NativeRetirementRequest,
    NativeRetirementRequestError, NativeRetirementRequestStatus, PrepareDecision,
    PreparedNativeRetirement, RequestKey, native_hardware_hold, native_input_origin,
    request_native_edit_retirement,
};
pub use native_search::{
    NativeSearchDismissReason, NativeSearchEmpty, NativeSearchError, NativeSearchEvent,
    NativeSearchEvents, NativeSearchFailure, NativeSearchHandle, NativeSearchItem,
    NativeSearchPresentation, NativeSearchRequest, NativeSearchResults, NativeSearchSection,
    NativeSearchStyle, RestoredResponder, native_modal_active, present_native_search,
};
#[cfg(all(target_abi = "sim", feature = "test-support"))]
pub use native_search::{NativeSearchState, native_search_state};
pub use platform::IosPlatform;
#[cfg(feature = "test-support")]
pub use platform::notifications::NotificationResponseFixture;
pub use platform::notifications::{
    Authorization, NotificationError, NotificationResult, notification_authorization,
    post_notification, post_notification_when, remove_notifications,
    request_notification_authorization,
};
pub use text_input_retirement::{
    RetiredTextInputSession, TextInputRetirement, TextInputRetirementError,
    TextInputRetirementStatus, TextInputSessionState, retire_text_input_session,
    text_input_session_state,
};
pub use window::WindowGeometry;
/// The tracing target and static codes of the input diagnostics: which view
/// is first responder and why, keyboard dismissal transitions, GPUI text
/// focus, and printable presses the drawing view recovered or dropped. Each
/// event carries one `code` field, always one of `DIAGNOSTIC_CODES`.
pub use window::input_diagnostics::{CODES as DIAGNOSTIC_CODES, TARGET as DIAGNOSTIC_TARGET};
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub use window::retirement_probe;
pub use window_controls::{
    traffic_lights_over_content, window_control_insets, window_fills_screen,
};
pub use window_geometry::window_geometry;

/// The GPUI application on iPadOS, the counterpart of
/// `gpui_platform::application()` on desktop targets.
pub fn application() -> gpui::Application {
    gpui::Application::with_platform(std::rc::Rc::new(IosPlatform::new()))
}

/// Simulator contract runner: called from a harness-free main-thread test binary.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn test_native_edit_menu_contract() {
    window::edit_menu::tests::run();
}

/// Simulator contract runner for the shortcuts bar's UIKit objects.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn test_keyboard_bar_contract() {
    window::keyboard_bar::contract::run();
}

/// Simulator contract runner for the inline field's UIKit objects.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn test_native_inline_field_contract() {
    window::native_inline_field::tests::run();
}

#[cfg(target_abi = "sim")]
pub use native_edit_menu::{
    NativeEditMenuSwitchObservation, take_native_edit_menu_switch_observations,
};
#[cfg(target_abi = "sim")]
pub use window::{InputModeIndicatorState, input_mode_indicator_state};
