//! Hardware key presses: `pressesBegan:withEvent:` and friends become GPUI
//! `KeyDown`, `KeyUp`, and `ModifiersChanged`.
//!
//! A key GPUI handles stops here. A key it declines goes on to `super`, where
//! UIKit's text system types it (calling `insertText:` or the IME) and
//! repeats it while held. UIKit sends one `pressesBegan:` per press and never
//! repeats keys GPUI kept, so those repeat on a timer here. While an IME is
//! composing, keys go to UIKit first, as on macOS, so return and the arrows
//! commit and navigate the composition instead of reaching key bindings.
//!
//! On a Mac a press would overtake text typed before it, so it waits its turn
//! there and UIKit never gets it (`key_queue`).

#![allow(
    unsafe_code,
    reason = "forwarding unhandled presses to UIResponder's implementation"
)]

use gpui::{
    Capslock, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, ModifiersChangedEvent, PlatformInput,
};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, msg_send, sel};
use objc2_foundation::NSSet;
use objc2_ui_kit::{UIKey, UIPress, UIPressesEvent};
use smallvec::SmallVec;

use super::control_keys;
use super::key_queue::Waiting;
use super::keymap::{self, HeldModifiers, KeyEvent};
use super::view_class::GPUITextInputView;
use crate::menu::{self, EventSource, Route, Shortcut, Trigger};
use crate::native_edit_action::NativeEditActionGuard;
use crate::platform::application;
use crate::window::state::press_ledger::KeyWitness;

/// Seconds before a held key starts repeating, and between repeats, close to
/// iPadOS's defaults for hardware keyboards (which apps cannot read).
const REPEAT_DELAY: f64 = 0.5;
const REPEAT_INTERVAL: f64 = 0.033;

#[derive(Debug)]
struct Press {
    usage: isize,
    route: Route,
    key: String,
    /// The serial of the key event that delivered the press, 0 when none
    /// was being delivered.
    event: u64,
    /// The press waited its turn, so UIKit saw neither it nor its release.
    waited: bool,
}

#[derive(Debug)]
struct Repeat {
    usage: isize,
    keystroke: Keystroke,
}

/// Keys in flight between press and release.
#[derive(Debug, Default)]
pub(super) struct KeyState {
    held: HeldModifiers,
    capslock: bool,
    /// The modifiers and caps lock GPUI was last told about.
    reported: (Modifiers, bool),
    presses: SmallVec<[Press; 4]>,
    repeat: Option<Repeat>,
    /// The keystroke a menu key command last handed to GPUI, until a key is
    /// released or the modifiers change, so UIKit repeating the command
    /// reaches GPUI as a held key.
    menu_press: Option<Keystroke>,
}

impl KeyState {
    /// Whether a held key named `key` went to UIKit, so the text UIKit types
    /// for it is not dispatched to GPUI a second time.
    pub(super) fn is_forwarded(&self, key: &str) -> bool {
        self.presses
            .iter()
            .any(|press| press.route == Route::Forwarded && press.key == key)
    }

    /// The route of a press of `key` that the key event being delivered
    /// brought, so a key command for that same press is not offered to GPUI
    /// again. A press from an earlier key event is a different press of the
    /// key, or one whose release was lost, so it does not count. With no
    /// event being delivered any press still held counts.
    fn prior(&self, key: &str, source: EventSource) -> Option<Route> {
        let current = match source {
            EventSource::Keys { serial, .. } => Some(serial),
            EventSource::Unknown => None,
            EventSource::Other => return None,
        };
        self.presses
            .iter()
            .find(|press| press.key == key && current.is_none_or(|serial| press.event == serial))
            .map(|press| press.route)
    }

    pub(super) fn stop_repeat(&mut self) {
        self.repeat = None;
    }

    /// The second witness for retirement requests: what this state says is
    /// held. Its body is fixed by `entry_guard_tests::key_state_witness_maps_every_field`.
    pub(super) fn witness(&self) -> KeyWitness {
        KeyWitness {
            presses: self.presses.len(),
            repeat: self.repeat.is_some(),
            menu_press: self.menu_press.is_some(),
            modifiers: self.held != HeldModifiers::default(),
        }
    }

    fn began(&mut self, usage: isize, route: Route, key: String, event: u64) {
        self.record(Press {
            usage,
            route,
            key,
            event,
            waited: false,
        });
    }

    fn record(&mut self, press: Press) {
        self.presses.retain(|held| held.usage != press.usage);
        self.presses.push(press);
    }

    /// Whether UIKit gets the release of `usage`: it saw the press begin, or
    /// may have, when the press began before this view was first responder.
    fn release_is_uikits(&self, usage: isize) -> bool {
        self.presses
            .iter()
            .find(|press| press.usage == usage)
            .is_none_or(|press| press.route == Route::Forwarded && !press.waited)
    }

    fn repeats(&self, usage: isize) -> bool {
        self.repeat
            .as_ref()
            .is_some_and(|repeat| repeat.usage == usage)
    }

    /// The key to repeat, and whether GPUI declined its press. Two keys can
    /// share a name (return and the keypad's enter), so this goes by usage.
    fn repeating(&self) -> Option<(Keystroke, bool)> {
        let Repeat { usage, keystroke } = self.repeat.as_ref()?;
        let declined = self
            .presses
            .iter()
            .any(|press| press.usage == *usage && press.route == Route::Forwarded);
        Some((keystroke.clone(), declined))
    }

    fn ended(&mut self, usage: isize) {
        self.presses.retain(|press| press.usage != usage);
    }

    /// The modifier state to report, if it differs from the last report.
    fn modifiers_change(&mut self) -> Option<ModifiersChangedEvent> {
        let current = (self.held.modifiers(), self.capslock);
        if current == self.reported {
            return None;
        }
        self.reported = current;
        Some(ModifiersChangedEvent {
            modifiers: current.0,
            capslock: Capslock { on: current.1 },
        })
    }
}

/// A press's key as owned strings, since `UIKey` hands out fresh `NSString`s.
pub(super) struct KeyFacts {
    pub(super) usage: isize,
    keystroke: Option<Keystroke>,
    modifier_bit: Option<u8>,
    capslock_key: bool,
    flags: objc2_ui_kit::UIKeyModifierFlags,
}

impl KeyFacts {
    fn new(key: &UIKey) -> Self {
        let usage = key.keyCode();
        let characters = key.characters().to_string();
        let unmodified = key.charactersIgnoringModifiers().to_string();
        let flags = key.modifierFlags();
        Self {
            usage: usage.0,
            keystroke: keymap::keystroke(&KeyEvent {
                usage,
                characters: &characters,
                unmodified: &unmodified,
                flags,
            }),
            modifier_bit: keymap::modifier_bit(usage),
            capslock_key: keymap::is_capslock(usage),
            flags,
        }
    }

    fn is_modifier(&self) -> bool {
        self.modifier_bit.is_some() || self.capslock_key
    }
}

impl GPUITextInputView {
    /// See `TextInputView::release_held_for_modal`.
    pub(super) fn release_held_for_modal(&self) -> Vec<isize> {
        let presses = {
            let mut keys = self.ivars().keys.borrow_mut();
            keys.stop_repeat();
            keys.menu_press = None;
            std::mem::take(&mut keys.presses)
        };
        self.cancel_repeat_timer();
        for press in &presses {
            if press.route == Route::Gpui {
                let keystroke = Keystroke {
                    key: press.key.clone(),
                    ..Keystroke::default()
                };
                dispatch_key_up(keystroke, |input| self.send(input));
            }
        }
        let mut held: Vec<_> = presses.iter().map(|press| press.usage).collect();
        // Waiting presses never reach GPUI. A key whose release waits is up
        // already, so no release will end its fence.
        let waiting = self.ivars().waiting.borrow_mut().take();
        for entry in waiting {
            match entry {
                Waiting::Down { facts, .. } => held.push(facts.usage),
                Waiting::Up { facts, .. } => held.retain(|usage| *usage != facts.usage),
                Waiting::Modifier { facts, pressed } => self.modifier_changed(&facts, pressed),
            }
        }
        held
    }

    /// The key state's witness for `hardware_held`.
    pub(in crate::window) fn key_witness(&self) -> KeyWitness {
        self.ivars().keys.borrow().witness()
    }

    pub(super) fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
        if !self.ivars().target.client.live() {
            return;
        }
        let mtm = self.mtm();
        for press in presses.iter() {
            let Some(key) = press.key(mtm) else {
                self.forward(&press, event, Phase::Began);
                continue;
            };
            let facts = KeyFacts::new(&key);
            if facts.is_modifier() {
                self.modifier_in_turn(facts, true);
                // UIKit tracks modifiers for its own shortcuts and the
                // command-key overlay.
                self.forward(&press, event, Phase::Began);
                continue;
            }
            // A key fenced by the native modal gate (held across it, or
            // begun while it was shut) reaches neither GPUI nor UIKit.
            if self.ivars().target.modal_fences(facts.usage, false) {
                continue;
            }
            if self.must_wait(&facts) {
                self.wait_in_line(Waiting::Down {
                    facts,
                    event: event_serial(),
                });
                continue;
            }
            let switches_input = facts
                .keystroke
                .as_ref()
                .is_some_and(crate::key_routing::is_input_source_switch);
            if !switches_input {
                self.run_waiting_keys();
            }
            self.ivars().keys.borrow_mut().menu_press = None;
            // Waiting keys bring their own modifiers.
            if !self.keys_wait() {
                self.sync_flags(facts.flags);
            }
            let Some(keystroke) = facts.keystroke else {
                self.forward(&press, event, Phase::Began);
                continue;
            };
            // From the drawing view, a printable press only reaches GPUI's
            // text through UIKit's keyboard, which serves first responders
            // alone; take first responder back while GPUI takes text.
            if crate::window::input_diagnostics::is_printable(
                keystroke.key_char.as_deref(),
                keystroke.modifiers.platform,
                keystroke.modifiers.control,
            ) {
                self.ivars().target.recover_text_responder();
            }
            let route = self.route_press(&keystroke);
            self.ivars().keys.borrow_mut().began(
                facts.usage,
                route,
                keystroke.key.clone(),
                event_serial(),
            );
            match route {
                Route::Gpui => self.start_repeat(facts.usage, keystroke),
                Route::Forwarded => {
                    self.stop_repeat();
                    self.forward(&press, event, Phase::Began);
                }
            }
        }
    }

    /// Offers a press to GPUI, unless it is UIKit's first.
    fn route_press(&self, keystroke: &Keystroke) -> Route {
        if keystroke.key == "escape" {
            self.trace_escape("native-press");
        }
        let route = if self.uikit_first(keystroke) {
            Route::Forwarded
        } else if self.key_down(keystroke.clone(), false) {
            Route::Gpui
        } else {
            Route::Forwarded
        };
        if keystroke.key == "escape" {
            self.trace_escape(match route {
                Route::Gpui => "press-handled-by-gpui",
                Route::Forwarded => "press-forwarded-to-uikit",
            });
        }
        route
    }

    /// Whether text typed earlier may still be on its way to this view, or
    /// another press waits for such text.
    fn must_wait(&self, facts: &KeyFacts) -> bool {
        control_keys::on_mac()
            && (self.isFirstResponder() || self.keys_wait())
            && facts
                .keystroke
                .as_ref()
                .is_some_and(crate::key_routing::can_wait)
    }

    /// A modifier change waits only behind a press: the press adopts the
    /// modifiers it was typed with, which would undo a later change.
    fn modifier_in_turn(&self, facts: KeyFacts, pressed: bool) {
        if self.keys_wait() {
            self.wait_in_line(Waiting::Modifier { facts, pressed });
        } else {
            self.modifier_changed(&facts, pressed);
        }
    }

    /// A phase whose turn has come.
    pub(super) fn run_waiting_key(&self, entry: Waiting) {
        if !self.ivars().target.client.live() {
            return;
        }
        match entry {
            Waiting::Down { facts, event } => self.waited_press(facts, event),
            Waiting::Up { facts, cancelled } => self.release(facts, cancelled),
            Waiting::Modifier { facts, pressed } => self.modifier_changed(&facts, pressed),
        }
    }

    /// `presses_began` for a press that waited, with the composition as it is
    /// by now. What UIKit would do with a declined press is done here.
    fn waited_press(&self, facts: KeyFacts, event: u64) {
        let usage = facts.usage;
        if self.ivars().target.modal_fences(usage, false) {
            return;
        }
        let Some(keystroke) = facts.keystroke else {
            return;
        };
        self.ivars().keys.borrow_mut().menu_press = None;
        self.sync_flags(facts.flags);
        let released = self.ivars().waiting.borrow().releases(usage);
        let route = self.route_press(&keystroke);
        if released && !self.ivars().waiting.borrow().releases(usage) {
            // The key opened a dialog or ended this client, and its release
            // was dropped with the other waiting keys.
            self.stop_repeat();
            return;
        }
        self.ivars().keys.borrow_mut().record(Press {
            usage,
            route,
            key: keystroke.key.clone(),
            event,
            waited: true,
        });
        let repeats = route == Route::Gpui || self.declined(&keystroke);
        if repeats && !released {
            self.start_repeat(usage, keystroke);
        } else {
            self.stop_repeat();
        }
    }

    /// UIKit's part for a press that waited. Returns whether UIKit would
    /// repeat it while held.
    fn declined(&self, keystroke: &Keystroke) -> bool {
        if control_keys::returns_as_key(keystroke) {
            self.insert_key(keystroke.clone());
            return false;
        }
        !self.composing() && self.caret_key(keystroke)
    }

    /// `pressesEnded:` and `pressesCancelled:`: GPUI hears every release,
    /// and UIKit the releases of presses it saw begin.
    pub(super) fn presses_ended(
        &self,
        presses: &NSSet<UIPress>,
        event: Option<&UIPressesEvent>,
        cancelled: bool,
    ) {
        if !self.ivars().target.client.live() {
            return;
        }
        let phase = if cancelled {
            Phase::Cancelled
        } else {
            Phase::Ended
        };
        let mtm = self.mtm();
        for press in presses.iter() {
            let Some(key) = press.key(mtm) else {
                self.forward(&press, event, phase);
                continue;
            };
            let facts = KeyFacts::new(&key);
            if facts.is_modifier() {
                self.modifier_in_turn(facts, false);
                self.forward(&press, event, phase);
                continue;
            }
            // Its release is swallowed too, and ends the fence.
            if self.ivars().target.modal_fences(facts.usage, true) {
                continue;
            }
            let uikits = !self.ivars().waiting.borrow().begins(facts.usage)
                && self.ivars().keys.borrow().release_is_uikits(facts.usage);
            if self.keys_wait() {
                // The key is up, even if GPUI hears of it later.
                if self.ivars().keys.borrow().repeats(facts.usage) {
                    self.stop_repeat();
                }
                self.wait_in_line(Waiting::Up { facts, cancelled });
            } else {
                self.release(facts, cancelled);
            }
            if uikits {
                self.forward(&press, event, phase);
            }
        }
    }

    /// GPUI's share of a release.
    fn release(&self, facts: KeyFacts, cancelled: bool) {
        let repeating = {
            let mut keys = self.ivars().keys.borrow_mut();
            keys.menu_press = None;
            keys.ended(facts.usage);
            keys.repeats(facts.usage)
        };
        if repeating || cancelled {
            self.stop_repeat();
        }
        if let Some(keystroke) = facts.keystroke
            && !crate::key_routing::is_input_source_switch(&keystroke)
        {
            dispatch_key_up(keystroke, |input| self.send(input));
        }
    }

    fn composing(&self) -> bool {
        self.with_handler(|handler| handler.marked_text_range())
            .flatten()
            .is_some()
    }

    /// While an IME composes, or when the focused element wants printable
    /// keys to reach a composing input mode first, UIKit gets the key first.
    /// Input-source switching is always UIKit's. Other command and control shortcuts go to GPUI.
    fn uikit_first(&self, keystroke: &Keystroke) -> bool {
        crate::key_routing::uikit_first(
            keystroke,
            || self.composing(),
            || {
                self.textInputMode()
                    .and_then(|mode| mode.primaryLanguage())
                    .is_some_and(|language| keymap::is_composition_language(&language.to_string()))
                    && self
                        .with_handler(|handler| handler.query_prefers_ime_for_printable_keys())
                        .unwrap_or(false)
            },
        )
    }

    /// A menu command with `shortcut` was performed. When its key press
    /// triggered it, the keystroke goes to GPUI as the press would have
    /// (`crate::menu`, "Keyboard precedence"). Returns whether that press
    /// was GPUI's, now or earlier in the same key event; otherwise the caller
    /// dispatches the item's action.
    ///
    /// No repeat timer starts here, unlike for a press GPUI keeps: were
    /// UIKit to send no `pressesEnded:` for a press its key command took,
    /// the timer would never stop. A repeat UIKit performs reaches GPUI as a
    /// held key instead.
    pub(super) fn menu_shortcut(&self, shortcut: &Shortcut) -> bool {
        let _entry = crate::native_operation::refused();
        if !matches!(application::event_source(), EventSource::Other) {
            self.ivars().target.mark_hardware_observed();
        }
        if !self.ivars().target.client.live() {
            return false;
        }
        // The command runs at once; a key typed before it goes first.
        self.run_waiting_keys();
        let source = application::event_source();
        let keystroke = &shortcut.keystroke;
        if keystroke.key == "escape" {
            self.trace_escape("menu-command");
        }
        let prior = self.ivars().keys.borrow().prior(&keystroke.key, source);
        match menu::trigger(shortcut.flags, source, prior) {
            Trigger::Handled => true,
            Trigger::Declined | Trigger::Pointer => false,
            Trigger::Keyboard => {
                // The press itself never reached this view, so its modifiers
                // are adopted from the event, as for a press.
                if let EventSource::Keys { flags, .. } = source {
                    self.sync_flags(flags);
                }
                let held = {
                    let mut keys = self.ivars().keys.borrow_mut();
                    let held = keys.menu_press.as_ref() == Some(keystroke);
                    keys.menu_press = Some(keystroke.clone());
                    held
                };
                self.key_down(keystroke.clone(), held)
            }
        }
    }

    /// Sends `input` to GPUI and returns whether GPUI handled it.
    pub(super) fn send(&self, input: PlatformInput) -> bool {
        // A test's target has no window to dispatch to.
        #[cfg(all(test, feature = "test-support"))]
        if let Some(handled) =
            super::tests::key_order::log::answer(self.ivars().target.client.live(), &input)
        {
            return handled;
        }
        self.ivars().target.dispatch(input)
    }

    fn key_down(&self, keystroke: Keystroke, is_held: bool) -> bool {
        if keystroke.key == "escape" {
            self.trace_escape("gpui-keydown-dispatch");
        }
        dispatch_key_down(keystroke, is_held, |input| self.send(input))
    }

    /// Opt-in routing evidence for a single known control, never text or
    /// arbitrary keystrokes. Normal input does not enable this diagnostic.
    pub(super) fn trace_escape(&self, stage: &'static str) {
        if std::env::var_os("HERDR_IOS_ESCAPE_DIAGNOSTICS").is_none() {
            return;
        }
        let composing = self.with_handler(|handler| handler.marked_text_range().is_some());
        tracing::debug!(
            stage,
            handler_available = composing.is_some(),
            composing = composing == Some(true),
            first_responder = self.isFirstResponder(),
            "Escape routing diagnostic"
        );
    }

    fn modifier_changed(&self, facts: &KeyFacts, pressed: bool) {
        let change = {
            let mut keys = self.ivars().keys.borrow_mut();
            if let Some(bit) = facts.modifier_bit {
                keys.held.set(bit, pressed);
            }
            keys.menu_press = None;
            keys.capslock = keymap::capslock(facts.flags);
            keys.modifiers_change()
        };
        if let Some(change) = change {
            self.send(PlatformInput::ModifiersChanged(change));
        }
    }

    /// Adopts the modifiers a key reports when they disagree with the presses
    /// seen, such as a modifier held down before this view took focus.
    fn sync_flags(&self, flags: objc2_ui_kit::UIKeyModifierFlags) {
        let change = {
            let mut keys = self.ivars().keys.borrow_mut();
            keys.held.sync(keymap::modifiers(flags));
            keys.capslock = keymap::capslock(flags);
            keys.modifiers_change()
        };
        if let Some(change) = change {
            self.send(PlatformInput::ModifiersChanged(change));
        }
    }

    fn start_repeat(&self, usage: isize, keystroke: Keystroke) {
        self.cancel_repeat_timer();
        self.ivars().keys.borrow_mut().repeat = Some(Repeat { usage, keystroke });
        self.perform_after(sel!(herdrRepeatKey:), REPEAT_DELAY);
    }

    fn stop_repeat(&self) {
        self.ivars().keys.borrow_mut().stop_repeat();
        self.cancel_repeat_timer();
    }

    /// The repeat timer: one held `KeyDown`, then the next tick.
    pub(super) fn repeat_key(&self) {
        self.ivars().target.mark_hardware_observed();
        if !self.ivars().target.client.live() {
            return;
        }
        // A release can be lost when focus leaves mid-press; stop rather
        // than repeat into a view that no longer has the keyboard.
        if !self.can_receive_keys() {
            self.ivars().keys.borrow_mut().stop_repeat();
            return;
        }
        if self.repeat_once() {
            self.perform_after(sel!(herdrRepeatKey:), REPEAT_INTERVAL);
        }
    }

    /// Repeats the held key once; false when no key repeats. A key GPUI
    /// declined repeats only what UIKit would do with it.
    pub(super) fn repeat_once(&self) -> bool {
        let repeating = self.ivars().keys.borrow().repeating();
        let Some((keystroke, declined)) = repeating else {
            return false;
        };
        if declined {
            self.declined(&keystroke);
        } else {
            self.key_down(keystroke, true);
        }
        true
    }

    fn forward(&self, press: &Retained<UIPress>, event: Option<&UIPressesEvent>, phase: Phase) {
        let presses = NSSet::from_retained_slice(std::slice::from_ref(press));
        // SAFETY: each selector is UIResponder's press handler for its phase,
        // taking a set of presses and the optional event UIKit passed.
        let () = unsafe {
            match phase {
                Phase::Began => msg_send![super(self), pressesBegan: &*presses, withEvent: event],
                Phase::Ended => msg_send![super(self), pressesEnded: &*presses, withEvent: event],
                Phase::Cancelled => {
                    msg_send![super(self), pressesCancelled: &*presses, withEvent: event]
                }
            }
        };
    }
}

/// The serial of the key event being delivered, 0 when none is.
fn event_serial() -> u64 {
    match application::event_source() {
        EventSource::Keys { serial, .. } => serial,
        EventSource::Unknown | EventSource::Other => 0,
    }
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Began,
    Ended,
    Cancelled,
}

/// The physical-key delivery path, shared by hardware presses and repeats.
pub(super) fn dispatch_key_down(
    keystroke: Keystroke,
    is_held: bool,
    dispatch: impl FnOnce(PlatformInput) -> bool,
) -> bool {
    // A reentrant physical press must not inherit a native command's scope.
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    let _observation = crate::native_edit_observer::KeyScope::enter(None);
    let _origin = NativeEditActionGuard::enter(None);
    dispatch(PlatformInput::KeyDown(KeyDownEvent {
        keystroke,
        is_held,
        prefer_character_input: false,
    }))
}

/// The physical release path, including cancelled presses.
pub(super) fn dispatch_key_up(
    keystroke: Keystroke,
    dispatch: impl FnOnce(PlatformInput) -> bool,
) -> bool {
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    let _observation = crate::native_edit_observer::KeyScope::enter(None);
    let _origin = NativeEditActionGuard::enter(None);
    dispatch(PlatformInput::KeyUp(KeyUpEvent { keystroke }))
}

#[cfg(test)]
mod witness_tests {
    //! S8: every field of the key state reaches the witness. These build the
    //! private state directly, so they live beside it.
    use super::*;

    #[test]
    fn a_declined_key_of_the_same_name_does_not_change_a_repeat() {
        let mut keys = KeyState::default();
        keys.began(88, Route::Forwarded, "enter".into(), 0);
        keys.began(40, Route::Gpui, "enter".into(), 0);
        keys.repeat = Some(Repeat {
            usage: 40,
            keystroke: Keystroke::default(),
        });
        assert_eq!(keys.repeating(), Some((Keystroke::default(), false)));
        keys.began(40, Route::Forwarded, "enter".into(), 0);
        assert_eq!(keys.repeating(), Some((Keystroke::default(), true)));
    }

    #[test]
    fn key_witness_reflects_key_state() {
        assert_eq!(
            KeyState::default().witness(),
            KeyWitness::default(),
            "witness-empty"
        );
        let mut keys = KeyState::default();
        keys.began(4, Route::Gpui, "a".into(), 0);
        assert_eq!(keys.witness().presses, 1, "witness-presses");
        let keys = KeyState {
            repeat: Some(Repeat {
                usage: 4,
                keystroke: Keystroke::default(),
            }),
            ..KeyState::default()
        };
        assert!(keys.witness().repeat, "witness-repeat");
        let keys = KeyState {
            menu_press: Some(Keystroke::default()),
            ..KeyState::default()
        };
        assert!(keys.witness().menu_press, "witness-menu-press");
        let mut keys = KeyState::default();
        keys.held.set(0b0000_1000, true);
        assert!(keys.witness().modifiers, "witness-modifiers");
        keys.held.set(0b0000_1000, false);
        assert_eq!(
            keys.witness(),
            KeyWitness::default(),
            "witness-modifier-released"
        );
    }
}
