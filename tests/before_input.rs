//! Host tests for the tasks that run before the next input (std only): their
//! order, tasks that add tasks, and the end of a go.
#[path = "../src/before_input/queue.rs"]
mod queue;

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use queue::{MORE, Tasks};

type Log = Rc<RefCell<Vec<usize>>>;

fn setup() -> (Rc<RefCell<Tasks>>, Log) {
    (Rc::default(), Log::default())
}

fn add(tasks: &Rc<RefCell<Tasks>>, log: &Log, number: usize) {
    let log = log.clone();
    tasks
        .borrow_mut()
        .push(Box::new(move || log.borrow_mut().push(number)));
}

#[test]
fn tasks_run_once_in_the_order_they_were_added() {
    let (tasks, log) = setup();
    for number in 0..3 {
        add(&tasks, &log, number);
    }
    queue::run(&tasks, |task| task());
    queue::run(&tasks, |task| task());
    assert_eq!(*log.borrow(), [0, 1, 2]);
}

/// The blocks that were posted for the others find nothing.
#[test]
fn a_task_that_adds_one_has_it_run_in_the_same_go() {
    let (tasks, log) = setup();
    let (inner, seen) = (tasks.clone(), log.clone());
    tasks.borrow_mut().push(Box::new(move || {
        add(&inner, &seen, 2);
        seen.borrow_mut().push(1);
    }));
    queue::run(&tasks, |task| task());
    assert_eq!(*log.borrow(), [1, 2]);
}

/// UIKit can deliver an event while a task runs.
#[test]
fn nothing_runs_inside_a_task() {
    let (tasks, log) = setup();
    let (inner, seen) = (tasks.clone(), log.clone());
    tasks.borrow_mut().push(Box::new(move || {
        queue::run(&inner, |task| task());
        seen.borrow_mut().push(1);
    }));
    add(&tasks, &log, 2);
    queue::run(&tasks, |task| task());
    assert_eq!(*log.borrow(), [1, 2]);
}

fn add_for_ever(tasks: &Rc<RefCell<Tasks>>, log: &Log) {
    let (inner, seen) = (tasks.clone(), log.clone());
    tasks.borrow_mut().push(Box::new(move || {
        seen.borrow_mut().push(0);
        add_for_ever(&inner, &seen);
    }));
}

#[test]
fn a_task_that_always_adds_another_one_does_not_hold_up_the_input() {
    let (tasks, log) = setup();
    add_for_ever(&tasks, &log);
    queue::run(&tasks, |task| task());
    assert_eq!(log.borrow().len(), 1 + MORE);
    queue::run(&tasks, |task| task());
    assert_eq!(log.borrow().len(), 2 * (1 + MORE), "the next go goes on");
}

#[test]
fn a_task_that_unwinds_does_not_keep_the_others() {
    let (tasks, log) = setup();
    tasks
        .borrow_mut()
        .push(Box::new(|| std::panic::resume_unwind(Box::new(()))));
    add(&tasks, &log, 1);
    assert!(catch_unwind(AssertUnwindSafe(|| queue::run(&tasks, |task| task()))).is_err());
    queue::run(&tasks, |task| task());
    assert_eq!(*log.borrow(), [1]);
}
