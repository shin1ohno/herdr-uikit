//! Control keys and modified return on a Mac, where AppKit would take them
//! first.
//!
//! An iPad app running on a Mac ("Designed for iPad") gets its hardware keys
//! through AppKit while this view is the text input client. AppKit looks a
//! key down up in its standard text key bindings (`StandardKeyBinding.dict`)
//! before UIKit sees it, so a control letter bound there, such as control-A
//! (`moveToBeginningOfParagraph:`), was consumed as a text command and never
//! reached `pressesBegan:withEvent:`: terminal programs and the consumer's
//! key handling (a Herdr prefix) never got it. Control-return is bound to
//! `insertLineBreak:`, which typed U+2028 instead. Return with shift, option
//! or both typed a line feed, the same as plain return. On the Mac (macOS
//! 26.7) a `UIKeyCommand` for the chord whose `wantsPriorityOverSystemBehavior`
//! is set makes UIKit deliver the key as a press again, so it takes the same
//! route through `keys` as on an iPad: GPUI gets it first, and a press GPUI
//! handles never performs the command. Only when GPUI declines the press does
//! UIKit perform the command; [`GPUITextInputView::control_key`] then sends
//! the key the way `insertText:` sends a control character, which `editing`
//! does not dispatch a second time for a press that went to UIKit.
//!
//! While this view is first responder the press waits its turn behind typed
//! text (`key_queue`). UIKit then never sees it, and for a press GPUI declines
//! the view does what the command would have done.
//!
//! AppKit (macOS 27.3) looks for a key command only when the input method did
//! not take the key, so return still confirms a composition there. When the
//! input method leaves return with shift or option alone, the press confirms
//! the composition and GPUI gets no key (`key_routing`).
//!
//! The keypad's enter has no command: its input would be U+0003, which is
//! control-C's too. `keymap` reads the U+2028 it types as control-return;
//! with shift or option it stays plain enter.
//!
//! On an iPad the view lists no key commands, so nothing changes there:
//! these keys already arrive as presses.

#![allow(unsafe_code, reason = "creates UIKeyCommands through objc2")]

use gpui::{Keystroke, Modifiers};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_foundation::{NSArray, NSProcessInfo, NSString};
use objc2_ui_kit::{UIKeyCommand, UIKeyModifierFlags, UIKeyboardHIDUsage};

use super::keymap::{self, KeyEvent};
use super::view_class::GPUITextInputView;

/// The letters AppKit's standard key bindings take with only control held
/// (`StandardKeyBinding.dict` on macOS 26): control-A, B, D, E, F, H, K, L,
/// N, O, P, T, V and Y. Unbound control letters such as control-C reach the
/// view as `insertText:` with the control character, which `editing`
/// already turns into the key.
pub(super) const LETTERS: [char; 14] = [
    'a', 'b', 'd', 'e', 'f', 'h', 'k', 'l', 'n', 'o', 'p', 't', 'v', 'y',
];

/// The return key as a key command's input.
const RETURN: &str = "\r";

/// The action of the key commands.
pub(super) fn action() -> Sel {
    sel!(herdrControlKey:)
}

/// Whether this is an iPad app running on a Mac, where AppKit's key
/// bindings apply.
pub(super) fn on_mac() -> bool {
    NSProcessInfo::processInfo().isiOSAppOnMac()
}

/// The control character for a key command's input, a lowercase letter.
pub(super) fn control_character(input: &str) -> Option<char> {
    let mut chars = input.chars();
    let (Some(letter), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if !LETTERS.contains(&letter) {
        return None;
    }
    char::from_u32(u32::from(letter) - u32::from('a') + 1)
}

/// The key a key command stands for. Return is built as its press would be,
/// with the command's modifiers: as a control character it is plain enter,
/// which would submit the line.
pub(super) fn command_keystroke(input: &str, flags: UIKeyModifierFlags) -> Option<Keystroke> {
    if input == RETURN {
        return keymap::keystroke(&KeyEvent {
            usage: UIKeyboardHIDUsage::KeyboardReturnOrEnter,
            characters: input,
            unmodified: input,
            flags,
        });
    }
    keymap::control_keystroke(&control_character(input)?.to_string())
}

/// The key that the key command for a press of `key` sends, or `None` for a
/// press without one. It can be another key: control-H sends backspace.
pub(super) fn command_for(key: &Keystroke) -> Option<Keystroke> {
    let Modifiers {
        control,
        alt,
        shift,
        platform,
        function,
    } = key.modifiers;
    if platform || function {
        return None;
    }
    if key.key == "enter" {
        let listed = if control { !alt } else { alt || shift };
        return listed.then(|| key.clone());
    }
    if !control || alt || shift {
        return None;
    }
    keymap::control_keystroke(&control_character(&key.key)?.to_string())
}

/// The key commands for [`LETTERS`] with control, then for return with
/// control, control-shift, shift, option and option-shift, or none off a Mac.
pub(super) fn key_commands(
    mac: bool,
    mtm: MainThreadMarker,
) -> Option<Retained<NSArray<UIKeyCommand>>> {
    if !mac {
        return None;
    }
    let control = UIKeyModifierFlags::Control;
    let shift = UIKeyModifierFlags::Shift;
    let option = UIKeyModifierFlags::Alternate;
    let returns = [control, control | shift, shift, option, option | shift];
    let commands: Vec<_> = LETTERS
        .iter()
        .map(|letter| (letter.to_string(), control))
        .chain(returns.map(|flags| (RETURN.to_owned(), flags)))
        .map(|(input, flags)| {
            // SAFETY: the action takes the sender and returns nothing, as
            // the text input view's `herdrControlKey:` does.
            let command = unsafe {
                UIKeyCommand::keyCommandWithInput_modifierFlags_action(
                    &NSString::from_str(&input),
                    flags,
                    action(),
                    mtm,
                )
            };
            command.setWantsPriorityOverSystemBehavior(true);
            // The chord names the key as typed on the US layout, as GPUI's
            // bindings do, so UIKit must not remap it.
            command.setAllowsAutomaticLocalization(false);
            command
        })
        .collect();
    Some(NSArray::from_retained_slice(&commands))
}

impl GPUITextInputView {
    /// UIKit performed a key command: the press reached GPUI, which declined
    /// it, went to UIKit first while composing, or never reached this view.
    pub(super) fn control_key(&self, sender: Option<&AnyObject>) {
        let keystroke = sender
            .and_then(|sender| sender.downcast_ref::<UIKeyCommand>())
            .and_then(|command| {
                let input = command.input()?.to_string();
                command_keystroke(&input, command.modifierFlags())
            });
        if let Some(keystroke) = keystroke {
            self.run_waiting_keys();
            self.insert_key(keystroke);
        }
    }
}
