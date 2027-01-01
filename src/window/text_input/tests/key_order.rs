//! Text and key presses that wait together on a Mac reach GPUI in the order
//! they were typed (`key_queue`).
//!
//! Every check sends presses through a real text input view's selectors, and
//! text the way UIKit does there: from a block on the main dispatch queue.
//! AppKit, the input method and a real stall are not part of this; they need
//! a Mac.
#![allow(
    unsafe_code,
    reason = "test UIPress and UIKey subclasses, and a Mach-O initializer on the main thread"
)]

mod field;
pub(in crate::window::text_input) mod log;
mod native;

use std::sync::Mutex;

use gpui::{Bounds, ElementInputHandler, Keystroke, PlatformInputHandler, TestAppContext};
use objc2::{DefinedClass, MainThreadMarker, rc::Retained};
use objc2_foundation::{NSRange, NSString};
use objc2_ui_kit::{UIKeyInput, UIKeyModifierFlags, UIKeyboardHIDUsage, UITextInput};

use super::super::{TextInputView, view_class::GPUITextInputView};
use crate::{menu::Shortcut, window::input_target::InputTarget};
use field::Field;
use native::{Mac, Phase, log_uikit_releases, press, run_main_queue, type_text};

const NONE: UIKeyModifierFlags = UIKeyModifierFlags::empty();
const CONTROL: UIKeyModifierFlags = UIKeyModifierFlags::Control;
const SHIFT: UIKeyModifierFlags = UIKeyModifierFlags::Shift;
const OPTION: UIKeyModifierFlags = UIKeyModifierFlags::Alternate;
const COMMAND: UIKeyModifierFlags = UIKeyModifierFlags::Command;

const ENTER: UIKeyboardHIDUsage = UIKeyboardHIDUsage::KeyboardReturnOrEnter;

/// One text input view over an editable document.
struct Rig {
    input: TextInputView,
}

impl Rig {
    fn view(&self) -> Retained<GPUITextInputView> {
        self.input.current()
    }

    fn began(&self, usage: UIKeyboardHIDUsage, flags: UIKeyModifierFlags) {
        press(&self.view(), Phase::Began, usage, characters(usage), flags);
    }

    fn ended(&self, usage: UIKeyboardHIDUsage, flags: UIKeyModifierFlags) {
        press(&self.view(), Phase::Ended, usage, characters(usage), flags);
    }

    /// A short press of one key.
    fn tap(&self, usage: UIKeyboardHIDUsage, flags: UIKeyModifierFlags) {
        self.began(usage, flags);
        self.ended(usage, flags);
    }

    fn compose(&self, text: &str) {
        let end = text.encode_utf16().count();
        self.view()
            .setMarkedText_selectedRange(Some(&NSString::from_str(text)), NSRange::new(end, 0));
    }

    fn repeating(&self) -> bool {
        self.view().key_witness().repeat
    }
}

/// What the keys used here report as their characters.
fn characters(usage: UIKeyboardHIDUsage) -> &'static str {
    match usage {
        UIKeyboardHIDUsage::KeyboardReturnOrEnter => "\r",
        UIKeyboardHIDUsage::KeyboardSpacebar => " ",
        UIKeyboardHIDUsage::KeyboardA => "a",
        UIKeyboardHIDUsage::KeyboardH => "h",
        UIKeyboardHIDUsage::KeyboardJ => "j",
        _ => "",
    }
}

/// Runs `body` with a view over an empty document, and returns what GPUI
/// received. GPUI takes every key when `handles`.
fn record(mtm: MainThreadMarker, handles: bool, body: impl FnOnce(&Rig)) -> Vec<String> {
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|_, _| Field::default());
    let handler = cx.update(|window, cx| {
        PlatformInputHandler::new(
            window.to_async(cx),
            Box::new(ElementInputHandler::new(Bounds::default(), entity.clone())),
        )
    });
    let rig = Rig {
        input: TextInputView::new(mtm, InputTarget::with_test_handler(handler)),
    };
    log::start(handles);
    body(&rig);
    // Nothing of this view may reach the next check.
    rig.view().cancel_pending();
    log::finish()
}

/// `record` on a Mac, without modifier changes.
fn keys_on_mac(mtm: MainThreadMarker, handles: bool, body: impl FnOnce(&Rig)) -> Vec<String> {
    let _mac = Mac::new(mtm);
    let mut entries = record(mtm, handles, |rig| {
        body(rig);
        run_main_queue();
    });
    entries.retain(|entry| !entry.starts_with("modifiers"));
    entries
}

fn text_then_key(mtm: MainThreadMarker) {
    let entries = keys_on_mac(mtm, true, |rig| {
        type_text(&rig.view(), "a");
        rig.tap(ENTER, SHIFT);
    });
    assert_eq!(entries, ["text a", "down shift-enter", "up shift-enter"]);
}

fn key_then_text(mtm: MainThreadMarker) {
    let entries = keys_on_mac(mtm, true, |rig| {
        rig.tap(ENTER, CONTROL);
        type_text(&rig.view(), "a");
    });
    assert_eq!(entries, ["down ctrl-enter", "up ctrl-enter", "text a"]);
}

fn two_keys_behind_text(mtm: MainThreadMarker) {
    let entries = keys_on_mac(mtm, true, |rig| {
        type_text(&rig.view(), "a");
        rig.tap(ENTER, SHIFT);
        rig.tap(UIKeyboardHIDUsage::KeyboardA, CONTROL);
    });
    assert_eq!(
        entries,
        [
            "text a",
            "down shift-enter",
            "up shift-enter",
            "down ctrl-a",
            "up ctrl-a"
        ]
    );
}

/// The block of the first key must leave the second one in line.
fn text_between_two_keys(mtm: MainThreadMarker) {
    let entries = keys_on_mac(mtm, true, |rig| {
        rig.tap(ENTER, SHIFT);
        type_text(&rig.view(), "a");
        rig.tap(UIKeyboardHIDUsage::KeyboardA, CONTROL);
    });
    assert_eq!(
        entries,
        [
            "down shift-enter",
            "up shift-enter",
            "text a",
            "down ctrl-a",
            "up ctrl-a"
        ]
    );
}

fn a_confirming_then_a_modified_return(mtm: MainThreadMarker) {
    for (flags, name) in [
        (CONTROL, "ctrl-enter"),
        (SHIFT, "shift-enter"),
        (OPTION, "alt-enter"),
    ] {
        let entries = keys_on_mac(mtm, true, |rig| {
            rig.compose("か");
            // The input method took the first return and confirms with text.
            type_text(&rig.view(), "か");
            rig.tap(ENTER, flags);
        });
        assert_eq!(
            entries,
            [
                "text か".to_owned(),
                format!("down {name}"),
                format!("up {name}")
            ]
        );
    }
}

fn a_modified_return_confirms_an_open_composition(mtm: MainThreadMarker) {
    for (flags, name) in [
        (SHIFT, "shift-enter"),
        (OPTION, "alt-enter"),
        (OPTION | SHIFT, "alt-shift-enter"),
    ] {
        let entries = keys_on_mac(mtm, true, |rig| {
            rig.compose("か");
            rig.began(ENTER, flags);
            run_main_queue();
            assert!(!rig.repeating(), "a confirming return does not repeat");
            rig.ended(ENTER, flags);
        });
        // GPUI hears every release, as on an iPad.
        assert_eq!(entries, ["text か".to_owned(), format!("up {name}")]);
    }
}

fn a_key_held_past_its_turn_repeats_and_a_released_one_does_not(mtm: MainThreadMarker) {
    let entries = keys_on_mac(mtm, true, |rig| {
        rig.began(ENTER, SHIFT);
        assert!(!rig.repeating(), "a waiting key does not repeat");
        run_main_queue();
        assert!(rig.repeating(), "a held key repeats");
        rig.ended(ENTER, SHIFT);
        assert!(!rig.repeating(), "its release stops the repeat");
    });
    assert_eq!(entries, ["down shift-enter", "up shift-enter"]);
    for phase in [Phase::Ended, Phase::Cancelled] {
        let entries = keys_on_mac(mtm, true, |rig| {
            rig.began(ENTER, SHIFT);
            press(&rig.view(), phase, ENTER, "\r", SHIFT);
            run_main_queue();
            assert!(!rig.repeating(), "a key released before its turn");
            assert_eq!(rig.view().key_witness().presses, 0);
        });
        assert_eq!(entries, ["down shift-enter", "up shift-enter"]);
    }
}

/// GPUI hears of this release later, but the key is up.
fn a_release_behind_a_waiting_key_stops_its_repeat_at_once(mtm: MainThreadMarker) {
    let left = UIKeyboardHIDUsage::KeyboardLeftArrow;
    let entries = keys_on_mac(mtm, true, |rig| {
        rig.began(left, NONE);
        rig.began(ENTER, SHIFT);
        assert!(rig.repeating(), "the arrow is still held");
        rig.ended(left, NONE);
        assert!(!rig.repeating(), "the arrow is up");
        rig.ended(ENTER, SHIFT);
    });
    assert_eq!(
        entries,
        ["down left", "down shift-enter", "up left", "up shift-enter"]
    );
}

/// A press without a key command cannot wait. It runs the waiting keys first,
/// and text still on its way arrives after both.
fn another_press_runs_waiting_keys_first(mtm: MainThreadMarker) {
    let left = UIKeyboardHIDUsage::KeyboardLeftArrow;
    for (usage, flags, name) in [
        (left, NONE, "left"),
        (UIKeyboardHIDUsage::KeyboardJ, COMMAND, "cmd-j"),
    ] {
        let entries = keys_on_mac(mtm, true, |rig| {
            type_text(&rig.view(), "a");
            rig.tap(ENTER, SHIFT);
            rig.began(usage, flags);
            assert!(rig.repeating(), "{name} is handled at once");
            rig.ended(usage, flags);
        });
        assert_eq!(
            entries,
            [
                "down shift-enter".to_owned(),
                "up shift-enter".to_owned(),
                format!("down {name}"),
                format!("up {name}"),
                "text a".to_owned()
            ]
        );
    }
    // The waiting key ended this client, so the press that ran it is dropped.
    let entries = keys_on_mac(mtm, true, |rig| {
        rig.tap(ENTER, SHIFT);
        let view = rig.view();
        log::on_down(move || view.ivars().target.client.retire());
        rig.began(left, NONE);
        assert!(!rig.repeating());
        let presses = rig.view().key_witness().presses;
        assert_eq!(presses, 1, "only the key that ran");
    });
    assert_eq!(entries, ["down shift-enter"]);
}

fn a_press_is_dropped_when_its_client_goes_away(mtm: MainThreadMarker) {
    let entries = keys_on_mac(mtm, true, |rig| {
        rig.began(ENTER, SHIFT);
        rig.view().ivars().target.client.retire();
        run_main_queue();
        assert!(!rig.repeating(), "retired client");
        assert_eq!(rig.view().key_witness().presses, 0, "retired client");
    });
    assert_eq!(entries, Vec::<String>::new(), "retired client");
    // Closing the window drops its text input view.
    let _mac = Mac::new(mtm);
    let mut view = None;
    let entries = record(mtm, true, |rig| {
        let closing = TextInputView::new(mtm, rig.view().ivars().target.clone());
        let closed = closing.current();
        press(&closed, Phase::Began, ENTER, "\r", CONTROL);
        drop(closing);
        run_main_queue();
        view = Some(closed);
    });
    assert_eq!(entries, Vec::<String>::new(), "closed window");
    assert!(view.is_some_and(|view| !view.key_witness().repeat));
}

fn a_dialog_drops_waiting_presses_and_fences_held_keys(mtm: MainThreadMarker) {
    let entries = keys_on_mac(mtm, true, |rig| {
        rig.tap(UIKeyboardHIDUsage::KeyboardA, CONTROL);
        rig.began(ENTER, SHIFT);
        assert_eq!(
            rig.view().release_held_for_modal(),
            [ENTER.0],
            "only the key still held is fenced"
        );
        run_main_queue();
        assert!(!rig.repeating());
        assert_eq!(rig.view().key_witness().presses, 0);
    });
    assert_eq!(entries, Vec::<String>::new());
    // A modifier released behind a waiting key is up for GPUI as well.
    let shift = UIKeyboardHIDUsage::KeyboardLeftShift;
    let _mac = Mac::new(mtm);
    let entries = record(mtm, true, |rig| {
        rig.began(shift, SHIFT);
        rig.tap(ENTER, SHIFT);
        rig.ended(shift, NONE);
        assert!(rig.view().release_held_for_modal().is_empty());
        run_main_queue();
    });
    assert_eq!(entries, ["modifiers shift-", "modifiers none"]);
}

/// UIKit did not see the press begin.
fn uikit_gets_no_release_of_a_press_that_waited(mtm: MainThreadMarker) {
    let _uikit = log_uikit_releases(mtm);
    let released = |held: bool, usage, flags| {
        let entries = keys_on_mac(mtm, false, |rig| {
            rig.began(usage, flags);
            if held {
                run_main_queue();
            }
            rig.ended(usage, flags);
        });
        entries.iter().any(|entry| entry == "uikit release")
    };
    for held in [false, true] {
        assert!(!released(held, ENTER, SHIFT), "held: {held}");
        // UIKit got this declined press at once.
        let left = UIKeyboardHIDUsage::KeyboardLeftArrow;
        assert!(released(held, left, NONE), "held: {held}");
    }
}

fn modifiers_end_released_after_a_waiting_key(mtm: MainThreadMarker) {
    let shift = UIKeyboardHIDUsage::KeyboardLeftShift;
    let _mac = Mac::new(mtm);
    let entries = record(mtm, true, |rig| {
        type_text(&rig.view(), "a");
        rig.began(shift, SHIFT);
        rig.tap(ENTER, SHIFT);
        rig.ended(shift, NONE);
        run_main_queue();
        assert!(!rig.view().key_witness().modifiers);
    });
    assert_eq!(
        entries,
        [
            "modifiers shift-",
            "text a",
            "down shift-enter",
            "up shift-enter",
            "modifiers none"
        ]
    );
}

fn a_declined_key_is_offered_once(mtm: MainThreadMarker) {
    for (usage, flags, name) in [
        (ENTER, SHIFT, "shift-enter"),
        (ENTER, CONTROL, "ctrl-enter"),
        (UIKeyboardHIDUsage::KeyboardA, CONTROL, "ctrl-a"),
    ] {
        let entries = keys_on_mac(mtm, false, |rig| {
            type_text(&rig.view(), "a");
            rig.tap(usage, flags);
        });
        assert_eq!(
            entries,
            [
                "text a".to_owned(),
                format!("down {name}"),
                format!("up {name}")
            ]
        );
    }
    // Control-return is GPUI's even while composing. Declined, it confirms.
    let entries = keys_on_mac(mtm, false, |rig| {
        rig.compose("か");
        rig.tap(ENTER, CONTROL);
    });
    assert_eq!(entries, ["down ctrl-enter", "text か", "up ctrl-enter"]);
}

/// UIKit got the press for a composition. By the time it acts there is nothing
/// left of it, because an earlier Delete took it or because the key is held.
fn a_delete_that_finds_nothing_is_a_key(mtm: MainThreadMarker) {
    let delete = UIKeyboardHIDUsage::KeyboardDeleteOrBackspace;
    for handles in [true, false] {
        let entries = record(mtm, handles, |rig| {
            rig.compose("か");
            rig.began(delete, NONE);
            rig.view().deleteBackward();
            assert_eq!(log::len(), 0, "it took the composition back");
            rig.view().deleteBackward();
            rig.view().deleteBackward();
            rig.ended(delete, NONE);
        });
        assert_eq!(
            entries,
            [
                "down backspace",
                "up backspace",
                "down backspace",
                "up backspace",
                "up backspace"
            ]
        );
    }
    // Text before the caret is the handler's, and a key GPUI declined for it
    // is not offered again.
    let entries = record(mtm, false, |rig| {
        type_text(&rig.view(), "a");
        run_main_queue();
        rig.began(delete, NONE);
        rig.view().deleteBackward();
        rig.ended(delete, NONE);
    });
    assert_eq!(entries, ["text a", "down backspace", "up backspace"]);
}

/// Control-H is the one chord whose command sends another key.
fn a_declined_control_h_is_backspace_while_held(mtm: MainThreadMarker) {
    let h = UIKeyboardHIDUsage::KeyboardH;
    let expected = [
        "text a",
        "down ctrl-h",
        "down backspace",
        "up backspace",
        "up ctrl-h",
    ];
    let entries = keys_on_mac(mtm, false, |rig| {
        type_text(&rig.view(), "a");
        rig.began(h, CONTROL);
        run_main_queue();
        assert!(rig.repeating(), "held");
        rig.ended(h, CONTROL);
        assert!(!rig.repeating(), "released");
    });
    assert_eq!(entries, expected);
    let entries = keys_on_mac(mtm, false, |rig| {
        type_text(&rig.view(), "a");
        rig.tap(h, CONTROL);
        run_main_queue();
        assert!(!rig.repeating(), "released before its turn");
    });
    assert_eq!(entries, expected);
}

fn input_source_switching_stays_with_uikit(mtm: MainThreadMarker) {
    let space = UIKeyboardHIDUsage::KeyboardSpacebar;
    for flags in [CONTROL, CONTROL | SHIFT] {
        let entries = keys_on_mac(mtm, true, |rig| {
            rig.began(space, flags);
            let held = rig.view().key_witness().presses;
            assert_eq!(held, 1, "handled at once");
            rig.ended(space, flags);
        });
        assert_eq!(entries, Vec::<String>::new());
    }
}

fn a_menu_shortcut_follows_a_waiting_key(mtm: MainThreadMarker) {
    let entries = keys_on_mac(mtm, true, |rig| {
        rig.tap(ENTER, SHIFT);
        let shortcut = Keystroke::parse_with_os("cmd-t", gpui::OperatingSystem::Ios)
            .ok()
            .and_then(|keystroke| Shortcut::new(&keystroke));
        let Some(shortcut) = shortcut else {
            panic!("cmd-t is a menu shortcut");
        };
        assert!(rig.input.menu_shortcut(&shortcut));
    });
    assert_eq!(
        entries,
        ["down shift-enter", "up shift-enter", "down cmd-t"]
    );
}

fn an_ipad_handles_every_press_at_once(mtm: MainThreadMarker) {
    let left = UIKeyboardHIDUsage::KeyboardLeftArrow;
    let mut before_the_queue_ran = 0;
    let entries = record(mtm, true, |rig| {
        type_text(&rig.view(), "a");
        rig.tap(ENTER, SHIFT);
        rig.began(left, NONE);
        assert!(rig.repeating());
        rig.ended(left, NONE);
        assert!(!rig.repeating());
        assert_eq!(rig.view().key_witness().presses, 0);
        before_the_queue_ran = log::len();
        run_main_queue();
    });
    assert_eq!(
        entries,
        [
            "modifiers shift-",
            "down shift-enter",
            "up shift-enter",
            "modifiers none",
            "down left",
            "up left",
            "text a"
        ]
    );
    assert_eq!(before_the_queue_ran, entries.len() - 1);
}

type Check = fn(MainThreadMarker);

static PASSED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn passed(name: &str) {
    let passed = PASSED.lock().is_ok_and(|passed| passed.contains(&name));
    assert!(passed, "{name} failed; its panic is above the test list");
}

/// libtest runs tests off the main thread, where UIKit may not be used. The
/// checks run before it starts, and each test reports one of them.
macro_rules! main_thread_checks {
    ($($test:ident: $check:path,)+) => {
        const CHECKS: &[(&str, Check)] = &[$((stringify!($test), $check)),+];
        $(
            #[test]
            fn $test() {
                passed(stringify!($test));
            }
        )+
    };
}

main_thread_checks! {
    mac_delivers_text_then_key_as_typed: text_then_key,
    mac_delivers_key_then_text_as_typed: key_then_text,
    mac_delivers_two_keys_behind_text_as_typed: two_keys_behind_text,
    mac_delivers_text_between_two_keys_as_typed: text_between_two_keys,
    mac_sends_a_modified_return_after_the_confirmed_text: a_confirming_then_a_modified_return,
    mac_confirms_an_open_composition_without_a_key: a_modified_return_confirms_an_open_composition,
    mac_repeats_only_a_key_still_held: a_key_held_past_its_turn_repeats_and_a_released_one_does_not,
    mac_stops_a_repeat_when_its_release_arrives: a_release_behind_a_waiting_key_stops_its_repeat_at_once,
    mac_keeps_the_release_of_a_waiting_press: uikit_gets_no_release_of_a_press_that_waited,
    mac_drops_a_press_whose_client_went_away: a_press_is_dropped_when_its_client_goes_away,
    mac_drops_waiting_presses_for_a_dialog: a_dialog_drops_waiting_presses_and_fences_held_keys,
    mac_leaves_no_modifier_held: modifiers_end_released_after_a_waiting_key,
    mac_offers_a_declined_key_once: a_declined_key_is_offered_once,
    a_delete_that_finds_nothing_is_a_key_again: a_delete_that_finds_nothing_is_a_key,
    mac_turns_a_declined_control_h_into_backspace: a_declined_control_h_is_backspace_while_held,
    mac_leaves_input_source_switching_to_uikit: input_source_switching_stays_with_uikit,
    mac_runs_waiting_keys_before_a_menu_shortcut: a_menu_shortcut_follows_a_waiting_key,
    mac_runs_waiting_keys_before_another_press: another_press_runs_waiting_keys_first,
    ipad_handles_every_press_at_once: an_ipad_handles_every_press_at_once,
}

// SAFETY: __mod_init_func contains C-ABI functions taking no arguments and
// returning nothing. This function has that signature and keeps no UIKit
// object beyond its invocation.
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static CHECK: extern "C" fn() = check;

extern "C" fn check() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    for (name, check) in CHECKS {
        let result = std::panic::catch_unwind(|| objc2::rc::autoreleasepool(|_| check(mtm)));
        if result.is_ok()
            && let Ok(mut passed) = PASSED.lock()
        {
            passed.push(*name);
        } else {
            log::finish();
            eprintln!("{name} failed");
        }
    }
}
