//! What one window's UIKit callbacks and GPUI's calls share.
//!
//! `IosWindow` owns the only strong `Rc<Window>`. The view's ivars, the
//! display link's callback, the input target, and the scene registry hold
//! `Weak`s, so callbacks UIKit delivers after GPUI closed the window find
//! nothing and do nothing.
//!
//! GPUI's callbacks call back into `PlatformWindow`, and some UIKit calls
//! (layout, first responder changes, `makeKeyAndVisible`) call back into the
//! view synchronously. So no `RefCell` here is borrowed across a callback or
//! such a UIKit call: callers copy what they need out of a short borrow.

pub(super) mod press_ledger;

use std::cell::{Cell, RefCell};

use gpui::{
    AnyWindowHandle, Bounds, Capslock, CursorStyle, DispatchEventResult, Edges, ForegroundExecutor,
    Modifiers, MouseButton, Pixels, PlatformInput, PlatformInputHandler, Point,
    RequestFrameOptions, Size, WindowAppearance, WindowBackgroundAppearance, WindowControlArea,
    WindowInsets, WindowVisibility,
};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_foundation::NSSet;
use objc2_quartz_core::CALayer;
use objc2_ui_kit::{UIPress, UIWindow, UIWindowScene};

use super::{
    content_scale::ContentScale,
    convert,
    frame::InsetAnimation,
    keyboard::Keyboard,
    pointer::Pointer,
    text_input::TextInputView,
    text_state::TextState,
    touch::{TouchIds, TouchKey},
    view::GpuiView,
};
use crate::{display_link::DisplayLink, renderer::Renderer};

pub(crate) struct Window {
    pub(super) callbacks: Callbacks,
    /// The root view controller; it hides the status bar while the window
    /// fills its screen (`root_controller`).
    pub(super) controller: Retained<super::root_controller::RootController>,
    /// `None` only until `open` installs it, and again after close.
    pub(super) display_link: RefCell<Option<DisplayLink>>,
    pub(super) executor: ForegroundExecutor,
    pub(super) handle: AnyWindowHandle,
    /// The renderer's `CAMetalLayer`, retained so its frame and scale can
    /// follow the view's.
    pub(super) metal_layer: Option<Retained<CALayer>>,
    pub(super) mtm: MainThreadMarker,
    pub(super) pointer: Pointer,
    pub(super) edit_menu: super::edit_menu::EditMenu,
    pub(super) renderer: RefCell<Renderer>,
    pub(super) state: RefCell<State>,
    pub(super) text_input: TextInputView,
    pub(super) view: Retained<GpuiView>,
    /// The native modal session (search panel or inline field) this window
    /// presents, if any.
    pub(super) native_search: RefCell<Option<super::native_modal::Session>>,
}

/// Geometry is in UIKit points, also where a field has GPUI's `Pixels` type.
/// GPUI and the app read it through the `logical_*` methods and
/// `gpui_scale_factor`, which apply `content_scale`.
pub(super) struct State {
    pub(super) native_request_serial: u64,
    pub(super) native_request_pending: Option<u64>,
    /// Diagnostic only: a hardware press, repeat or keyboard shortcut reached
    /// this Window at some point. Retirement requests read `press_ledger`.
    pub(super) native_hardware_observed: bool,
    /// The presses seen begin and not yet end (`press_ledger`).
    pub(super) press_ledger: press_ledger::PressLedger<Retained<UIPress>>,
    /// The native modal gate (`native_modal`), shut while a native search
    /// session is presenting, up, closing or restoring.
    pub(super) native_modal: super::native_modal::Gate,
    /// GPUI's keyboard requests while the gate holds the responder.
    pub(super) modal_intent: super::native_modal::Intent,
    /// Keys kept from GPUI until released (`native_modal::fence`).
    pub(super) press_fence: super::native_modal::Fence,
    pub(super) appearance: WindowAppearance,
    pub(super) background_appearance: WindowBackgroundAppearance,
    /// The window's frame in its scene, in points; the size is the content
    /// size, as the drawing view fills the window.
    pub(super) bounds: Bounds<Pixels>,
    pub(super) capslock: Capslock,
    /// GPUI dropped the window; nothing may draw or dispatch any more.
    pub(super) closed: bool,
    /// The points in one GPUI pixel, in force (`Window::apply_content_scale`).
    pub(super) content_scale: ContentScale,
    /// `content_scale` changed and GPUI has not been told; the next layout
    /// reports it.
    pub(super) content_rescaled: bool,
    /// What the app last asked `content_scale` to be.
    pub(super) requested_content_scale: ContentScale,
    pub(super) cursor_style: CursorStyle,
    /// The next frame must bypass GPUI's view cache: the drawable was
    /// resized, rescaled, or may have been discarded in the background.
    pub(super) force_render: bool,
    /// GPUI asked for a frame since the last one ran.
    pub(super) frame_requested: bool,
    /// Hovering ended, and the pointer is taken to have left unless a click
    /// begins first (`pointer`).
    pub(super) hover_ending: bool,
    pub(super) hovered: bool,
    pub(super) input_handler: Option<PlatformInputHandler>,
    /// What the diagnostic codes last said (`input_diagnostics`).
    pub(super) input_diagnostics: super::input_diagnostics::Dedup,
    pub(super) insets: WindowInsets,
    pub(super) is_active: bool,
    pub(super) keyboard: Keyboard,
    pub(super) keyboard_animation: Option<InsetAnimation>,
    /// Where the software keyboard's last relevant frame notification put it
    /// (`keyboard_placement`); a floating keyboard has no bottom inset.
    pub(super) keyboard_placement: super::KeyboardPlacement,
    /// What the last relevant frame notification alone said, and where the
    /// drawing view's keyboard guide (which follows undocked keyboards) put
    /// the keyboard at the last layout; combined into `keyboard_placement`.
    pub(super) keyboard_notified: super::KeyboardPlacement,
    pub(super) keyboard_guide: super::KeyboardPlacement,
    /// The accessory row sat alone on the screen's bottom edge at the last
    /// layout (`keyboard_inset::row_alone_at_bottom`): no docked keyboard.
    pub(super) keyboard_row_at_bottom: bool,
    /// What the placement was made from, for Simulator QA
    /// (`keyboard_placement_sample`).
    pub(super) keyboard_sample: KeyboardSample,
    /// The focused element's text state after the last frame, or `None`
    /// while no element takes text (`frame`, `text_state`).
    pub(super) last_text_state: Option<TextState>,
    pub(super) modifiers: Modifiers,
    pub(super) mouse_position: Point<Pixels>,
    /// The window is in a scene or waiting for one. Only a window opened
    /// hidden is not, until GPUI activates it.
    pub(super) placed: bool,
    /// The indirect pointer button held down, if any.
    pub(super) pressed_button: Option<MouseButton>,
    /// The display's device pixels per point; GPUI's scale factor is
    /// `gpui_scale_factor`.
    pub(super) scale_factor: f32,
    pub(super) scene: Option<Retained<UIWindowScene>>,
    /// The trackpad gesture and its coast after the fingers lift (`pointer`).
    pub(super) scroll_momentum: super::pointer::momentum::Gesture,
    /// GPUI's focused element takes text input.
    pub(super) text_input_focused: bool,
    pub(super) native_edit_availability: Option<crate::NativeEditAvailability>,
    pub(super) title: String,
    pub(super) touches: TouchIds<TouchKey>,
    pub(super) ui_window: Option<Retained<UIWindow>>,
    pub(super) visibility: WindowVisibility,
    pub(super) window_controls: Edges<Pixels>,
}

/// The inputs of `keyboard_placement`: frame notifications seen and taken
/// as this window's, the last end frame, the keyboard guide's frame and the
/// accessory row's (all in screen points).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct KeyboardSample {
    pub(crate) notifications: u32,
    pub(crate) relevant: u32,
    pub(crate) end: (f64, f64, f64, f64),
    pub(crate) guide: (f64, f64, f64, f64),
    /// The accessory row's frame at the last layout that found it shown.
    pub(crate) accessory: (f64, f64, f64, f64),
}

impl State {
    pub(super) fn new(bounds: Bounds<Pixels>, scale_factor: f32, title: String) -> Self {
        Self {
            native_request_serial: 0,
            native_request_pending: None,
            native_hardware_observed: false,
            press_ledger: press_ledger::PressLedger::default(),
            native_modal: super::native_modal::Gate::default(),
            modal_intent: super::native_modal::Intent::default(),
            press_fence: super::native_modal::Fence::default(),
            appearance: WindowAppearance::default(),
            background_appearance: WindowBackgroundAppearance::Opaque,
            bounds,
            capslock: Capslock::default(),
            closed: false,
            content_scale: ContentScale::ONE,
            content_rescaled: false,
            requested_content_scale: ContentScale::ONE,
            cursor_style: CursorStyle::default(),
            force_render: true,
            frame_requested: false,
            hover_ending: false,
            hovered: false,
            input_handler: None,
            input_diagnostics: Default::default(),
            insets: WindowInsets::default(),
            is_active: false,
            keyboard: Keyboard::default(),
            keyboard_animation: None,
            keyboard_placement: super::KeyboardPlacement::Hidden,
            keyboard_notified: super::KeyboardPlacement::Hidden,
            keyboard_guide: super::KeyboardPlacement::Hidden,
            keyboard_row_at_bottom: false,
            keyboard_sample: KeyboardSample::default(),
            last_text_state: None,
            modifiers: Modifiers::default(),
            mouse_position: Point::default(),
            placed: false,
            pressed_button: None,
            scale_factor,
            scene: None,
            scroll_momentum: Default::default(),
            text_input_focused: false,
            native_edit_availability: None,
            title,
            touches: TouchIds::default(),
            ui_window: None,
            visibility: WindowVisibility::Hidden,
            window_controls: Edges::default(),
        }
    }

    /// Whether a frame drawn now would be shown. Metal work submitted while
    /// the scene is in the background is refused, so drawing stops there.
    pub(super) fn can_draw(&self) -> bool {
        !self.closed && self.ui_window.is_some() && self.visibility.is_visible()
    }

    pub(super) fn logical_bounds(&self) -> Bounds<Pixels> {
        convert::logical_bounds(self.bounds, self.content_scale)
    }

    pub(super) fn logical_insets(&self) -> WindowInsets {
        convert::logical_insets(&self.insets, self.content_scale)
    }

    pub(super) fn logical_mouse_position(&self) -> Point<Pixels> {
        convert::logical_point(self.mouse_position, self.content_scale)
    }

    pub(super) fn logical_window_controls(&self) -> Edges<Pixels> {
        convert::logical_edges(&self.window_controls, self.content_scale)
    }

    /// Device pixels per GPUI pixel.
    pub(super) fn gpui_scale_factor(&self) -> f32 {
        self.content_scale.scale_factor(self.scale_factor)
    }
}

impl Window {
    /// The one adapter from a press selector's `NSSet<UIPress>` to the ledger.
    /// The keys are read before the state is borrowed. Its body is fixed by
    /// `entry_guard_tests::press_adapter_bodies_are_fixed`.
    pub(super) fn record_presses(&self, phase: press_ledger::PressPhase, presses: &NSSet<UIPress>) {
        let facts: Vec<_> = presses
            .iter()
            .map(|press| {
                press_ledger::PressFact::new(
                    press.key(self.mtm).map(|key| key.keyCode().0),
                    Retained::as_ptr(&press).addr(),
                    press,
                )
            })
            .collect();
        press_ledger::apply(
            &mut self.state.borrow_mut().press_ledger,
            phase,
            facts,
            std::time::Instant::now(),
        );
    }
}

type Slot<F> = RefCell<Option<Box<F>>>;

/// GPUI's callbacks for one window. Each is taken out of its slot while it
/// runs, so a callback that re-enters the window cannot alias itself.
#[derive(Default)]
pub(super) struct Callbacks {
    pub(super) display_id: Cell<Option<gpui::DisplayId>>,
    pub(super) display_changed: Slot<dyn FnMut()>,
    pub(super) active_status: Slot<dyn FnMut(bool)>,
    pub(super) appearance_changed: Slot<dyn FnMut()>,
    pub(super) close: Slot<dyn FnOnce()>,
    pub(super) hit_test_window_control: Slot<dyn FnMut() -> Option<WindowControlArea>>,
    pub(super) hover_status: Slot<dyn FnMut(bool)>,
    pub(super) input: Slot<dyn FnMut(PlatformInput) -> DispatchEventResult>,
    pub(super) insets_changed: Slot<dyn FnMut(WindowInsets)>,
    pub(super) moved: Slot<dyn FnMut()>,
    pub(super) request_frame: Slot<dyn FnMut(RequestFrameOptions)>,
    pub(super) resize: Slot<dyn FnMut(Size<Pixels>, f32)>,
    pub(super) should_close: Slot<dyn FnMut() -> bool>,
    pub(super) visibility: Slot<dyn FnMut(WindowVisibility)>,
}

/// Runs the callback in `slot`, if GPUI registered one, with no borrow held.
/// A callback GPUI registered while this one ran replaces it.
pub(super) fn call<F: ?Sized, R>(slot: &Slot<F>, f: impl FnOnce(&mut F) -> R) -> Option<R> {
    let _loan = crate::native_operation::loan();
    let mut callback = slot.borrow_mut().take()?;
    let _in_gpui = crate::gpui_call::InGpui::enter();
    let result = f(&mut callback);
    slot.borrow_mut().get_or_insert(callback);
    Some(result)
}

/// Stores `callback` in `slot`, replacing any earlier one.
pub(super) fn register<F: ?Sized>(slot: &Slot<F>, callback: Box<F>) {
    *slot.borrow_mut() = Some(callback);
}
