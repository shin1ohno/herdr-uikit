//! Presses that wait their turn behind typed text on a Mac.
//!
//! In an iPad app on a Mac, UIKit types text from a block on the main
//! dispatch queue, but delivers a press inside the key event itself. After a
//! stall several key events wait, and the press of a later one would overtake
//! the text of an earlier one. So the view takes the press at once and acts on
//! it from its own block on the same queue, which runs in the order the keys
//! were typed.
//!
//! UIKit ignores a press handed back to it this late. So only the chords that
//! have a key command wait (`control_keys`): all UIKit does with one GPUI
//! declines is perform that command, which the view can do itself. Any other
//! press, a menu shortcut and an Edit command run at once and make the waiting
//! keys run first. Text that is still on its way then arrives after them all.

use std::collections::VecDeque;

use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message};

use super::keys::KeyFacts;
use super::view_class::GPUITextInputView;

/// A key's phase that has not reached GPUI yet.
pub(super) enum Waiting {
    /// `event` is the serial of the key event that delivered the press.
    Down {
        facts: KeyFacts,
        event: u64,
    },
    Up {
        facts: KeyFacts,
        cancelled: bool,
    },
    /// UIKit has this one already; only GPUI's share waits.
    Modifier {
        facts: KeyFacts,
        pressed: bool,
    },
}

/// The waiting phases, oldest first, each with its place in line.
#[derive(Default)]
pub(super) struct KeyQueue {
    last: u64,
    entries: VecDeque<(u64, Waiting)>,
}

impl KeyQueue {
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn push(&mut self, entry: Waiting) -> u64 {
        self.last += 1;
        self.entries.push_back((self.last, entry));
        self.last
    }

    /// The oldest entry, if its place is not past `place`.
    fn pop(&mut self, place: u64) -> Option<Waiting> {
        if self.entries.front()?.0 > place {
            return None;
        }
        self.entries.pop_front().map(|(_, entry)| entry)
    }

    /// Empties the queue. Blocks already on the main queue find nothing.
    pub(super) fn take(&mut self) -> Vec<Waiting> {
        self.entries.drain(..).map(|(_, entry)| entry).collect()
    }

    /// Whether a press of `usage` waits.
    pub(super) fn begins(&self, usage: isize) -> bool {
        self.entries
            .iter()
            .any(|(_, entry)| matches!(entry, Waiting::Down { facts, .. } if facts.usage == usage))
    }

    /// Whether a release of `usage` waits.
    pub(super) fn releases(&self, usage: isize) -> bool {
        self.entries
            .iter()
            .any(|(_, entry)| matches!(entry, Waiting::Up { facts, .. } if facts.usage == usage))
    }
}

impl GPUITextInputView {
    pub(super) fn keys_wait(&self) -> bool {
        !self.ivars().waiting.borrow().is_empty()
    }

    /// Puts `entry` in line behind the text UIKit has queued so far.
    pub(super) fn wait_in_line(&self, entry: Waiting) {
        let place = self.ivars().waiting.borrow_mut().push(entry);
        let view = MainThreadBound::new(self.retain(), self.mtm());
        DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                view.into_inner(mtm).run_waiting_keys_to(place);
            }
        });
    }

    /// Runs every waiting phase now, ahead of a key that cannot wait itself.
    /// The caller is about to send GPUI that key, so GPUI can take one.
    pub(super) fn run_waiting_keys(&self) {
        self.run_waiting_keys_to(u64::MAX);
    }

    /// Each phase runs as inside a key event, so GPUI's callbacks find the
    /// same conditions (a native retirement they request is refused there).
    fn run_waiting_keys_to(&self, place: u64) {
        loop {
            let entry = self.ivars().waiting.borrow_mut().pop(place);
            let Some(entry) = entry else {
                return;
            };
            crate::native_operation::event(true, || {
                let _entry = crate::native_operation::refused();
                self.run_waiting_key(entry);
            });
        }
    }
}
