//! UIKit fixture for `set_window_content_scale`: at 1.0, 1.25 and 2.0, what
//! GPUI draws is found on a screenshot and compared with what UIKit is told
//! about it: the caret and the IME's rectangles, the native inline field, the
//! edit menu and the search panel's anchor; and real taps land on the element
//! drawn under them. Runs under UIApplicationMain on a disposable Simulator
//! through `scripts/check-native-search.py` with the
//! `ContentScale/testContentScale` XCUITest; `scripts/content_scale_mutations.py`
//! lists the source mutations each case must fail on. Not iPadOS hardware,
//! trackpad or IME proof.
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
#[path = "content_scale_probe/mod.rs"]
mod probe;

fn main() {
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    probe::run();
}
