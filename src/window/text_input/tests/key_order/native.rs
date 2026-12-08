//! The Mac's delivery, imitated: presses through the view's real selectors,
//! text from a block on the main dispatch queue, and a view that says it is
//! first responder in an iPad app on a Mac.

use std::{
    mem::transmute,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, class, define_class,
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, Imp, Method, NSObject, Sel},
    sel,
};
use objc2_foundation::{NSProcessInfo, NSRunLoop, NSSet, NSString};
use objc2_ui_kit::{
    UIKey, UIKeyInput, UIKeyModifierFlags, UIKeyboardHIDUsage, UIPress, UIPressesEvent, UIView,
};

use super::super::super::view_class::GPUITextInputView;
use super::log;

pub(super) struct KeyIvars {
    usage: UIKeyboardHIDUsage,
    characters: Retained<NSString>,
    flags: UIKeyModifierFlags,
}

define_class!(
    // SAFETY: a UIKey that reports one fixed key; it adds no designated
    // initializer and does not implement Drop.
    #[unsafe(super(UIKey, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HerdrKeyOrderTestKey"]
    #[ivars = KeyIvars]
    struct TestKey;

    impl TestKey {
        #[unsafe(method(keyCode))]
        fn __key_code(&self) -> UIKeyboardHIDUsage {
            self.ivars().usage
        }

        #[unsafe(method_id(characters))]
        fn __characters(&self) -> Retained<NSString> {
            self.ivars().characters.clone()
        }

        #[unsafe(method_id(charactersIgnoringModifiers))]
        fn __characters_ignoring_modifiers(&self) -> Retained<NSString> {
            self.ivars().characters.clone()
        }

        #[unsafe(method(modifierFlags))]
        fn __modifier_flags(&self) -> UIKeyModifierFlags {
            self.ivars().flags
        }
    }
);

define_class!(
    // SAFETY: a UIPress that answers with one fixed key; it adds no
    // designated initializer and does not implement Drop.
    #[unsafe(super(UIPress, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HerdrKeyOrderTestPress"]
    #[ivars = Retained<UIKey>]
    struct TestPress;

    impl TestPress {
        #[unsafe(method_id(key))]
        fn __key(&self) -> Option<Retained<UIKey>> {
            Some(self.ivars().clone())
        }
    }
);

#[derive(Clone, Copy)]
pub(super) enum Phase {
    Began,
    Ended,
    Cancelled,
}

/// One phase of a key, through the selector UIKit calls.
pub(super) fn press(
    view: &GPUITextInputView,
    phase: Phase,
    usage: UIKeyboardHIDUsage,
    characters: &str,
    flags: UIKeyModifierFlags,
) {
    let mtm = view.mtm();
    let key = TestKey::alloc(mtm).set_ivars(KeyIvars {
        usage,
        characters: NSString::from_str(characters),
        flags,
    });
    // SAFETY: NSObject's `init`; the ivars were set before it runs.
    let key: Retained<TestKey> = unsafe { msg_send![super(key), init] };
    let press = TestPress::alloc(mtm).set_ivars(Retained::into_super(key));
    // SAFETY: as above.
    let press: Retained<TestPress> = unsafe { msg_send![super(press), init] };
    let presses = NSSet::from_retained_slice(&[Retained::into_super(press)]);
    let event = None::<&UIPressesEvent>;
    // SAFETY: UIResponder's press handlers take a set of presses and a
    // nullable event, and return nothing.
    let () = unsafe {
        match phase {
            Phase::Began => msg_send![view, pressesBegan: &*presses, withEvent: event],
            Phase::Ended => msg_send![view, pressesEnded: &*presses, withEvent: event],
            Phase::Cancelled => msg_send![view, pressesCancelled: &*presses, withEvent: event],
        }
    };
}

/// Text typed now: UIKit calls `insertText:` from a block on the main queue.
pub(super) fn type_text(view: &GPUITextInputView, text: &'static str) {
    let view = MainThreadBound::new(view.retain(), view.mtm());
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            view.into_inner(mtm).insertText(&NSString::from_str(text));
        }
    });
}

/// Runs the main queue's blocks up to the ones queued so far.
pub(super) fn run_main_queue() {
    let done = Arc::new(AtomicBool::new(false));
    let last = done.clone();
    DispatchQueue::main().exec_async(move || last.store(true, Ordering::Release));
    let mode = NSString::from_str("kCFRunLoopDefaultMode");
    for _ in 0..500 {
        if done.load(Ordering::Acquire) {
            return;
        }
        // SAFETY: a class method that takes seconds and returns an NSDate.
        let until: Retained<NSObject> =
            unsafe { msg_send![class!(NSDate), dateWithTimeIntervalSinceNow: 0.01_f64] };
        // SAFETY: takes a mode name and an NSDate, and returns a BOOL.
        let _: bool = unsafe {
            msg_send![&*NSRunLoop::currentRunLoop(), runMode: &*mode, beforeDate: &*until]
        };
    }
    panic!("the main queue did not run");
}

type Getter = unsafe extern "C-unwind" fn(*const AnyObject, Sel) -> Bool;
type Presses =
    unsafe extern "C-unwind" fn(*const AnyObject, Sel, *const AnyObject, *const AnyObject);

unsafe extern "C-unwind" fn yes(_: *const AnyObject, _: Sel) -> Bool {
    Bool::YES
}

unsafe extern "C-unwind" fn log_release(
    _: *const AnyObject,
    _: Sel,
    _: *const AnyObject,
    _: *const AnyObject,
) {
    log::push("uikit release".to_owned());
}

/// A method with another implementation until dropped.
pub(super) struct Override {
    method: &'static Method,
    original: Imp,
}

impl Override {
    /// # Safety
    ///
    /// `imp` takes and returns what `method` of `class` does.
    unsafe fn new(class: &'static AnyClass, method: Sel, imp: Imp, _: MainThreadMarker) -> Self {
        let Some(method) = class.instance_method(method) else {
            panic!("{class} has no {method}");
        };
        // SAFETY: the caller's promise. Only the main thread uses the method,
        // before the tests start.
        let original = unsafe { method.set_implementation(imp) };
        Self { method, original }
    }

    fn yes(class: &'static AnyClass, getter: Sel, mtm: MainThreadMarker) -> Self {
        // SAFETY: the getter takes nothing and returns a BOOL, as `yes` does.
        unsafe { Self::new(class, getter, transmute::<Getter, Imp>(yes), mtm) }
    }
}

impl Drop for Override {
    fn drop(&mut self) {
        // SAFETY: the implementation this method had.
        unsafe { self.method.set_implementation(self.original) };
    }
}

/// Until dropped, a release the view hands to UIKit goes to the log instead.
pub(super) fn log_uikit_releases(mtm: MainThreadMarker) -> Override {
    let method = sel!(pressesEnded:withEvent:);
    // SAFETY: the method takes two objects and returns nothing, as
    // `log_release` does.
    unsafe {
        Override::new(
            UIView::class(),
            method,
            transmute::<Presses, Imp>(log_release),
            mtm,
        )
    }
}

/// Until dropped, the process is an iPad app on a Mac and every responder is
/// first responder.
pub(super) struct Mac {
    _app: Override,
    _responder: Override,
}

impl Mac {
    pub(super) fn new(mtm: MainThreadMarker) -> Self {
        Self {
            _app: Override::yes(
                NSProcessInfo::processInfo().class(),
                sel!(isiOSAppOnMac),
                mtm,
            ),
            _responder: Override::yes(GPUITextInputView::class(), sel!(isFirstResponder), mtm),
        }
    }
}
