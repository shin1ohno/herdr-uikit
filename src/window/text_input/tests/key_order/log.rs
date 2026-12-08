//! What GPUI would receive, in order. The test target has no live window, so
//! `GPUITextInputView::send` asks here instead.

use std::cell::{Cell, RefCell};

use gpui::{Keystroke, Modifiers, OperatingSystem, PlatformInput};

thread_local! {
    static ENTRIES: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    static HANDLES: Cell<bool> = const { Cell::new(true) };
    static ON_DOWN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// Starts an empty log; GPUI takes every key when `handles`.
pub(super) fn start(handles: bool) {
    HANDLES.set(handles);
    ENTRIES.replace(Some(Vec::new()));
}

/// Runs `action` inside GPUI's handling of the next key down.
pub(super) fn on_down(action: impl FnOnce() + 'static) {
    ON_DOWN.replace(Some(Box::new(action)));
}

/// Ends logging and returns the entries.
pub(super) fn finish() -> Vec<String> {
    ON_DOWN.take();
    ENTRIES.take().unwrap_or_default()
}

/// How many entries the log has so far.
pub(super) fn len() -> usize {
    ENTRIES.with_borrow(|entries| entries.as_ref().map_or(0, Vec::len))
}

pub(super) fn push(entry: String) {
    ENTRIES.with_borrow_mut(|entries| {
        if let Some(entries) = entries {
            entries.push(entry);
        }
    });
}

fn name(keystroke: &Keystroke) -> String {
    keystroke.unparse(OperatingSystem::Ios)
}

/// GPUI's answer to `input` from a client that is `live`, or `None` when no
/// test is logging. A retired client reaches nobody.
pub(in crate::window::text_input) fn answer(live: bool, input: &PlatformInput) -> Option<bool> {
    ENTRIES.with_borrow(|entries| entries.as_ref().map(|_| ()))?;
    if !live {
        return Some(false);
    }
    match input {
        PlatformInput::KeyDown(event) => {
            let kind = if event.is_held { "repeat" } else { "down" };
            push(format!("{kind} {}", name(&event.keystroke)));
            if let Some(action) = ON_DOWN.take() {
                action();
            }
            Some(HANDLES.get())
        }
        PlatformInput::KeyUp(event) => {
            push(format!("up {}", name(&event.keystroke)));
            Some(false)
        }
        PlatformInput::ModifiersChanged(event) => {
            let held = event.modifiers;
            let held = if held == Modifiers::default() {
                "none".to_owned()
            } else {
                name(&Keystroke {
                    modifiers: held,
                    ..Keystroke::default()
                })
            };
            push(format!("modifiers {held}"));
            Some(false)
        }
        _ => Some(false),
    }
}
