//! Work that an app has to do before the next key or touch.
//!
//! A main-queue block is the usual place for what must not run inside a GPUI
//! callback, such as telling UIKit that the text changed, because UIKit calls
//! back at once. But after a stall of the main thread UIKit delivers the
//! events that waited back to back, and the block runs after all of them: a
//! letter typed right behind a shortcut would still join the text of the place
//! the shortcut has left. So these tasks run from the main queue or at the
//! start of the next event, whichever comes first.
mod queue;

use std::cell::RefCell;

use dispatch2::DispatchQueue;

use queue::Tasks;

thread_local! {
    /// Only touched on the main thread.
    static TASKS: RefCell<Tasks> = RefCell::default();
}

/// Runs `task` on the main thread before UIKit delivers the next key, touch or
/// other event to the app, and in any case from a main-queue block. No GPUI
/// callback is on the stack then, so the task may borrow the app, and UIKit may
/// call back while it runs.
///
/// Tasks run in the order they were added. One that is added while another
/// runs follows in the same go, up to a small number; the rest waits for its
/// main-queue block. Call this on the main thread, where GPUI's callbacks run;
/// a task added on another thread never runs.
///
/// It does not run before text that UIKit still has to deliver: that is no
/// event, and the app is inside UIKit's callback then.
pub fn run_before_next_input(task: impl FnOnce() + 'static) {
    TASKS.with_borrow_mut(|tasks| tasks.push(Box::new(task)));
    DispatchQueue::main().exec_async(run);
}

/// Runs what waits. The caller is a main-queue block or `sendEvent:` before it
/// hands an event on, so that nothing of GPUI is borrowed.
pub(crate) fn run() {
    TASKS.with(|tasks| queue::run(tasks, crate::native_operation::dispatcher_task));
}
