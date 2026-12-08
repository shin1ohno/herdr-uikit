//! The Mac's key commands (`control_keys`), built as real
//! `UIKeyCommand`s on the main thread. On a Mac they make UIKit deliver
//! these keys as presses; that delivery is the Mac check recorded in the
//! pull request, not something the Simulator can show.

#![allow(
    unsafe_code,
    reason = "a Mach-O test initializer exercises UIKit on the main thread before libtest starts workers"
)]

use std::sync::OnceLock;

use objc2::MainThreadMarker;
use objc2_ui_kit::UIKeyModifierFlags;

use super::*;
use crate::key_routing::uikit_first;
use crate::window::text_input::control_keys::{
    LETTERS, action, command_for, command_keystroke, control_character, key_commands, on_mac,
};

/// What the initializer found, `None` until it ran on the main thread.
static OUTCOME: OnceLock<Result<Vec<String>, String>> = OnceLock::new();

/// The input and modifiers of every command the view lists on a Mac.
static CHORDS: OnceLock<Vec<(String, UIKeyModifierFlags)>> = OnceLock::new();

// libtest blocks the main thread while its workers run, so this runs as a
// Mach-O initializer on the main thread before the harness starts.
// SAFETY: __mod_init_func contains C-ABI functions taking no arguments and
// returning nothing. This function has that signature and keeps no UIKit
// object beyond its invocation.
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static CHECK_CONTROL_KEY_COMMANDS: extern "C" fn() = check_control_key_commands;

extern "C" fn check_control_key_commands() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let outcome = std::panic::catch_unwind(|| {
        objc2::rc::autoreleasepool(|_| {
            let mut failures = Vec::new();
            run(mtm, &mut failures);
            failures
        })
    })
    .map_err(|_| "the check panicked".to_owned());
    let _ = OUTCOME.set(outcome);
}

fn run(mtm: MainThreadMarker, failures: &mut Vec<String>) {
    if key_commands(false, mtm).is_some() {
        failures.push("off a Mac the view lists key commands".to_owned());
    }
    let Some(commands) = key_commands(true, mtm) else {
        failures.push("on a Mac the view lists no key commands".to_owned());
        return;
    };
    let control = UIKeyModifierFlags::Control;
    let chords: Vec<(String, UIKeyModifierFlags)> = commands
        .iter()
        .filter_map(|command| {
            let input = command.input()?.to_string();
            Some((input, command.modifierFlags()))
        })
        .collect();
    let _ = CHORDS.set(chords.clone());
    // Plain return has no command, so it still arrives as `insertText:`,
    // also when it confirms a composition.
    let (shift, option) = (UIKeyModifierFlags::Shift, UIKeyModifierFlags::Alternate);
    let expected: Vec<(String, UIKeyModifierFlags)> = LETTERS
        .iter()
        .map(|letter| (letter.to_string(), control))
        .chain([
            ("\r".to_owned(), control),
            ("\r".to_owned(), control | shift),
            ("\r".to_owned(), shift),
            ("\r".to_owned(), option),
            ("\r".to_owned(), option | shift),
        ])
        .collect();
    if chords != expected {
        failures.push(format!("chords {chords:?}, expected {expected:?}"));
    }
    for command in commands.iter() {
        let input = command.input().map(|input| input.to_string());
        if !command.wantsPriorityOverSystemBehavior() {
            failures.push(format!("{input:?} yields to the system"));
        }
        if command.allowsAutomaticLocalization() {
            failures.push(format!("{input:?} may be remapped"));
        }
        // SAFETY: a key command always has an action selector.
        if unsafe { command.action() } != Some(action()) {
            failures.push(format!("{input:?} has another action"));
        }
    }
}

#[test]
fn a_mac_lists_priority_key_commands_for_control_keys_and_modified_return() {
    match OUTCOME.get() {
        Some(Ok(failures)) => assert!(failures.is_empty(), "{failures:#?}"),
        Some(Err(error)) => panic!("{error}"),
        None => panic!("the main-thread check did not run"),
    }
}

#[test]
fn the_ipad_lists_no_control_key_commands() {
    // The Simulator is an iPad, not an iPad app on a Mac: the view's
    // `keyCommands` is `key_commands(on_mac(), ..)`, which is empty here,
    // so the iPad's press route is unchanged.
    assert!(!on_mac());
}

#[test]
fn key_command_inputs_become_their_control_characters() {
    let expected = [
        ('a', '\u{1}'),
        ('b', '\u{2}'),
        ('d', '\u{4}'),
        ('e', '\u{5}'),
        ('f', '\u{6}'),
        ('h', '\u{8}'),
        ('k', '\u{b}'),
        ('l', '\u{c}'),
        ('n', '\u{e}'),
        ('o', '\u{f}'),
        ('p', '\u{10}'),
        ('t', '\u{14}'),
        ('v', '\u{16}'),
        ('y', '\u{19}'),
    ];
    assert_eq!(LETTERS.len(), expected.len());
    for (letter, control) in expected {
        assert_eq!(control_character(&letter.to_string()), Some(control));
    }
    // Control-A reaches a terminal as control-A, which a Herdr prefix is.
    let control = UIKeyModifierFlags::Control;
    let key = command_keystroke("a", control);
    assert!(
        key.as_ref()
            .is_some_and(|key| key.key == "a" && key.modifiers.control),
        "{key:?}"
    );
    for input in ["c", "A", "ab", "", "1"] {
        assert_eq!(control_character(input), None, "{input:?}");
        assert_eq!(command_keystroke(input, control), None, "{input:?}");
    }
}

#[test]
fn a_return_command_is_enter_with_the_modifiers_of_the_command() {
    let (control, shift, option) = (
        UIKeyModifierFlags::Control,
        UIKeyModifierFlags::Shift,
        UIKeyModifierFlags::Alternate,
    );
    for (flags, modifiers) in [
        (control, Modifiers::control()),
        (control | shift, Modifiers::control_shift()),
        (shift, Modifiers::shift()),
        (option, Modifiers::alt()),
        (
            option | shift,
            Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::default()
            },
        ),
    ] {
        assert_eq!(
            command_keystroke("\r", flags),
            expected("enter", Some("\n"), modifiers),
            "{flags:?}"
        );
    }
}

#[test]
fn return_with_shift_or_option_is_uikits_first_only_while_composing() {
    let (shift, option) = (UIKeyModifierFlags::Shift, UIKeyModifierFlags::Alternate);
    for flags in [shift, option, option | shift] {
        let key = command_keystroke("\r", flags).unwrap_or_else(|| panic!("return is a key"));
        // An input mode that composes does not hold the key back either: it
        // types no printable text.
        assert!(!uikit_first(&key, || false, || true), "{flags:?}");
        assert!(uikit_first(&key, || true, || false), "{flags:?}");
    }
}

/// Only these presses wait behind typed text, and a declined one does what
/// its command does.
#[test]
fn a_press_finds_the_key_its_command_sends() {
    let parse = |source: &str| {
        Keystroke::parse_with_os(source, gpui::OperatingSystem::Ios)
            .unwrap_or_else(|error| panic!("{source}: {error}"))
    };
    let Some(chords) = CHORDS.get() else {
        panic!("the main-thread check did not run");
    };
    assert!(!chords.is_empty());
    for (input, flags) in chords {
        let usage = if input == "\r" {
            UIKeyboardHIDUsage::KeyboardReturnOrEnter
        } else {
            UIKeyboardHIDUsage::KeyboardErrorUndefined
        };
        let press = stroke(usage, input, input, *flags);
        let sent = command_keystroke(input, *flags);
        assert!(sent.is_some(), "{input:?} {flags:?}");
        let found = press.as_ref().and_then(command_for);
        assert_eq!(found, sent, "{input:?} {flags:?}");
    }
    let backspace = command_for(&parse("ctrl-h"));
    assert!(backspace.is_some_and(|key| key.key == "backspace"));
    for source in [
        "enter",
        "cmd-enter",
        "ctrl-alt-enter",
        "cmd-shift-enter",
        "a",
        "ctrl-c",
        "ctrl-shift-a",
        "ctrl-alt-a",
        "cmd-a",
        "ctrl-space",
        "ctrl-shift-space",
        "left",
        "shift-tab",
        "alt-backspace",
    ] {
        assert_eq!(command_for(&parse(source)), None, "{source}");
    }
}
