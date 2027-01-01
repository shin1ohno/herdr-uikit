//! Edits UIKit asks for: typing, deletion, IME composition (marked text),
//! dictation, and selection, applied through GPUI's input handler.
//!
//! UIKit made each of these changes, so none is reported back to its input
//! delegate; the cached state is refreshed instead (see `sync`).

use std::ops::Range;

use gpui::{KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput, PlatformInputHandler};
use objc2::DefinedClass;

use super::keymap;
use super::utf16;
use super::view_class::GPUITextInputView;

impl GPUITextInputView {
    fn trace_composition_callback(&self, operation: &'static str) {
        if std::env::var_os("HERDR_IOS_COMPOSITION_DIAGNOSTICS").is_some() {
            let client = &self.ivars().target.client;
            tracing::debug!(
                client = client.identity,
                retired = !client.live(),
                operation,
                first_responder = self.isFirstResponder(),
                "native text callback origin"
            );
        }
    }

    /// `insertText:` from the software keyboard, a hardware key GPUI did not
    /// handle, or an IME committing its composition.
    pub(super) fn insert_text(&self, text: &str) {
        self.trace_composition_callback("insert_text");
        if keymap::is_lone_control(text) {
            self.insert_control(text);
            return;
        }
        self.with_handler(|handler| handler.replace_text_in_range(None, text));
        self.refresh_snapshot();
    }

    /// Dictation's text is always text, even a single line break.
    pub(super) fn insert_dictation(&self, text: &str) {
        self.trace_composition_callback("insert_dictation");
        self.with_handler(|handler| handler.replace_text_in_range(None, text));
        self.refresh_snapshot();
    }

    /// A lone control character is a key: the software keyboard's return
    /// key reaches a terminal as `enter`.
    fn insert_control(&self, text: &str) {
        if let Some(keystroke) = keymap::control_keystroke(text) {
            self.insert_key(keystroke);
        }
    }

    /// A key UIKit delivered as text or as a key command. A hardware key
    /// that GPUI already declined is not dispatched a second time, and an
    /// unhandled key types nothing, as on macOS.
    pub(super) fn insert_key(&self, keystroke: Keystroke) {
        if keystroke.key == "escape" {
            self.trace_escape("control-insertion");
        }
        let forwarded = self.ivars().keys.borrow().is_forwarded(&keystroke.key);
        let dispatch = self
            .with_handler(|handler| control_input(handler, &keystroke, forwarded))
            .unwrap_or(!forwarded);
        self.refresh_snapshot();
        if dispatch {
            if keystroke.key == "escape" {
                self.trace_escape("control-keydown-dispatch");
            }
            self.tap_key(keystroke);
        }
    }

    /// `deleteBackward`. Marked text and a selection are the handler's to
    /// delete; otherwise backspace goes to GPUI as a key, so a terminal sends
    /// it to the program, and only an unhandled one deletes in the handler.
    pub(super) fn delete_backward(&self) {
        self.trace_composition_callback("delete_backward");
        // A hardware backspace GPUI already declined. It did so for the text
        // it had then: a composition that an earlier press has emptied by now,
        // or a key that is held beyond its start. With nothing left to delete
        // the press is a key again, or it would be lost without a word.
        if self.ivars().keys.borrow().is_forwarded("backspace") {
            if !self.delete_in_handler() {
                self.tap_key(keymap::backspace());
            }
            return;
        }
        let snapshot = self.read_snapshot();
        let selected = snapshot
            .selection
            .as_ref()
            .is_some_and(|(selection, _)| !selection.is_empty());
        if snapshot.marked.is_some() || selected || !self.tap_key(keymap::backspace()) {
            self.delete_in_handler();
        }
    }

    /// Deletes the selection, or the character before the caret. Inside
    /// marked text the composition continues with that character removed.
    /// Returns `false` if the handler has text input and nothing is marked,
    /// selected or before the caret.
    fn delete_in_handler(&self) -> bool {
        let found = self.with_handler(|handler| {
            let marked = handler.marked_text_range();
            let Some(selection) = handler.selected_text_range(false) else {
                return true;
            };
            if !selection.range.is_empty() {
                handler.replace_text_in_range(Some(selection.range), "");
                return true;
            }
            let caret = selection.range.end;
            let Some(deleted) = previous_char(handler, caret) else {
                return marked.is_some_and(|marked| !marked.is_empty());
            };
            match marked {
                Some(marked) if marked.start <= deleted.start && deleted.end <= marked.end => {
                    delete_in_marked(handler, marked, deleted);
                }
                _ => handler.replace_text_in_range(Some(deleted), ""),
            }
            true
        });
        self.refresh_snapshot();
        found.unwrap_or(true)
    }

    /// `setMarkedText:selectedRange:`: the IME's composition replaces the
    /// marked text, or the selection when there is none. `selected` is
    /// relative to the new marked text, as GPUI expects.
    pub(super) fn set_marked_text(&self, text: &str, selected: Option<Range<usize>>) {
        self.trace_composition_callback("set_marked_text");
        let selected = selected.map(|range| utf16::clamp(range, utf16::len(text)));
        self.with_handler(|handler| {
            if !text.is_empty() {
                handler.replace_and_mark_text_in_range(None, text, selected);
            } else if let Some(marked) = handler.marked_text_range() {
                // An emptied composition removes the marked text only; with
                // no composition there is nothing to remove, and the
                // selection must survive.
                handler.replace_text_in_range(Some(marked), "");
            }
        });
        self.refresh_snapshot();
    }

    pub(super) fn unmark_text(&self) {
        self.trace_composition_callback("unmark_text");
        self.with_handler(unmark_text);
        self.refresh_snapshot();
    }

    /// `replaceRange:withText:`, used by autocorrection, text replacement,
    /// and the keyboard's suggestions.
    pub(super) fn replace_range(&self, range: Range<usize>, text: &str) {
        self.trace_composition_callback("replace_range");
        self.with_handler(|handler| handler.replace_text_in_range(Some(range), text));
        self.refresh_snapshot();
    }

    /// `setSelectedTextRange:`, from UIKit's own caret movement.
    pub(super) fn select_range(&self, range: Range<usize>) {
        self.trace_composition_callback("select_range");
        self.with_handler(|handler| handler.set_selected_text_range(range));
        self.refresh_snapshot();
    }

    /// Sends a key press and release with no physical key behind it, and
    /// returns whether GPUI handled the press.
    pub(super) fn tap_key(&self, keystroke: Keystroke) -> bool {
        let handled = self.send(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }));
        self.send(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
        handled
    }
}

/// The range of the character before `caret`, one or two UTF-16 units.
fn previous_char(handler: &mut PlatformInputHandler, caret: usize) -> Option<Range<usize>> {
    if caret == 0 {
        return None;
    }
    let requested = caret.saturating_sub(2)..caret;
    let mut adjusted = None;
    let text = handler.text_for_range(requested.clone(), &mut adjusted)?;
    Some(utf16::char_before(
        caret,
        adjusted.unwrap_or(requested),
        &text,
    ))
}

/// Removes `deleted` from the marked text and keeps composing the rest, with
/// the caret where the character was.
fn delete_in_marked(
    handler: &mut PlatformInputHandler,
    marked: Range<usize>,
    deleted: Range<usize>,
) {
    let mut adjusted = None;
    let Some(text) = handler.text_for_range(marked.clone(), &mut adjusted) else {
        return;
    };
    let relative = deleted.start - marked.start..deleted.end - marked.start;
    let caret = relative.start;
    match utf16::remove(&text, relative) {
        Some(remaining) if !remaining.is_empty() => {
            handler.replace_and_mark_text_in_range(Some(marked), &remaining, Some(caret..caret));
        }
        Some(_) => handler.replace_text_in_range(Some(marked), ""),
        None => handler.replace_text_in_range(Some(deleted), ""),
    }
}

/// UIKit confirms a composition by unmarking it, without necessarily calling
/// insertText. GPUI terminals keep marked text outside their document and discard
/// it in unmark_text, so commit through the replacement path first. An earlier
/// insertText or an emptied/cancelled composition leaves no marked range.
pub(super) fn unmark_text(handler: &mut PlatformInputHandler) {
    let Some(marked) = handler.marked_text_range() else {
        return;
    };
    let mut adjusted = None;
    if let Some(text) = handler.text_for_range(marked.clone(), &mut adjusted) {
        let selection = handler.selected_text_range(false);
        handler.replace_text_in_range(Some(adjusted.unwrap_or(marked)), &text);
        // Unmarking ends composition without moving an ordinary document's
        // caret or selection. Terminal handlers may ignore this setter.
        if let Some(selection) = selection {
            handler.set_selected_text_range(selection.range);
        }
    }
}

/// Resolves a UIKit control insertion before deciding whether its key still
/// needs dispatching. A forwarded physical key and a composition are separate.
pub(super) fn control_input(
    handler: &mut PlatformInputHandler,
    keystroke: &Keystroke,
    forwarded: bool,
) -> bool {
    if let Some(marked) = handler.marked_text_range() {
        match keystroke.key.as_str() {
            "enter" => {
                // Confirm the composition, not the program's input line. This
                // must happen even when UIKit is acknowledging a forwarded key.
                unmark_text(handler);
                return false;
            }
            "escape" => {
                handler.replace_text_in_range(Some(marked), "");
                return false;
            }
            _ => handler.unmark_text(),
        }
    }
    !forwarded
}
