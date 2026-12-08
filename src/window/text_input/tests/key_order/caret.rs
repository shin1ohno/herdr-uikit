//! Caret and deletion keys GPUI declines. The expected values are what UIKit
//! did with the same press, document and selection on a Mac (macOS 27.3),
//! when it got the press at once.

use std::ops::Range;

use objc2::MainThreadMarker;
use objc2_ui_kit::{UIKeyModifierFlags, UIKeyboardHIDUsage};

use super::{COMMAND, CONTROL, NONE, OPTION, Rig, SHIFT, native::Mac, record, run_main_queue};

const TEXT: &str = "one two\nthree four five\nsix";

/// The selections each row below starts from.
const STARTS: [Range<usize>; 7] = [16..16, 15..17, 14..14, 18..18, 0..0, 27..27, 8..8];

/// The selection after each key.
const MOVES: [(&str, [Range<usize>; 7]); 24] = [
    ("left", [15..15, 15..15, 13..13, 17..17, 0..0, 26..26, 7..7]),
    (
        "shift-left",
        [15..16, 14..17, 13..14, 17..18, 0..0, 26..27, 7..8],
    ),
    (
        "alt-left",
        [14..14, 14..14, 8..8, 14..14, 0..0, 24..24, 4..4],
    ),
    (
        "alt-shift-left",
        [14..16, 14..17, 8..14, 14..18, 0..0, 24..27, 4..8],
    ),
    (
        "cmd-left",
        [14..14, 14..14, 8..8, 14..14, 0..0, 24..24, 8..8],
    ),
    (
        "cmd-shift-left",
        [14..16, 14..17, 8..14, 14..18, 0..0, 24..27, 8..8],
    ),
    (
        "right",
        [17..17, 17..17, 15..15, 19..19, 1..1, 27..27, 9..9],
    ),
    (
        "shift-right",
        [16..17, 15..18, 14..15, 18..19, 0..1, 27..27, 8..9],
    ),
    (
        "alt-right",
        [18..18, 18..18, 18..18, 23..23, 3..3, 27..27, 13..13],
    ),
    (
        "alt-shift-right",
        [16..18, 15..18, 14..18, 18..23, 0..3, 27..27, 8..13],
    ),
    (
        "cmd-right",
        [19..19, 19..19, 14..14, 19..19, 4..4, 27..27, 8..8],
    ),
    (
        "cmd-shift-right",
        [16..19, 15..19, 14..14, 18..19, 0..4, 27..27, 8..8],
    ),
    ("up", [0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0]),
    ("shift-up", [0..16, 0..17, 0..14, 0..18, 0..0, 0..27, 0..8]),
    ("alt-up", [8..8, 8..8, 8..8, 8..8, 0..0, 24..24, 0..0]),
    (
        "alt-shift-up",
        [8..16, 8..17, 8..14, 8..18, 0..0, 24..27, 0..8],
    ),
    ("cmd-up", [0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0]),
    (
        "cmd-shift-up",
        [0..16, 0..17, 0..14, 0..18, 0..0, 0..27, 0..8],
    ),
    (
        "down",
        [27..27, 27..27, 27..27, 27..27, 27..27, 27..27, 27..27],
    ),
    (
        "shift-down",
        [16..27, 15..27, 14..27, 18..27, 0..27, 27..27, 8..27],
    ),
    (
        "alt-down",
        [24..24, 24..24, 24..24, 24..24, 8..8, 27..27, 24..24],
    ),
    (
        "alt-shift-down",
        [16..24, 15..24, 14..24, 18..24, 0..8, 27..27, 8..24],
    ),
    (
        "cmd-down",
        [27..27, 27..27, 27..27, 27..27, 27..27, 27..27, 27..27],
    ),
    (
        "cmd-shift-down",
        [16..27, 15..27, 14..27, 18..27, 0..27, 27..27, 8..27],
    ),
];

/// The text each key removes; an empty range removes nothing.
const DELETIONS: [(&str, [Range<usize>; 7]); 6] = [
    (
        "alt-backspace",
        [14..16, 15..17, 8..14, 14..18, 0..0, 24..27, 4..8],
    ),
    (
        "cmd-backspace",
        [14..16, 15..17, 8..14, 14..18, 0..0, 24..27, 4..8],
    ),
    ("delete", [16..17, 15..17, 14..15, 18..19, 0..1, 0..0, 8..9]),
    (
        "shift-delete",
        [16..17, 15..17, 14..15, 18..19, 0..1, 0..0, 8..9],
    ),
    (
        "alt-delete",
        [16..18, 15..17, 14..18, 18..23, 0..3, 0..0, 8..13],
    ),
    ("cmd-delete", [0..0, 0..0, 0..0, 0..0, 0..0, 0..0, 0..0]),
];

/// The key and modifiers of a name as GPUI writes it.
fn chord(name: &str) -> (UIKeyboardHIDUsage, UIKeyModifierFlags) {
    let mut flags = NONE;
    let mut usage = None;
    for part in name.split('-') {
        match part {
            "ctrl" => flags |= CONTROL,
            "alt" => flags |= OPTION,
            "cmd" => flags |= COMMAND,
            "shift" => flags |= SHIFT,
            "left" => usage = Some(UIKeyboardHIDUsage::KeyboardLeftArrow),
            "right" => usage = Some(UIKeyboardHIDUsage::KeyboardRightArrow),
            "up" => usage = Some(UIKeyboardHIDUsage::KeyboardUpArrow),
            "down" => usage = Some(UIKeyboardHIDUsage::KeyboardDownArrow),
            "home" => usage = Some(UIKeyboardHIDUsage::KeyboardHome),
            "end" => usage = Some(UIKeyboardHIDUsage::KeyboardEnd),
            "backspace" => usage = Some(UIKeyboardHIDUsage::KeyboardDeleteOrBackspace),
            "delete" => usage = Some(UIKeyboardHIDUsage::KeyboardDeleteForward),
            _ => panic!("unknown key {name}"),
        }
    }
    let Some(usage) = usage else {
        panic!("no key in {name}");
    };
    (usage, flags)
}

/// The document after `names` were typed and declined, as text and selection.
fn declined(
    mtm: MainThreadMarker,
    text: &str,
    start: Range<usize>,
    names: &[&str],
) -> (String, Range<usize>) {
    let _mac = Mac::new(mtm);
    let mut result = None;
    record(mtm, text, start, false, |rig| {
        for name in names {
            let (usage, flags) = chord(name);
            rig.tap(usage, flags);
        }
        run_main_queue();
        let document = rig.document.borrow();
        result = Some((document.string(), document.selection.clone()));
    });
    result.unwrap_or_else(|| panic!("the check ran"))
}

fn compare(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

pub(super) fn declined_keys_move_the_caret(mtm: MainThreadMarker) {
    let mut wrong = Vec::new();
    let mut check = |name: &str, start: &Range<usize>, expected: &Range<usize>| {
        let (text, selection) = declined(mtm, TEXT, start.clone(), &[name]);
        if text != TEXT || selection != *expected {
            wrong.push(format!(
                "{name} from {start:?}: {selection:?}, not {expected:?}"
            ));
        }
    };
    for (name, expected) in &MOVES {
        for (start, expected) in STARTS.iter().zip(expected) {
            check(name, start, expected);
            // Home and End with Command or Control are the line's ends.
            let line = match *name {
                "cmd-left" => ["cmd-home", "ctrl-home"],
                "cmd-right" => ["cmd-end", "ctrl-end"],
                "cmd-shift-left" => ["cmd-shift-home", "ctrl-shift-home"],
                "cmd-shift-right" => ["cmd-shift-end", "ctrl-shift-end"],
                _ => continue,
            };
            for name in line {
                check(name, start, expected);
            }
        }
    }
    compare(wrong);
}

pub(super) fn declined_keys_delete(mtm: MainThreadMarker) {
    let mut wrong = Vec::new();
    for (name, removed) in &DELETIONS {
        for (start, removed) in STARTS.iter().zip(removed) {
            let (text, selection) = declined(mtm, TEXT, start.clone(), &[name]);
            let mut expected = TEXT.to_owned();
            expected.replace_range(removed.clone(), "");
            let caret = if removed.is_empty() {
                start.clone()
            } else {
                removed.start..removed.start
            };
            if text != expected || selection != caret {
                wrong.push(format!("{name} from {start:?}: {text:?} {selection:?}"));
            }
        }
    }
    // A character outside the basic plane goes whole.
    let (text, selection) = declined(mtm, "a𠮷b", 1..1, &["delete"]);
    if text != "ab" || selection != (1..1) {
        wrong.push(format!("delete before 𠮷: {text:?} {selection:?}"));
    }
    compare(wrong);
}

pub(super) fn shift_extends_from_the_moving_end(mtm: MainThreadMarker) {
    let mut wrong = Vec::new();
    for (first, then, expected) in [
        ("shift-right", "shift-left", 16..17),
        ("shift-right", "shift-right", 16..19),
        ("shift-right", "left", 16..16),
        ("shift-right", "right", 18..18),
        ("shift-right", "alt-shift-left", 14..16),
        ("shift-right", "alt-shift-right", 16..23),
        ("shift-right", "alt-right", 23..23),
        ("shift-left", "shift-left", 13..16),
        ("shift-left", "shift-right", 15..16),
        ("shift-left", "left", 14..14),
        ("shift-left", "right", 16..16),
        ("shift-left", "alt-shift-left", 8..16),
        ("shift-left", "alt-shift-right", 16..18),
        ("shift-left", "alt-left", 8..8),
    ] {
        let (_, selection) = declined(mtm, TEXT, 16..16, &[first, first, then]);
        if selection != expected {
            wrong.push(format!(
                "{first} twice, {then}: {selection:?}, not {expected:?}"
            ));
        }
    }
    compare(wrong);
}

/// UIKit repeated a declined caret key on its own, so GPUI is not offered the
/// key again while it is held.
pub(super) fn a_held_declined_key_repeats_without_gpui(mtm: MainThreadMarker) {
    let _mac = Mac::new(mtm);
    let left = UIKeyboardHIDUsage::KeyboardLeftArrow;
    let caret = |rig: &Rig| rig.document.borrow().selection.start;
    let entries = record(mtm, TEXT, 16..16, false, |rig| {
        rig.began(left, NONE);
        run_main_queue();
        assert!(rig.repeating());
        assert_eq!(caret(rig), 15);
        assert!(rig.view().repeat_once());
        assert_eq!(caret(rig), 14);
        rig.ended(left, NONE);
        assert!(!rig.repeating());
    });
    assert_eq!(entries, ["down left", "up left"]);
}
