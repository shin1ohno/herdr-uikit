//! Caret and deletion keys that waited their turn (`key_queue`) and that GPUI
//! declined. UIKit handles such a key when it gets the press at once, but not
//! later, so the view moves the caret or deletes by itself.
//!
//! The rules are UIKit's own for this view, as observed on a Mac (macOS 27.3)
//! and repeated in `tests/key_order/caret.rs`. Lines and words come from the
//! view's tokenizer, as they do for UIKit.

use std::ops::Range;

use gpui::{Keystroke, Modifiers};
use objc2::{DefinedClass, MainThreadOnly};
use objc2_ui_kit::{
    UITextGranularity, UITextInput, UITextInputTokenizer, UITextLayoutDirection,
    UITextStorageDirection,
};

use super::positions::{self, TextPosition};
use super::utf16;
use super::view_class::GPUITextInputView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Character,
    Word,
    Line,
    /// The same place one line up or down.
    Row,
    Paragraph,
    Document,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Move,
    Extend,
    Delete,
}

/// What a key asks for: the edit, its size, and the visual direction.
fn caret_edit(keystroke: &Keystroke) -> Option<(Edit, Unit, UITextLayoutDirection)> {
    let Modifiers {
        control,
        alt,
        shift,
        platform,
        ..
    } = keystroke.modifiers;
    let key = keystroke.key.as_str();
    let moved = if shift { Edit::Extend } else { Edit::Move };
    // With Control only Home and End did anything, as with Command.
    if matches!(key, "home" | "end") {
        let direction = if key == "home" {
            UITextLayoutDirection::Left
        } else {
            UITextLayoutDirection::Right
        };
        return (control != platform && !alt).then_some((moved, Unit::Line, direction));
    }
    if control || (alt && platform) {
        return None;
    }
    let sized = |plain, option, command| {
        if platform {
            command
        } else if alt {
            option
        } else {
            plain
        }
    };
    let across = sized(Unit::Character, Unit::Word, Unit::Line);
    let down = sized(Unit::Row, Unit::Paragraph, Unit::Document);
    match key {
        "left" => Some((moved, across, UITextLayoutDirection::Left)),
        "right" => Some((moved, across, UITextLayoutDirection::Right)),
        "up" => Some((moved, down, UITextLayoutDirection::Up)),
        "down" => Some((moved, down, UITextLayoutDirection::Down)),
        "backspace" => Some((Edit::Delete, across, UITextLayoutDirection::Left)),
        "delete" if !platform => Some((Edit::Delete, across, UITextLayoutDirection::Right)),
        _ => None,
    }
}

impl GPUITextInputView {
    /// Does what UIKit does with `keystroke` outside a composition. Returns
    /// whether it is a caret or deletion key, which repeats while held.
    pub(super) fn caret_key(&self, keystroke: &Keystroke) -> bool {
        let Some((edit, unit, direction)) = caret_edit(keystroke) else {
            return false;
        };
        let before = self.read_snapshot();
        let Some((selection, _)) = before.selection.clone() else {
            return false;
        };
        // An arrow is visual. The other keys mean the text's own direction.
        let direction = match keystroke.key.as_str() {
            "left" | "right" => self.logical(direction),
            _ => direction,
        };
        let back = matches!(
            direction,
            UITextLayoutDirection::Left | UITextLayoutDirection::Up
        );
        // The end Shift moved last moves again; otherwise the nearer end.
        let moving = self
            .ivars()
            .extended
            .take()
            .filter(|(range, _)| *range == selection)
            .map(|(_, moving)| moving);
        let edge = if back { selection.start } else { selection.end };
        let from = moving.unwrap_or(edge);
        match edit {
            Edit::Move if unit == Unit::Character && !selection.is_empty() => {
                self.set_selection(edge..edge);
            }
            Edit::Move => {
                if let Some(to) = self.caret_target(unit, direction, back, from) {
                    self.set_selection(to..to);
                }
            }
            Edit::Extend => {
                if let Some(to) = self.caret_target(unit, direction, back, from) {
                    let anchor = if from == selection.start {
                        selection.end
                    } else {
                        selection.start
                    };
                    let range = utf16::between(anchor, to);
                    self.set_selection(range.clone());
                    self.ivars().extended.replace(Some((range, to)));
                }
            }
            // Deletes a whole character, also inside the handler's own rules.
            Edit::Delete if unit == Unit::Character && back => self.delete_backward(),
            Edit::Delete => {
                let range = if selection.is_empty() {
                    self.deletion(unit, back, from)
                } else {
                    selection
                };
                if !range.is_empty() {
                    self.set_selection(range);
                    self.delete_backward();
                }
            }
        }
        // UIKit did not make this change, so its input delegate hears of it.
        self.refresh_snapshot();
        let change = self.ivars().snapshot.borrow().change_since(&before);
        self.notify(change);
        true
    }

    fn set_selection(&self, range: Range<usize>) {
        self.with_handler(|handler| handler.set_selected_text_range(range));
    }

    fn caret_target(
        &self,
        unit: Unit,
        direction: UITextLayoutDirection,
        back: bool,
        from: usize,
    ) -> Option<usize> {
        match unit {
            Unit::Character | Unit::Row => self.position_in_direction(from, direction, 1),
            Unit::Word => Some(self.word_end(from, back)),
            Unit::Line => {
                // Where UIKit already sees the line's start or end.
                let reached = if back {
                    UITextGranularity::Paragraph
                } else {
                    UITextGranularity::Line
                };
                if self.at_boundary(from, reached, back) {
                    return Some(from);
                }
                self.boundary(from, UITextGranularity::Line, back)
            }
            Unit::Paragraph => self.boundary(from, UITextGranularity::Paragraph, back),
            Unit::Document if back => Some(0),
            Unit::Document => Some(self.read_snapshot().document_len()),
        }
    }

    /// What a deletion key removes beside an empty selection at `from`.
    fn deletion(&self, unit: Unit, back: bool, from: usize) -> Range<usize> {
        let to = match unit {
            Unit::Word => Some(self.word_end(from, back)),
            Unit::Line => self.boundary(from, UITextGranularity::Line, back),
            _ => self.next_character(from),
        };
        utf16::between(from, to.unwrap_or(from))
    }

    /// The end of the character after `from`, which can be two units long.
    fn next_character(&self, from: usize) -> Option<usize> {
        let end = self.read_snapshot().document_len().min(from + 2);
        if end <= from {
            return None;
        }
        // Text cut inside the character after next may not be readable.
        let units = self
            .text_in_range(from..end)
            .and_then(|text| text.chars().next())
            .map_or(1, char::len_utf16);
        Some(from + units)
    }

    /// The start of a word when going `back`, the end of one otherwise. The
    /// tokenizer also stops at the other side of the space between two words.
    fn word_end(&self, from: usize, back: bool) -> usize {
        let mut at = from;
        while let Some(next) = self.boundary(at, UITextGranularity::Word, back) {
            let onward = if back { next < at } else { next > at };
            if !onward {
                break;
            }
            at = next;
            if self.at_boundary(at, UITextGranularity::Word, back) {
                break;
            }
        }
        at
    }

    fn boundary(&self, from: usize, unit: UITextGranularity, back: bool) -> Option<usize> {
        let position = TextPosition::position(self.mtm(), from);
        self.tokenizer()
            .positionFromPosition_toBoundary_inDirection(&position, unit, storage(back))
            .and_then(|position| positions::offset(&position))
    }

    fn at_boundary(&self, at: usize, unit: UITextGranularity, back: bool) -> bool {
        let position = TextPosition::position(self.mtm(), at);
        self.tokenizer()
            .isPosition_atBoundary_inDirection(&position, unit, storage(back))
    }
}

/// The tokenizer's direction through the text.
fn storage(back: bool) -> isize {
    if back {
        UITextStorageDirection::Backward.0
    } else {
        UITextStorageDirection::Forward.0
    }
}
