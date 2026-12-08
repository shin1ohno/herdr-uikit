//! Keys that arrive while a composition is open, through the handler and
//! through a real text input view.
#![allow(
    unsafe_code,
    reason = "a Mach-O test initializer exercises UIKit on the main thread before libtest starts workers"
)]

use std::sync::atomic::{AtomicU8, Ordering};

use objc2::MainThreadMarker;
use objc2_foundation::{NSRange, NSString};
use objc2_ui_kit::{UIKeyInput, UIKeyModifierFlags, UITextInput};

use super::*;
use crate::window::input_target::InputTarget;
use crate::window::text_input::{TextInputView, control_keys, keymap};

static RESULT: AtomicU8 = AtomicU8::new(0);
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
    let result = std::panic::catch_unwind(|| objc2::rc::autoreleasepool(|_| exercise(mtm)));
    RESULT.store(if result.is_ok() { 1 } else { 2 }, Ordering::Release);
}

/// Control-return on a Mac as the line separator AppKit types, and every
/// return key command's action.
fn exercise(mtm: MainThreadMarker) {
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|_, _| Terminal::default());
    let handler = cx.update(|window, cx| {
        PlatformInputHandler::new(
            window.to_async(cx),
            Box::new(ElementInputHandler::new(Bounds::default(), entity.clone())),
        )
    });
    let input = TextInputView::new(mtm, InputTarget::with_test_handler(handler));
    let view = input.current();
    let compose =
        || view.setMarkedText_selectedRange(Some(&NSString::from_str("日本")), NSRange::new(2, 0));

    compose();
    view.insertText(&NSString::from_str("\u{2028}"));
    let commits = entity.read_with(cx, |view, _| view.commits.clone());
    assert_eq!(commits, ["日本"], "control-return confirms the composition");
    view.insertText(&NSString::from_str("\u{2028}"));
    let commits = entity.read_with(cx, |view, _| view.commits.clone());
    assert_eq!(commits, ["日本"], "control-return types nothing");
    view.insertText(&NSString::from_str("a\u{2028}b"));
    let commits = entity.read_with(cx, |view, _| view.commits.clone());
    assert_eq!(commits, ["日本", "a\u{2028}b"], "longer text stays text");

    let Some(commands) = control_keys::key_commands(true, mtm) else {
        panic!("a Mac lists key commands");
    };
    let mut returns = 0;
    for command in commands.iter() {
        if command
            .input()
            .is_none_or(|input| input.to_string() != "\r")
        {
            continue;
        }
        returns += 1;
        let before = entity.read_with(cx, |view, _| view.commits.len());
        compose();
        view.control_key(Some(&command));
        view.control_key(Some(&command));
        let commits = entity.read_with(cx, |view, _| view.commits.clone());
        assert_eq!(&commits[before..], ["日本"], "the command confirms once");
    }
    assert_eq!(
        returns, 5,
        "return with control, control-shift, shift, option and option-shift"
    );
}

#[test]
fn modified_return_on_a_text_input_view_confirms_and_types_nothing() {
    assert_eq!(
        RESULT.load(Ordering::Acquire),
        1,
        "the main-thread check failed; its panic is above the test list"
    );
}

#[gpui::test]
fn return_insertion_commits_before_acknowledging_a_forwarded_key(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Terminal::default());
    let mut handler = cx.update(|window, cx| {
        PlatformInputHandler::new(
            window.to_async(cx),
            Box::new(ElementInputHandler::new(Bounds::default(), view.clone())),
        )
    });
    for text in ["\r", "\n"] {
        let key = keymap::control_keystroke(text).unwrap_or_else(|| panic!("return is a key"));
        for forwarded in [false, true] {
            let count = view.read_with(cx, |view, _| view.commits.len());
            handler.replace_and_mark_text_in_range(None, "日本😀", None);
            let dispatch = editing::control_input(&mut handler, &key, forwarded);
            assert_eq!(
                &view.read_with(cx, |view, _| view.commits.clone())[count..],
                &["日本😀"]
            );
            assert!(
                !dispatch,
                "confirming composition must not also submit the terminal line"
            );
            assert_eq!(handler.marked_text_range(), None);
            assert_eq!(
                editing::control_input(&mut handler, &key, forwarded),
                !forwarded
            );
            assert_eq!(view.read_with(cx, |view, _| view.commits.len()), count + 1);
        }
    }
}

#[gpui::test]
fn control_return_insertion_commits_and_only_the_next_one_is_sent(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Terminal::default());
    let mut handler = cx.update(|window, cx| {
        PlatformInputHandler::new(
            window.to_async(cx),
            Box::new(ElementInputHandler::new(Bounds::default(), view.clone())),
        )
    });
    let key =
        keymap::control_keystroke("\u{2028}").unwrap_or_else(|| panic!("control-return is a key"));
    for forwarded in [false, true] {
        let count = view.read_with(cx, |view, _| view.commits.len());
        handler.replace_and_mark_text_in_range(None, "日本😀", None);
        assert!(!editing::control_input(&mut handler, &key, forwarded));
        assert_eq!(handler.marked_text_range(), None);
        // A forwarded press was already offered to GPUI, so it is not sent
        // a second time.
        assert_eq!(
            editing::control_input(&mut handler, &key, forwarded),
            !forwarded
        );
        assert_eq!(
            &view.read_with(cx, |view, _| view.commits.clone())[count..],
            &["日本😀"]
        );
    }
}

#[gpui::test]
fn a_return_command_confirms_and_its_press_sends_no_key(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Terminal::default());
    let mut handler = cx.update(|window, cx| {
        PlatformInputHandler::new(
            window.to_async(cx),
            Box::new(ElementInputHandler::new(Bounds::default(), view.clone())),
        )
    });
    let (shift, option) = (UIKeyModifierFlags::Shift, UIKeyModifierFlags::Alternate);
    for flags in [shift, option, option | shift] {
        let key = control_keys::command_keystroke("\r", flags)
            .unwrap_or_else(|| panic!("return is a key"));
        let count = view.read_with(cx, |view, _| view.commits.len());
        handler.replace_and_mark_text_in_range(None, "日本😀", None);
        // The press went to UIKit, which repeats the command while the key
        // is held.
        for _ in 0..3 {
            assert!(!editing::control_input(&mut handler, &key, true));
        }
        assert_eq!(handler.marked_text_range(), None);
        assert_eq!(
            &view.read_with(cx, |view, _| view.commits.clone())[count..],
            &["日本😀"],
            "{flags:?}"
        );
    }
}

#[gpui::test]
fn escape_insertion_cancels_composition_without_text_or_terminal_escape(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Terminal::default());
    let mut handler = cx.update(|window, cx| {
        PlatformInputHandler::new(
            window.to_async(cx),
            Box::new(ElementInputHandler::new(Bounds::default(), view.clone())),
        )
    });
    let key = keymap::control_keystroke("\u{1b}").unwrap_or_else(|| panic!("escape is a key"));
    for forwarded in [false, true] {
        handler.replace_and_mark_text_in_range(None, "とりけし😀", None);
        assert!(!editing::control_input(&mut handler, &key, forwarded));
        assert_eq!(handler.marked_text_range(), None);
        assert!(view.read_with(cx, |view, _| view.commits.is_empty()));
        assert_eq!(
            editing::control_input(&mut handler, &key, forwarded),
            !forwarded
        );
    }
}
