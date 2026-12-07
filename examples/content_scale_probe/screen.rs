//! What is on the screen, read from UIKit and from a screenshot: where a
//! color was drawn, the Metal layer, the text view's answers, and the views
//! UIKit put up for a menu or a panel. Every rectangle is x, y, width and
//! height in the window's points. Private class names are read for QA only.
#![allow(unsafe_code, reason = "sends standard UIKit selectors and getters")]

use super::{native, uikit};
use objc2::{MainThreadMarker, msg_send, rc::Retained, runtime::AnyObject};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{
    UIApplication, UIFont, UILabel, UITextField, UITraitEnvironment, UIView, UIWindow,
    UIWindowScene,
};

pub(super) type Rect = [f64; 4];

fn rect(r: CGRect) -> Rect {
    [r.origin.x, r.origin.y, r.size.width, r.size.height]
}

/// Whether every edge of `a` is within `tolerance` points of `b`'s.
pub(super) fn close(a: Rect, b: Rect, tolerance: f64) -> bool {
    let edges = |r: Rect| [r[0], r[1], r[0] + r[2], r[1] + r[3]];
    edges(a)
        .iter()
        .zip(edges(b))
        .all(|(a, b)| (a - b).abs() <= tolerance)
}

/// The bounding box of the pixels that have `color`, or `None` without any.
/// Every channel of `color` is 0 or 255; the screenshot is in Display P3, where
/// sRGB's pure colors are (234, 51, 247) and the like.
pub(super) fn drawn(shot: &(image::RgbaImage, f64), color: u32) -> Option<Rect> {
    let (image, scale) = shot;
    let wanted = [color >> 16, color >> 8, color].map(|channel| channel & 0xff != 0);
    let mut found: Option<[u32; 4]> = None;
    for (x, y, pixel) in image.enumerate_pixels() {
        let near = wanted
            .iter()
            .zip(pixel.0)
            .all(|(wanted, got)| *wanted == (got > 150));
        if near {
            let [left, top, right, bottom] = found.unwrap_or([x, y, x, y]);
            found = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
        }
    }
    let [left, top, right, bottom] = found?.map(f64::from);
    Some([left, top, right + 1.0 - left, bottom + 1.0 - top].map(|v| v / scale))
}

/// What UIKit says of the window, and the Metal layer's size in pixels.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Native {
    pub size: (f64, f64),
    pub display_scale: f64,
    pub safe_area: [f64; 4],
    pub drawable: (f64, f64),
    pub contents_scale: f64,
}

pub(super) fn native_geometry(window: &UIWindow) -> Option<Native> {
    let root = window.rootViewController()?.viewIfLoaded()?;
    let bounds = root.bounds().size;
    let safe = root.safeAreaInsets();
    // SAFETY: CALayer's getter for its sublayers.
    let layers = unsafe { root.layer().sublayers() }?;
    let metal = layers
        .iter()
        .find(|layer| native::class_name(layer) == "CAMetalLayer")?;
    // SAFETY: CAMetalLayer's getter, on the layer found by that class.
    let drawable: CGSize = unsafe { msg_send![&*metal, drawableSize] };
    Some(Native {
        size: (bounds.width, bounds.height),
        // SAFETY: a trait read on the main thread.
        display_scale: unsafe { root.traitCollection().displayScale() },
        safe_area: [safe.top, safe.right, safe.bottom, safe.left],
        drawable: (drawable.width, drawable.height),
        contents_scale: metal.contentsScale(),
    })
}

/// `firstRectForRange:`, where an IME puts its candidates.
pub(super) fn first_rect(view: &UIView, start: isize, end: isize) -> Option<Rect> {
    // SAFETY: UITextInput's selectors on GPUI's text view, with positions the
    // view itself returned.
    let found: CGRect = unsafe {
        let begin: Retained<AnyObject> = msg_send![view, beginningOfDocument];
        let from: Option<Retained<AnyObject>> =
            msg_send![view, positionFromPosition: &*begin, offset: start];
        let to: Option<Retained<AnyObject>> =
            msg_send![view, positionFromPosition: &*begin, offset: end];
        let range: Option<Retained<AnyObject>> =
            msg_send![view, textRangeFromPosition: &*from?, toPosition: &*to?];
        msg_send![view, firstRectForRange: &*range?]
    };
    Some(rect(found))
}

/// The offset `closestPositionToPoint:` gives for a point in the window.
pub(super) fn closest_offset(view: &UIView, x: f64, y: f64) -> Option<isize> {
    // SAFETY: as in `first_rect`.
    unsafe {
        let begin: Retained<AnyObject> = msg_send![view, beginningOfDocument];
        let position: Option<Retained<AnyObject>> =
            msg_send![view, closestPositionToPoint: CGPoint::new(x, y)];
        Some(msg_send![view, offsetFromPosition: &*begin, toPosition: &*position?])
    }
}

/// The text view's `accessibilityFrame`, in screen points.
pub(super) fn accessibility_frame(view: &UIView) -> Rect {
    // SAFETY: UIAccessibility's getter.
    rect(unsafe { msg_send![view, accessibilityFrame] })
}

/// The color on the screenshot at the middle of `r`, for a miss.
pub(super) fn middle(shot: &(image::RgbaImage, f64), r: Rect) -> Option<[u8; 4]> {
    let (image, scale) = shot;
    let x = ((r[0] + r[2] / 2.0) * scale) as u32;
    let y = ((r[1] + r[3] / 2.0) * scale) as u32;
    image.get_pixel_checked(x, y).map(|pixel| pixel.0)
}

pub(super) fn in_window(view: &UIView, window: &UIWindow) -> Rect {
    rect(view.convertRect_toView(view.bounds(), Some(window)))
}

pub(super) fn font_size(font: Option<Retained<UIFont>>) -> f64 {
    // SAFETY: UIFont's getter, on the main thread.
    font.map_or(0.0, |font| unsafe { font.pointSize() })
}

/// The inline field and the box drawn around it.
pub(super) fn inline_field(window: &UIWindow) -> Option<(Retained<UITextField>, Rect)> {
    let field = native::find_class(window, "HerdrNativeInlineField")?;
    let outer = field.superview()?.superview()?;
    let shown = in_window(&outer, window);
    Some((field.downcast::<UITextField>().ok()?, shown))
}

/// A text in the search panel, the field's under "<field>".
#[derive(Debug)]
pub(super) struct Text {
    pub shown: String,
    pub font: f64,
    /// From the panel's left edge to the label's.
    pub left: f64,
    /// The label is at least as large as its text, so nothing is cut off.
    pub fits: bool,
}

/// The search panel: the popover's anchor, its content's frame, its texts,
/// and its first section header's frame in the list.
pub(super) struct Popover {
    pub anchor: Rect,
    pub content: Rect,
    pub texts: Vec<Text>,
    pub header: Option<Rect>,
}

pub(super) fn popover(window: &UIWindow) -> Option<Popover> {
    fn texts(view: &UIView, panel: &UIView, found: &mut Vec<Text>) {
        let left = view.convertRect_toView(view.bounds(), Some(panel)).origin.x;
        if let Some(label) = view.downcast_ref::<UILabel>() {
            let shown = label.text().map(|t| t.to_string()).unwrap_or_default();
            // SAFETY: UIView's getter.
            let needed: CGSize = unsafe { msg_send![label, intrinsicContentSize] };
            let size = label.bounds().size;
            if !shown.is_empty() {
                found.push(Text {
                    shown,
                    font: font_size(label.font()),
                    left,
                    fits: needed.width <= size.width + 0.5 && needed.height <= size.height + 0.5,
                });
            }
        }
        if let Some(field) = view.downcast_ref::<UITextField>() {
            found.push(Text {
                shown: "<field>".into(),
                font: font_size(field.font()),
                left,
                fits: true,
            });
        }
        for child in view.subviews().iter() {
            texts(&child, panel, found);
        }
    }
    let presented = window.rootViewController()?.presentedViewController()?;
    let popover = presented.popoverPresentationController()?;
    let source = popover.sourceView()?;
    let content = presented.viewIfLoaded()?;
    let mut found = Vec::new();
    texts(&content, &content, &mut found);
    let header = native::find_class(&content, "UITableViewHeaderFooterView")
        .or_else(|| native::find_class(&content, "_UITableViewHeaderFooterView"));
    Some(Popover {
        anchor: rect(source.convertRect_toView(popover.sourceRect(), Some(window))),
        content: in_window(&content, window),
        texts: found,
        header: header.map(|header| rect(header.frame())),
    })
}

/// The shown edit menu's frame: UIKit's private list view in any window.
pub(super) fn edit_menu(mtm: MainThreadMarker) -> Option<Rect> {
    for scene in UIApplication::sharedApplication(mtm)
        .connectedScenes()
        .iter()
    {
        let Ok(scene) = scene.downcast::<UIWindowScene>() else {
            continue;
        };
        for window in scene.windows().iter() {
            if let Some(menu) = native::find_class(&window, "_UIEditMenuListView") {
                let frame = in_window(&menu, &window);
                if frame[2] > 0.0 && menu.alpha() > 0.0 && !menu.isHidden() {
                    return Some(frame);
                }
            }
        }
    }
    None
}

/// Every view of every window, for a menu that was not found.
pub(super) fn dump(mtm: MainThreadMarker) -> Vec<String> {
    uikit::dump_all(mtm)
}
