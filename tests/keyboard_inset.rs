//! Host tests for which undocked keyboards take a bottom inset (std only).
//! The frames are the ones the iPadOS 27.2 Simulator's keyboard frame
//! notification reported on an iPad mini (A20 Pro) in portrait, 756 x 1158
//! points with a 20 pt bottom safe area (yebisu#277 runs 1 and 2: split with
//! `setSplit:YES animated:YES`, unsplit, moved up, floating), and in
//! landscape (yebisu#276, `LANDSCAPE_*`).
#[allow(dead_code)]
#[path = "../src/window/keyboard_placement.rs"]
mod keyboard_placement;

#[path = "../src/window/keyboard_inset.rs"]
mod keyboard_inset;

use keyboard_inset::{
    NEAR_BOTTOM_GAP, OFF_SCREEN_HOLD_SECS, ROW_ON_KEYBOARD_GAP, accessory_inset, holds_inset,
    near_bottom, near_bottom_inset, row_alone_at_bottom,
};
use keyboard_placement::{KeyboardPlacement, placement};

const SCREEN: (f64, f64, f64, f64) = (0.0, 0.0, 756.0, 1158.0);
const DOCKED: (f64, f64, f64, f64) = (0.0, 818.0, 756.0, 340.0);
const SPLIT: (f64, f64, f64, f64) = (0.0, 811.0, 756.0, 336.0);
const UNSPLIT: (f64, f64, f64, f64) = (0.0, 807.0, 756.0, 340.0);
const MOVED_UP: (f64, f64, f64, f64) = (0.0, 558.0, 756.0, 340.0);
const FLOATING: (f64, f64, f64, f64) = (210.0, 655.0, 334.0, 236.5);
/// The frame a split keyboard's notification briefly moves to.
const SPLIT_OFF_SCREEN: (f64, f64, f64, f64) = (0.0, 1158.0, 756.0, 336.0);

#[test]
fn a_split_or_just_unsplit_keyboard_at_the_bottom_covers_the_last_lines() {
    for keyboard in [SPLIT, UNSPLIT] {
        // The placement stays Undocked (11 pt above the bottom edge).
        assert_eq!(placement(SCREEN, keyboard), KeyboardPlacement::Undocked);
        assert!(near_bottom(SCREEN, keyboard), "{keyboard:?}");
    }
    // The window ends above the keyboard: its overlap, the gap included.
    assert_eq!(near_bottom_inset(SCREEN, SPLIT), 347.0);
    assert_eq!(near_bottom_inset(SCREEN, UNSPLIT), 351.0);
}

#[test]
fn a_keyboard_moved_up_keeps_the_window_as_it_is() {
    assert_eq!(placement(SCREEN, MOVED_UP), KeyboardPlacement::Undocked);
    assert!(!near_bottom(SCREEN, MOVED_UP));
}

/// The iPad mini (A20 Pro) Simulator in landscape, 1158 x 756 points
/// (yebisu#276): a split keyboard, and one just unsplit, ends 89 pt above the
/// screen's bottom edge, both without an accessory row (run r26) and under
/// yebisu's row, which its frame then leaves out (runs r28 and r29).
const LANDSCAPE: (f64, f64, f64, f64) = (0.0, 0.0, 1158.0, 756.0);
const LANDSCAPE_SPLIT: (f64, f64, f64, f64) = (0.0, 328.0, 1158.0, 339.0);
const LANDSCAPE_SPLIT_UNDER_ROW: (f64, f64, f64, f64) = (0.0, 383.0, 1158.0, 284.0);
const LANDSCAPE_UNSPLIT_UNDER_ROW: (f64, f64, f64, f64) = (0.0, 280.0, 1158.0, 387.0);
const LANDSCAPE_ROW_ON_SPLIT: (f64, f64, f64, f64) = (0.0, 335.0, 1158.0, 48.0);

#[test]
fn a_split_or_just_unsplit_keyboard_in_landscape_covers_the_last_lines() {
    for keyboard in [
        LANDSCAPE_SPLIT,
        LANDSCAPE_SPLIT_UNDER_ROW,
        LANDSCAPE_UNSPLIT_UNDER_ROW,
    ] {
        assert_eq!(placement(LANDSCAPE, keyboard), KeyboardPlacement::Undocked);
        assert!(near_bottom(LANDSCAPE, keyboard), "{keyboard:?}");
    }
    // The window ends above the keyboard, the 89 pt gap under it included.
    assert_eq!(near_bottom_inset(LANDSCAPE, LANDSCAPE_SPLIT), 428.0);
    assert_eq!(
        near_bottom_inset(LANDSCAPE, LANDSCAPE_UNSPLIT_UNDER_ROW),
        476.0
    );
    let split = near_bottom_inset(LANDSCAPE, LANDSCAPE_SPLIT_UNDER_ROW);
    assert_eq!(split, 373.0);
    // And above the row on it (run r29: inset 421, the terminal 253 pt).
    assert_eq!(
        accessory_inset(LANDSCAPE, LANDSCAPE, LANDSCAPE_ROW_ON_SPLIT, split),
        421.0
    );
}

#[test]
fn docked_and_floating_keyboards_are_not_near_bottom_undocked() {
    // A docked keyboard keeps its own inset (its overlap, 340 pt;
    // `layout/keyboard_geometry/tests.rs`).
    assert_eq!(placement(SCREEN, DOCKED), KeyboardPlacement::Docked);
    assert!(!near_bottom(SCREEN, DOCKED));
    assert_eq!(placement(SCREEN, FLOATING), KeyboardPlacement::Floating);
    assert!(!near_bottom(SCREEN, FLOATING));
    // Dragged against the bottom-left corner, it still floats.
    let cornered = (0.0, 1158.0 - 236.5, 334.0, 236.5);
    assert_eq!(placement(SCREEN, cornered), KeyboardPlacement::Floating);
    assert!(!near_bottom(SCREEN, cornered));
    // Hidden frames are not near the bottom either.
    for hidden in [
        SPLIT_OFF_SCREEN,
        (0.0, 0.0, 0.0, 0.0),
        (0.0, 1158.0, 756.0, 0.0),
    ] {
        assert!(!near_bottom(SCREEN, hidden), "{hidden:?}");
    }
}

#[test]
fn the_gap_threshold_is_inclusive() {
    let ending_at = |gap: f64| (0.0, 1158.0 - gap - 336.0, 756.0, 336.0);
    assert!(near_bottom(SCREEN, ending_at(NEAR_BOTTOM_GAP)));
    assert!(!near_bottom(SCREEN, ending_at(NEAR_BOTTOM_GAP + 0.5)));
    // Between the landscape split's 89 pt (the larger measured gap; portrait
    // splits leave 11 pt) and the 260 pt of one moved up in portrait.
    const { assert!(NEAR_BOTTOM_GAP > 89.0 && NEAR_BOTTOM_GAP < 260.0) };
}

#[test]
fn the_screen_origin_is_respected() {
    let screen = (100.0, 50.0, 756.0, 1158.0);
    let split = (100.0, 861.0, 756.0, 336.0);
    assert!(near_bottom(screen, split));
    assert_eq!(near_bottom_inset(screen, split), 347.0);
    assert!(!near_bottom(screen, (100.0, 608.0, 756.0, 340.0)));
}

#[test]
fn the_inset_is_the_views_own() {
    // A Stage Manager window ending above the keyboard's bottom edge.
    let window = (80.0, 120.0, 600.0, 900.0);
    assert_eq!(near_bottom_inset(window, SPLIT), 1020.0 - 811.0);
    // One ending above the keyboard's top edge is not covered.
    assert_eq!(near_bottom_inset((80.0, 120.0, 600.0, 600.0), SPLIT), 0.0);
    // A keyboard that misses the window horizontally covers nothing.
    assert_eq!(near_bottom_inset((800.0, 0.0, 300.0, 1158.0), SPLIT), 0.0);
    // Never more than the window's height.
    assert_eq!(near_bottom_inset((0.0, 900.0, 756.0, 200.0), SPLIT), 200.0);
    assert_eq!(near_bottom_inset(SCREEN, (0.0, 811.0, 756.0, 0.0)), 0.0);
}

#[test]
fn a_split_keyboards_moment_off_screen_holds_the_inset() {
    // While split, the notification moves the keyboard below the screen and
    // the keyboard's frame comes back 0.25-0.27 s later.
    assert!(holds_inset(SCREEN, SPLIT, SPLIT_OFF_SCREEN));
    assert!(holds_inset(SCREEN, UNSPLIT, (0.0, 1158.0, 756.0, 340.0)));
    // Longer than the measured 0.27 s, short enough that a real hide stays
    // prompt.
    const { assert!(OFF_SCREEN_HOLD_SECS > 0.27 && OFF_SCREEN_HOLD_SECS <= 1.0) };
}

#[test]
fn other_frames_change_the_inset_at_once() {
    // A docked, moved-up or floating keyboard hides as before.
    for previous in [DOCKED, MOVED_UP, FLOATING, (0.0, 0.0, 0.0, 0.0)] {
        assert!(
            !holds_inset(SCREEN, previous, SPLIT_OFF_SCREEN),
            "{previous:?}"
        );
    }
    // From a near-bottom keyboard, only a full-width frame below the screen
    // waits: not an empty or zero-tall frame, not a narrower one, and not
    // another frame on screen.
    for end in [
        (0.0, 0.0, 0.0, 0.0),
        (0.0, 1158.0, 756.0, 0.0),
        (210.0, 1158.0, 334.0, 236.5),
        (f64::NAN, 1158.0, 756.0, 336.0),
        SPLIT,
        UNSPLIT,
        MOVED_UP,
        DOCKED,
        FLOATING,
    ] {
        assert!(!holds_inset(SCREEN, SPLIT, end), "{end:?}");
    }
}

/// The accessory row (48 pt) where UIKit puts it: at the screen's bottom
/// edge below a floating keyboard, and on top of a docked, split or moved-up
/// keyboard.
const ROW_FLOATING: (f64, f64, f64, f64) = (0.0, 1110.0, 756.0, 48.0);
const ROW_ON_DOCKED: (f64, f64, f64, f64) = (0.0, 770.0, 756.0, 48.0);
const ROW_ON_SPLIT: (f64, f64, f64, f64) = (0.0, 763.0, 756.0, 48.0);
const ROW_ON_MOVED_UP: (f64, f64, f64, f64) = (0.0, 510.0, 756.0, 48.0);
/// The bottom safe area, the inset a floating or moved-up keyboard leaves.
const SAFE_BOTTOM: f64 = 20.0;

#[test]
fn a_row_below_a_floating_keyboard_takes_its_height() {
    assert_eq!(
        accessory_inset(SCREEN, SCREEN, ROW_FLOATING, SAFE_BOTTOM),
        48.0
    );
    // Also with no keyboard inset at all (a hardware keyboard's row).
    assert_eq!(accessory_inset(SCREEN, SCREEN, ROW_FLOATING, 0.0), 48.0);
}

#[test]
fn a_row_on_a_keyboard_that_takes_an_inset_adds_its_height() {
    // A keyboard frame that leaves the row out: the row sits on its top.
    let docked = SCREEN.3 - DOCKED.1;
    assert_eq!(
        accessory_inset(SCREEN, SCREEN, ROW_ON_DOCKED, docked),
        388.0
    );
    let split = near_bottom_inset(SCREEN, SPLIT);
    assert_eq!(accessory_inset(SCREEN, SCREEN, ROW_ON_SPLIT, split), 395.0);
    // A keyboard frame that already holds the row: no more than its own.
    assert!(accessory_inset(SCREEN, SCREEN, ROW_ON_DOCKED, 388.0) <= 388.0);
}

#[test]
fn a_row_on_a_keyboard_moved_up_keeps_the_window_as_it_is() {
    assert_eq!(
        accessory_inset(SCREEN, SCREEN, ROW_ON_MOVED_UP, SAFE_BOTTOM),
        0.0
    );
    // Just beyond the on-keyboard gap is not on the keyboard.
    let off = (0.0, 770.0 - ROW_ON_KEYBOARD_GAP - 1.0, 756.0, 48.0);
    assert_eq!(accessory_inset(SCREEN, SCREEN, off, 340.0), 0.0);
}

#[test]
fn a_narrow_or_empty_row_takes_nothing() {
    assert_eq!(
        accessory_inset(SCREEN, SCREEN, (100.0, 1110.0, 556.0, 48.0), SAFE_BOTTOM),
        0.0
    );
    assert_eq!(
        accessory_inset(SCREEN, SCREEN, (0.0, 1158.0, 756.0, 0.0), SAFE_BOTTOM),
        0.0
    );
    assert_eq!(
        accessory_inset(SCREEN, SCREEN, (0.0, f64::NAN, 756.0, 48.0), SAFE_BOTTOM),
        0.0
    );
}

#[test]
fn a_row_inset_is_the_views_own() {
    // A window whose bottom is 100 pt above the screen's (Stage Manager).
    let view = (0.0, 0.0, 756.0, 1058.0);
    assert_eq!(
        accessory_inset(SCREEN, view, ROW_FLOATING, SAFE_BOTTOM),
        0.0
    );
    let tall_row = (0.0, 1010.0, 756.0, 148.0);
    assert_eq!(accessory_inset(SCREEN, view, tall_row, SAFE_BOTTOM), 48.0);
}

/// The row alone on the screen's bottom edge means a floating keyboard: on
/// the iPad Pro 13-inch (M5) Simulator, 1032 x 1376, the row sat at
/// (0, 1328, 1032, 48) while the last frame notification was the docked
/// keyboard's (yebisu#276 run r19). Above a docked, split or moved-up
/// keyboard it is not on the edge.
#[test]
fn only_a_row_on_the_bottom_edge_is_alone() {
    let pro13 = (0.0, 0.0, 1032.0, 1376.0);
    assert!(row_alone_at_bottom(pro13, (0.0, 1328.0, 1032.0, 48.0)));
    assert!(row_alone_at_bottom(SCREEN, ROW_FLOATING));
    for row in [ROW_ON_DOCKED, ROW_ON_SPLIT, ROW_ON_MOVED_UP] {
        assert!(!row_alone_at_bottom(SCREEN, row), "{row:?}");
    }
    assert!(!row_alone_at_bottom(SCREEN, (100.0, 1110.0, 556.0, 48.0)));
    assert!(!row_alone_at_bottom(SCREEN, (0.0, 1158.0, 756.0, 0.0)));
    assert!(!row_alone_at_bottom(SCREEN, (0.0, f64::NAN, 756.0, 48.0)));
}
