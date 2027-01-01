//! The tasks that wait, and the one rule for running them: oldest first, each
//! outside the queue's borrow, and never one inside another. Pure, so the host
//! tests it (`tests/before_input.rs`).
use std::{cell::RefCell, collections::VecDeque};

/// How many tasks that were added meanwhile run in the same go. A task that
/// always adds another one must not hold up the input for ever.
pub(crate) const MORE: usize = 8;

pub(crate) type Task = Box<dyn FnOnce()>;

#[derive(Default)]
pub(crate) struct Tasks {
    waiting: VecDeque<Task>,
    running: bool,
}

impl Tasks {
    pub(crate) fn push(&mut self, task: Task) {
        self.waiting.push_back(task);
    }
}

/// Lets the next go begin, also after a task that unwound.
struct Running<'q>(&'q RefCell<Tasks>);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut().running = false;
    }
}

/// Runs what waits, with `each` around every task. Does nothing while a task
/// runs: what it added is run by the go it belongs to.
pub(crate) fn run(tasks: &RefCell<Tasks>, mut each: impl FnMut(Task)) {
    let mut left = {
        let mut tasks = tasks.borrow_mut();
        if tasks.running || tasks.waiting.is_empty() {
            return;
        }
        tasks.running = true;
        tasks.waiting.len() + MORE
    };
    let _running = Running(tasks);
    while left > 0 {
        let task = tasks.borrow_mut().waiting.pop_front();
        let Some(task) = task else {
            return;
        };
        left -= 1;
        each(task);
    }
}
