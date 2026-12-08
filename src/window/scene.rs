//! The bookkeeping between UIKit's scenes and GPUI's windows (herdr-gpui's
//! docs/ios.md, "Scenes and windows"). UIKit decides when scenes connect and disconnect;
//! GPUI decides when windows open. A connected scene hosts at most one
//! window. A window opened with no idle scene waits for the scene the system
//! was asked for, and closes if the system refuses.
//!
//! The registry lives on the main thread, which every entry point proves with
//! a `MainThreadMarker`. Its borrow is never held while a window attaches or
//! a GPUI callback runs: both can come back here.

use std::{
    cell::RefCell,
    ptr::{self, NonNull},
    rc::{Rc, Weak},
};

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use gpui::{AnyWindowHandle, Edges, Pixels};
use objc2::{MainThreadMarker, Message, rc::Retained};
use objc2_core_foundation::{CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_foundation::NSError;
use objc2_ui_kit::{
    UIApplication, UICoordinateSpace, UISceneSessionActivationRequest, UIScreen, UIView,
    UIWindowScene,
};

use super::{
    content_scale::ContentScale,
    geometry::{Reading, WindowGeometry},
    input_diagnostics,
    lifecycle::diagnose,
    requests::{Answer, RequestId, Requests},
    scene_fit,
    state::Window,
};

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

#[derive(Default)]
struct Registry {
    /// Counts activations, to order windows by how recently they were active.
    activations: u64,
    /// New scenes asked for, each for a window opened before a scene was
    /// free for it.
    requests: Requests<Weak<Window>>,
    scenes: Vec<SceneEntry>,
}

struct SceneEntry {
    active: bool,
    /// Its window closed, or it answered a request whose window had, and the
    /// system was asked to destroy it, so it must not take a new window in
    /// the moment before it disconnects.
    closing: bool,
    last_activation: u64,
    scene: Retained<UIWindowScene>,
    window: Option<Weak<Window>>,
}

impl SceneEntry {
    fn is_idle(&self) -> bool {
        !self.closing
            && self
                .window
                .as_ref()
                .is_none_or(|window| window.strong_count() == 0)
    }

    fn live_window(&self) -> Option<Rc<Window>> {
        self.window.as_ref()?.upgrade()
    }
}

impl Registry {
    fn entry_mut(&mut self, scene: &UIWindowScene) -> Option<&mut SceneEntry> {
        self.scenes
            .iter_mut()
            .find(|entry| ptr::eq(&*entry.scene, scene))
    }
}

/// A scene connected. It hosts the window of the oldest request for a scene,
/// is closed if that window closed meanwhile, or, when nothing asked for it,
/// waits for launch/reopen to open a window, or closes if one already exists.
pub(crate) fn scene_connected(scene: &UIWindowScene, mtm: MainThreadMarker) {
    let has_windows = !window_stack(mtm).is_empty();
    let answer = REGISTRY.with_borrow_mut(|registry| {
        if registry.entry_mut(scene).is_some() {
            tracing::debug!("a window scene reported connecting twice");
            return Answer::Unrequested;
        }
        let answer = match registry.requests.answer() {
            Answer::Window(window) => window.upgrade().map_or(Answer::Unwanted, Answer::Window),
            Answer::Unrequested => Answer::Unrequested.with_existing_windows(has_windows),
            Answer::Unwanted => Answer::Unwanted,
        };
        registry.scenes.push(SceneEntry {
            active: false,
            closing: matches!(answer, Answer::Unwanted),
            last_activation: 0,
            scene: scene.retain(),
            window: match &answer {
                Answer::Window(window) => Some(Rc::downgrade(window)),
                Answer::Unrequested | Answer::Unwanted => None,
            },
        });
        answer
    });
    match answer {
        Answer::Window(window) => window.attach(scene.retain()),
        Answer::Unwanted => destroy_unwanted(scene, mtm),
        Answer::Unrequested => {}
    }
}

/// A scene disconnected, which closes the window it hosted.
pub(crate) fn scene_disconnected(scene: &UIWindowScene, _mtm: MainThreadMarker) {
    let window = REGISTRY.with_borrow_mut(|registry| {
        let index = registry
            .scenes
            .iter()
            .position(|entry| ptr::eq(&*entry.scene, scene))?;
        registry.scenes.remove(index).live_window()
    });
    if let Some(window) = window {
        window.scene_disconnected();
    }
}

/// A scene became active (foreground and focused) or stopped being so.
pub(crate) fn scene_activation_changed(
    scene: &UIWindowScene,
    active: bool,
    _mtm: MainThreadMarker,
) {
    let window = REGISTRY.with_borrow_mut(|registry| {
        registry.activations += 1;
        let activation = registry.activations;
        let entry = registry.entry_mut(scene)?;
        entry.active = active;
        if active {
            entry.last_activation = activation;
        }
        entry.live_window()
    });
    if let Some(window) = window {
        window.set_active(active);
    }
}

/// The scene's effective geometry changed, including its window controls.
pub(crate) fn scene_geometry_changed(scene: &UIWindowScene, mtm: MainThreadMarker) {
    let window = REGISTRY.with_borrow(|registry| {
        registry
            .scenes
            .iter()
            .find(|entry| ptr::eq(&*entry.scene, scene))?
            .live_window()
    });
    if let Some(window) = window {
        fit_to_scene(&window, scene, mtm);
        window.view.setNeedsLayout();
    }
}

/// Puts the window and its drawing view back over the whole scene when a
/// geometry change left either at its old frame, or filling the scene only
/// through a transform over its old bounds (`scene_fit`). Until then, the
/// view's bounds do not change, so it is never laid out at the scene's new
/// size and GPUI keeps drawing the old one, which UIKit then shows stretched
/// or cut off. Records which of these it found as static codes, once per
/// geometry change.
fn fit_to_scene(window: &Window, scene: &UIWindowScene, mtm: MainThreadMarker) {
    let Some(ui_window) = window.state.borrow().ui_window.clone() else {
        return;
    };
    // The geometry UIKit just reported, the one this callback announces.
    let geometry = scene.effectiveGeometry();
    let scene_bounds = geometry.coordinateSpace(mtm).bounds();
    let interactive = geometry.isInteractivelyResizing();
    let window_placement = placement(&ui_window);
    let view_placement = placement(&window.view);
    let fit = scene_fit::fit(frame(scene_bounds), window_placement, view_placement);
    if frame(scene_bounds).drawable() {
        for code in scene_fit::codes(fit, interactive) {
            diagnose(code);
        }
    }
    if fit.is_empty() {
        return;
    }
    tracing::warn!(
        ?scene_bounds,
        ?window_placement,
        ?view_placement,
        interactive,
        "the window kept its bounds through a scene geometry change; fitting it to the scene"
    );
    // A frame set through a non-identity transform is undefined, so the
    // transform goes back to identity first.
    if fit.reset_window_transform {
        ui_window.setTransform(IDENTITY);
    }
    if let Some(target) = fit.window {
        ui_window.setFrame(cg_rect(target));
    }
    if fit.reset_view_transform {
        window.view.setTransform(IDENTITY);
    }
    if let Some(target) = fit.view {
        window.view.setFrame(cg_rect(target));
    }
}

const IDENTITY: CGAffineTransform = CGAffineTransform {
    a: 1.0,
    b: 0.0,
    c: 0.0,
    d: 1.0,
    tx: 0.0,
    ty: 0.0,
};

fn placement(view: &UIView) -> scene_fit::Placement {
    let transform = view.transform();
    scene_fit::Placement {
        frame: frame(view.frame()),
        bounds: frame(view.bounds()),
        transform: scene_fit::Affine {
            a: transform.a,
            b: transform.b,
            c: transform.c,
            d: transform.d,
            tx: transform.tx,
            ty: transform.ty,
        },
    }
}

/// Every scene fit code is one a consumer is told to allow.
const _: () = {
    let mut index = 0;
    while index < scene_fit::CODES.len() {
        assert!(
            is_diagnostic_code(scene_fit::CODES[index]),
            "a scene_fit code is missing from input_diagnostics::CODES"
        );
        index += 1;
    }
};

const fn is_diagnostic_code(code: &str) -> bool {
    let mut index = 0;
    while index < input_diagnostics::CODES.len() {
        if same(input_diagnostics::CODES[index].as_bytes(), code.as_bytes()) {
            return true;
        }
        index += 1;
    }
    false
}

const fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

fn frame(rect: CGRect) -> scene_fit::Frame {
    scene_fit::Frame::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    )
}

fn cg_rect(frame: scene_fit::Frame) -> CGRect {
    CGRect::new(
        CGPoint::new(frame.x, frame.y),
        CGSize::new(frame.width, frame.height),
    )
}

/// The window in the active scene, if any. Side by side, several scenes can
/// be active at once; the one activated last is GPUI's active window.
pub(crate) fn active_window(_mtm: MainThreadMarker) -> Option<AnyWindowHandle> {
    REGISTRY.with_borrow(|registry| {
        registry
            .scenes
            .iter()
            .filter(|entry| entry.active)
            .filter_map(|entry| Some((entry.last_activation, entry.live_window()?)))
            .max_by_key(|(activation, _)| *activation)
            .map(|(_, window)| window.handle)
    })
}

/// The cached window-control insets for a window in a connected scene.
pub(crate) fn window_control_insets(
    handle: AnyWindowHandle,
    _mtm: MainThreadMarker,
) -> Option<Edges<Pixels>> {
    let window = REGISTRY.with_borrow(|registry| {
        registry
            .scenes
            .iter()
            .filter_map(SceneEntry::live_window)
            .find(|window| window.handle == handle)
    })?;
    let state = window.state.borrow();
    (!state.closed).then(|| state.logical_window_controls())
}

/// Asks for `handle`'s content scale (`crate::set_window_content_scale`);
/// false for a window not found or closed.
pub(crate) fn set_window_content_scale(
    handle: AnyWindowHandle,
    scale: ContentScale,
    _mtm: MainThreadMarker,
) -> bool {
    let Some(window) = menu_window(handle) else {
        return false;
    };
    {
        let mut state = window.state.borrow_mut();
        if state.closed {
            return false;
        }
        if state.requested_content_scale == scale {
            return true;
        }
        state.requested_content_scale = scale;
    }
    // Applying it lays out and draws, which GPUI's update cannot be under.
    window.defer(Window::apply_content_scale);
    true
}

/// The content scale in force for a window in a connected scene.
pub(crate) fn window_content_scale(
    handle: AnyWindowHandle,
    _mtm: MainThreadMarker,
) -> Option<ContentScale> {
    let window = menu_window(handle)?;
    let state = window.state.borrow();
    (!state.closed).then_some(state.content_scale)
}

/// What UIKit reports for `handle`'s window now (`crate::window_geometry`);
/// `None` for a window not found, closed or in no scene. Reads only.
pub(crate) fn window_geometry(
    handle: AnyWindowHandle,
    mtm: MainThreadMarker,
) -> Option<WindowGeometry> {
    let window = menu_window(handle)?;
    let (ui_window, scene) = {
        let state = window.state.borrow();
        if state.closed {
            return None;
        }
        (state.ui_window.clone()?, state.scene.clone()?)
    };
    let screen = scene.screen();
    let transform = ui_window.transform();
    Some(
        Reading {
            scene: size(scene.effectiveGeometry().coordinateSpace(mtm).bounds()),
            window: size(ui_window.bounds()),
            window_transform: [transform.a, transform.b, transform.c, transform.d],
            view: size(window.view.bounds()),
            screen: size(screen.bounds()),
            screen_scale: screen.scale(),
            external_screen: !ptr::eq(&*screen, &*main_screen(mtm)),
        }
        .geometry(),
    )
}

#[allow(
    deprecated,
    reason = "UIKit names the device's own screen only through `mainScreen`"
)]
fn main_screen(mtm: MainThreadMarker) -> Retained<UIScreen> {
    UIScreen::mainScreen(mtm)
}

fn size(rect: CGRect) -> (f64, f64) {
    (rect.size.width, rect.size.height)
}

/// Whether a window in a connected scene fills its screen, so its status bar
/// is hidden (`screen_fill`); false for a window not found or closed.
pub(crate) fn window_fills_screen(handle: AnyWindowHandle, _mtm: MainThreadMarker) -> bool {
    let window = REGISTRY.with_borrow(|registry| {
        registry
            .scenes
            .iter()
            .filter_map(SceneEntry::live_window)
            .find(|window| window.handle == handle)
    });
    window
        .is_some_and(|window| !window.state.borrow().closed && window.controller.hides_status_bar())
}

/// Shows `bar` on `handle`'s shortcuts bar (`crate::keyboard_bar`).
pub(crate) fn set_keyboard_bar(
    handle: AnyWindowHandle,
    bar: &crate::keyboard_bar::KeyboardBar,
    _mtm: MainThreadMarker,
) -> bool {
    let Some(window) = menu_window(handle) else {
        return false;
    };
    if window.state.borrow().closed {
        return false;
    }
    window.text_input.set_keyboard_bar(bar);
    true
}

/// Shows `row` in `handle`'s accessory row (`crate::keyboard_bar`).
pub(crate) fn set_keyboard_accessory(
    handle: AnyWindowHandle,
    row: &crate::keyboard_bar::KeyboardAccessory,
    _mtm: MainThreadMarker,
) -> bool {
    let Some(window) = menu_window(handle) else {
        return false;
    };
    if window.state.borrow().closed {
        return false;
    }
    window.text_input.set_keyboard_accessory(row);
    true
}

/// `handle`'s shortcuts bar press queue, `None` for a closed window.
pub(crate) fn keyboard_bar_queue(
    handle: AnyWindowHandle,
    _mtm: MainThreadMarker,
) -> Option<Rc<RefCell<crate::keyboard_bar::PressQueue>>> {
    let window = menu_window(handle)?;
    if window.state.borrow().closed {
        return None;
    }
    Some(window.text_input.keyboard_bar_presses())
}

/// Simulator QA: what `handle`'s keyboard placement was made from.
#[cfg(target_abi = "sim")]
pub(crate) fn keyboard_placement_sample(handle: AnyWindowHandle) -> Option<String> {
    let window = menu_window(handle)?;
    let state = window.state.borrow();
    Some(format!(
        "{:?} notified={:?} guide={:?} {:?} accessory={} inset={}",
        state.keyboard_placement,
        state.keyboard_notified,
        state.keyboard_guide,
        state.keyboard_sample,
        window.text_input.accessory_sample(),
        f32::from(state.insets.ime.bottom),
    ))
}

/// Simulator QA: `handle`'s text input mode language (`text_input_language`).
#[cfg(target_abi = "sim")]
pub(crate) fn text_input_language(handle: AnyWindowHandle) -> Option<String> {
    let window = menu_window(handle)?;
    if window.state.borrow().closed {
        return None;
    }
    window.text_input.input_language()
}

/// Where `handle`'s software keyboard is (`keyboard_placement`).
pub(crate) fn keyboard_placement(
    handle: AnyWindowHandle,
    _mtm: MainThreadMarker,
) -> super::KeyboardPlacement {
    menu_window(handle).map_or(super::KeyboardPlacement::Hidden, |window| {
        let state = window.state.borrow();
        if state.closed {
            super::KeyboardPlacement::Hidden
        } else {
            state.keyboard_placement
        }
    })
}

/// Windows front to back, as best UIKit reports scene order: UIKit has no
/// z-order across scenes, so active scenes come first, then the rest by how
/// recently each was active.
pub(crate) fn window_stack(_mtm: MainThreadMarker) -> Vec<AnyWindowHandle> {
    REGISTRY.with_borrow(|registry| {
        let mut windows: Vec<_> = registry
            .scenes
            .iter()
            .filter_map(|entry| {
                let window = entry.live_window()?;
                Some(((entry.active, entry.last_activation), window.handle))
            })
            .collect();
        windows.sort_by(|(a, _), (b, _)| b.cmp(a));
        windows.into_iter().map(|(_, handle)| handle).collect()
    })
}

/// The windows in connected scenes. The registry is released before the
/// caller touches them, as their views may call back here.
pub(super) fn live_windows(_mtm: MainThreadMarker) -> Vec<Rc<Window>> {
    REGISTRY.with_borrow(|registry| {
        registry
            .scenes
            .iter()
            .filter_map(SceneEntry::live_window)
            .collect()
    })
}

/// Whether a connected scene hosts no window, so a new window can open now.
pub(super) fn has_idle_scene(_mtm: MainThreadMarker) -> bool {
    REGISTRY.with_borrow(|registry| registry.scenes.iter().any(SceneEntry::is_idle))
}

/// Gives `window` a connected scene that hosts no window, the most recently
/// active first, and records it as that scene's window.
pub(super) fn claim_idle_scene(window: &Rc<Window>) -> Option<Retained<UIWindowScene>> {
    REGISTRY.with_borrow_mut(|registry| {
        let entry = registry
            .scenes
            .iter_mut()
            .filter(|entry| entry.is_idle())
            .max_by_key(|entry| (entry.active, entry.last_activation))?;
        entry.window = Some(Rc::downgrade(window));
        Some(entry.scene.clone())
    })
}

/// Asks the system for a new scene for `window`, which attaches when the
/// scene connects. The system activates a scene it creates, so the window
/// takes focus whatever GPUI asked.
pub(super) fn wait_for_scene(window: &Rc<Window>, mtm: MainThreadMarker) {
    let id = REGISTRY.with_borrow_mut(|registry| registry.requests.push(Rc::downgrade(window)));
    let request = UISceneSessionActivationRequest::request();
    UIApplication::sharedApplication(mtm)
        .activateSceneSessionForRequest_errorHandler(&request, Some(&new_scene_refused(id)));
}

/// Forgets a window GPUI closed: no longer waiting, and no longer its
/// scene's. Returns the scene it was in, if that scene is still connected,
/// and marks it closing, as the caller asks the system to destroy it.
pub(super) fn release(window: &Window) -> Option<Retained<UIWindowScene>> {
    REGISTRY.with_borrow_mut(|registry| {
        registry
            .requests
            .forget(|waiting| ptr::eq(waiting.as_ptr(), window));
        let entry = registry.scenes.iter_mut().find(|entry| {
            entry
                .window
                .as_ref()
                .is_some_and(|hosted| ptr::eq(hosted.as_ptr(), window))
        })?;
        entry.window = None;
        entry.closing = true;
        Some(entry.scene.clone())
    })
}

/// The scale of a connected scene's screen, for a window not yet in a scene.
pub(super) fn scale_hint(_mtm: MainThreadMarker) -> Option<f32> {
    let scene = REGISTRY.with_borrow(|registry| {
        let entry = registry
            .scenes
            .iter()
            .max_by_key(|entry| (entry.active, entry.last_activation))?;
        Some(entry.scene.clone())
    })?;
    Some(scene.screen().scale() as f32)
}

/// Brings `scene` to the front.
pub(super) fn activate(scene: &UIWindowScene, mtm: MainThreadMarker) {
    let request = UISceneSessionActivationRequest::requestWithSession(&scene.session());
    UIApplication::sharedApplication(mtm)
        .activateSceneSessionForRequest_errorHandler(&request, Some(&scene_request_failed()));
}

/// Asks the system to close `scene`; it disconnects once it has.
pub(super) fn destroy(scene: &UIWindowScene, mtm: MainThreadMarker) {
    UIApplication::sharedApplication(mtm).requestSceneSessionDestruction_options_errorHandler(
        &scene.session(),
        None,
        Some(&scene_request_failed()),
    );
}

/// Closes a scene that is no longer wanted. The scene is
/// still connecting, so it is asked to go on the next main-queue turn.
pub(super) fn destroy_unwanted(scene: &UIWindowScene, mtm: MainThreadMarker) {
    let scene = MainThreadBound::new(scene.retain(), mtm);
    DispatchQueue::main().exec_async(move || {
        let _raw_destroy_entry = crate::native_operation::raw("scene-destroy");
        if let Some(mtm) = MainThreadMarker::new() {
            destroy(&scene.into_inner(mtm), mtm);
        }
    });
}

/// The system refused request `id`, so its window can never show: it closes,
/// as when a scene disconnects, and GPUI drops it rather than keep a window
/// that never draws or takes input.
fn scene_request_refused(id: RequestId, _mtm: MainThreadMarker) {
    let window = REGISTRY
        .with_borrow_mut(|registry| registry.requests.refuse(id))
        .and_then(|window| window.upgrade());
    if let Some(window) = window {
        window.scene_refused();
    }
}

/// Handles the system refusing request `id` for a new scene. UIKit does not
/// say which thread calls the handler, so the window is reached on the next
/// main-queue turn, which also puts it after GPUI has registered the window's
/// callbacks if UIKit refuses while `IosWindow::open` is still running.
pub(super) fn new_scene_refused(id: RequestId) -> RcBlock<dyn Fn(NonNull<NSError>)> {
    RcBlock::new(move |error: NonNull<NSError>| {
        log_refusal(error);
        DispatchQueue::main().exec_async(move || {
            let _raw_refusal_entry = crate::native_operation::raw("scene-refusal");
            if let Some(mtm) = MainThreadMarker::new() {
                scene_request_refused(id, mtm);
            }
        });
    })
}

/// Logs a request about an existing scene the system refused. A scene whose
/// destruction was refused stays marked closing and takes no new window.
fn scene_request_failed() -> RcBlock<dyn Fn(NonNull<NSError>)> {
    RcBlock::new(log_refusal)
}

fn log_refusal(error: NonNull<NSError>) {
    #[allow(
        unsafe_code,
        reason = "UIKit's error handler passes the error as a raw pointer"
    )]
    // SAFETY: UIKit passes a valid NSError that lives for the call.
    let error = unsafe { error.as_ref() };
    tracing::warn!(
        error = %error.localizedDescription(),
        "the system refused a window scene request"
    );
}

/// Publish consumer edit state for precisely this live window.
pub(crate) fn set_native_edit_availability(
    handle: AnyWindowHandle,
    availability: Option<crate::NativeEditAvailability>,
    mtm: MainThreadMarker,
) -> bool {
    let window = REGISTRY.with_borrow(|registry| {
        registry
            .scenes
            .iter()
            .filter_map(SceneEntry::live_window)
            .find(|window| window.handle == handle)
    });
    let Some(window) = window else {
        return false;
    };
    let mut state = window.state.borrow_mut();
    if state.closed {
        return false;
    }
    if state.native_edit_availability != availability {
        state.native_edit_availability = availability;
        drop(state);
        window.edit_menu.availability(availability.is_some());
        objc2_ui_kit::UIMenuSystem::mainSystem(mtm).setNeedsRevalidate();
    }
    true
}

pub(super) fn menu_window(handle: AnyWindowHandle) -> Option<Rc<Window>> {
    REGISTRY.with_borrow(|registry| {
        registry
            .scenes
            .iter()
            .filter_map(SceneEntry::live_window)
            .find(|window| window.handle == handle)
    })
}

/// Resolve outside observer borrows; never hand ownership to the observer.
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn with_observation_registration<R>(
    handle: AnyWindowHandle,
    f: impl FnOnce(&crate::native_edit_observer::Registration) -> R,
) -> Result<R, crate::native_edit_observer::ObserverError> {
    #[cfg(test)]
    if let Some(input) = super::observation_test_host::find(handle) {
        return Ok(input.with_observation_registration(f));
    }
    let window = observation_window(handle)?;
    Ok(window.text_input.with_observation_registration(f))
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
fn observation_window(
    handle: AnyWindowHandle,
) -> Result<Rc<Window>, crate::native_edit_observer::ObserverError> {
    use crate::native_edit_observer::ObserverError;
    let window = REGISTRY.with(|cell| {
        let registry = cell.try_borrow().map_err(|_| ObserverError::Contention)?;
        registry
            .scenes
            .iter()
            .filter_map(SceneEntry::live_window)
            .find(|window| window.handle == handle)
            .ok_or(ObserverError::ViewUnavailable)
    })?;
    let closed = window
        .state
        .try_borrow()
        .map_err(|_| ObserverError::Contention)?
        .closed;
    if closed {
        return Err(ObserverError::ViewUnavailable);
    }
    Ok(window)
}

/// Synchronous messages through the real Objective-C selector entrypoints.
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn invoke_observation_selector(
    handle: AnyWindowHandle,
    action: crate::native_edit_observer::Action,
    responder: crate::native_edit_observer::ResponderOrigin,
) -> Result<(), crate::native_edit_observer::ObserverError> {
    use crate::native_edit_observer::ResponderOrigin;
    #[cfg(test)]
    if let Some(input) = super::observation_test_host::find(handle) {
        // The test host has a text responder only; `input` stays alive here.
        return match responder {
            ResponderOrigin::Text => send_edit_selector(&input.view(), action),
            ResponderOrigin::Drawing => {
                Err(crate::native_edit_observer::ObserverError::ViewUnavailable)
            }
        };
    }
    let window = observation_window(handle)?;
    let view: Retained<UIView> = match responder {
        ResponderOrigin::Text => window.text_input.view(),
        ResponderOrigin::Drawing => Retained::into_super(window.view.clone()),
    };
    send_edit_selector(&view, action)
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
#[allow(
    unsafe_code,
    reason = "fixed UIKit selectors take a nullable object sender and return void"
)]
fn send_edit_selector(
    view: &UIView,
    action: crate::native_edit_observer::Action,
) -> Result<(), crate::native_edit_observer::ObserverError> {
    use crate::native_edit_observer::{Action, ObserverError};
    let sender: Option<&objc2::runtime::AnyObject> = None;
    // SAFETY: both responders implement these four selectors with this ABI.
    unsafe {
        match action {
            Action::Copy => {
                let (): () = objc2::msg_send![view, copy: sender];
            }
            Action::Cut => {
                let (): () = objc2::msg_send![view, cut: sender];
            }
            Action::Paste => {
                let (): () = objc2::msg_send![view, paste: sender];
            }
            Action::SelectAll => {
                let (): () = objc2::msg_send![view, selectAll: sender];
            }
            Action::Unknown => return Err(ObserverError::InvalidAction),
        }
    }
    Ok(())
}
