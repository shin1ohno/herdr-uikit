//! Conversions between UIKit's geometry, key flags, and traits and GPUI's
//! types. Both measure from the top left, UIKit in points and GPUI in logical
//! `Pixels`; a window's `ContentScale` is the points in one of its pixels.
//!
//! The crate keeps geometry in points, in GPUI's types where those are handy:
//! `point` and `edges` only change the type. What GPUI or the app reads goes
//! through a `logical_*` function, and what they pass to UIKit through
//! `cg_point` or `cg_rect`.

use gpui::{
    Bounds, Capslock, Edges, FileDropEvent, Modifiers, MouseButton, Pixels, PlatformInput, Point,
    ScrollDelta, WindowAppearance, WindowInsets, px,
};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_ui_kit::{UIEdgeInsets, UIEventButtonMask, UIKeyModifierFlags, UIUserInterfaceStyle};

use super::content_scale::ContentScale;

/// `point` in points, as GPUI's type.
pub(super) fn point(point: CGPoint) -> Point<Pixels> {
    gpui::point(pixels(point.x), pixels(point.y))
}

/// `insets` in points, as GPUI's type.
pub(super) fn edges(insets: UIEdgeInsets) -> Edges<Pixels> {
    Edges {
        top: pixels(insets.top),
        right: pixels(insets.right),
        bottom: pixels(insets.bottom),
        left: pixels(insets.left),
    }
}

pub(super) fn modifiers(flags: UIKeyModifierFlags) -> Modifiers {
    Modifiers {
        control: flags.contains(UIKeyModifierFlags::Control),
        alt: flags.contains(UIKeyModifierFlags::Alternate),
        shift: flags.contains(UIKeyModifierFlags::Shift),
        platform: flags.contains(UIKeyModifierFlags::Command),
        // UIKit reports the Globe/fn key only as a key press, never a flag.
        function: false,
    }
}

pub(super) fn capslock(flags: UIKeyModifierFlags) -> Capslock {
    Capslock {
        on: flags.contains(UIKeyModifierFlags::AlphaShift),
    }
}

/// The button an indirect pointer (trackpad or mouse) touch pressed. UIKit
/// names only the primary and secondary buttons; a third reports bit 2.
pub(super) fn mouse_button(mask: UIEventButtonMask) -> MouseButton {
    if mask.contains(UIEventButtonMask::Secondary) {
        MouseButton::Right
    } else if mask.0 & (1 << 2) != 0 {
        MouseButton::Middle
    } else {
        MouseButton::Left
    }
}

pub(super) fn appearance(style: UIUserInterfaceStyle) -> WindowAppearance {
    if style == UIUserInterfaceStyle::Dark {
        WindowAppearance::Dark
    } else {
        WindowAppearance::Light
    }
}

/// How much of `view` a keyboard at `keyboard` covers from the bottom, both
/// in the view's coordinates. A keyboard that does not reach the view's bottom
/// edge (floating, or split and undocked) or misses it horizontally covers
/// nothing that layout should avoid.
pub(super) fn keyboard_overlap(view: CGRect, keyboard: CGRect) -> CGFloat {
    let view_bottom = view.origin.y + view.size.height;
    let keyboard_bottom = keyboard.origin.y + keyboard.size.height;
    let overlaps_horizontally = keyboard.origin.x < view.origin.x + view.size.width
        && keyboard.origin.x + keyboard.size.width > view.origin.x;
    // UIKit's frames can land a fraction of a point short of the edge.
    let docked_at_bottom = keyboard_bottom >= view_bottom - 1.0;
    if keyboard.size.height <= 0.0 || !overlaps_horizontally || !docked_at_bottom {
        return 0.0;
    }
    (view_bottom - keyboard.origin.y).clamp(0.0, view.size.height)
}

/// Whether `point` is in `rect`, its edges included.
pub(super) fn contains(rect: CGRect, point: CGPoint) -> bool {
    point.x >= rect.origin.x
        && point.x <= rect.origin.x + rect.size.width
        && point.y >= rect.origin.y
        && point.y <= rect.origin.y + rect.size.height
}

/// A position in GPUI's pixels, in points.
pub(super) fn cg_point(point: Point<Pixels>, scale: ContentScale) -> CGPoint {
    let points = |value: Pixels| scale.to_points(f32::from(value));
    CGPoint::new(points(point.x), points(point.y))
}

/// A rectangle in GPUI's pixels, in points.
pub(super) fn cg_rect(bounds: Bounds<Pixels>, scale: ContentScale) -> CGRect {
    let points = |value: Pixels| scale.to_points(f32::from(value));
    CGRect::new(
        cg_point(bounds.origin, scale),
        CGSize::new(points(bounds.size.width), points(bounds.size.height)),
    )
}

/// A length in points, in GPUI's pixels.
fn logical(points: Pixels, scale: ContentScale) -> Pixels {
    px(scale.to_logical(f64::from(f32::from(points))))
}

pub(super) fn logical_point(points: Point<Pixels>, scale: ContentScale) -> Point<Pixels> {
    points.map(|value| logical(value, scale))
}

pub(super) fn logical_bounds(points: Bounds<Pixels>, scale: ContentScale) -> Bounds<Pixels> {
    points.map(|value| logical(value, scale))
}

pub(super) fn logical_edges(points: &Edges<Pixels>, scale: ContentScale) -> Edges<Pixels> {
    points.map(|value| logical(*value, scale))
}

pub(super) fn logical_insets(points: &WindowInsets, scale: ContentScale) -> WindowInsets {
    WindowInsets {
        safe_area: logical_edges(&points.safe_area, scale),
        ime: logical_edges(&points.ime, scale),
        corner_radii: points.corner_radii.map(|value| logical(*value, scale)),
    }
}

/// An event whose positions and distances are in points, in GPUI's pixels.
/// Scroll lines, key presses and pinch and back-gesture progress have no unit
/// to convert. Every kind of event is named, so a new one has to be decided.
pub(super) fn logical_input(mut input: PlatformInput, scale: ContentScale) -> PlatformInput {
    let convert = |position: &mut Point<Pixels>| *position = logical_point(*position, scale);
    match &mut input {
        PlatformInput::KeyDown(_)
        | PlatformInput::KeyUp(_)
        | PlatformInput::ModifiersChanged(_) => {}
        PlatformInput::MouseDown(event) => convert(&mut event.position),
        PlatformInput::MouseUp(event) => convert(&mut event.position),
        PlatformInput::MousePressure(event) => convert(&mut event.position),
        PlatformInput::MouseMove(event) => convert(&mut event.position),
        PlatformInput::MouseExited(event) => convert(&mut event.position),
        PlatformInput::Scroll(event) => {
            convert(&mut event.position);
            if let ScrollDelta::Pixels(delta) = &mut event.delta {
                convert(delta);
            }
        }
        PlatformInput::Pinch(event) => convert(&mut event.position),
        PlatformInput::LongPress(event) => {
            convert(&mut event.start_position);
            convert(&mut event.position);
        }
        PlatformInput::TouchDrag(event) => {
            convert(&mut event.start_position);
            convert(&mut event.position);
        }
        PlatformInput::BackGesture(event) => convert(&mut event.start_position),
        PlatformInput::FileDrop(event) => match event {
            FileDropEvent::Entered { position, .. }
            | FileDropEvent::Pending { position }
            | FileDropEvent::Submit { position } => convert(position),
            FileDropEvent::Exited | FileDropEvent::Ended => {}
        },
        PlatformInput::Touch(event) => {
            convert(&mut event.position);
            if let Some(predicted) = &mut event.predicted_position {
                convert(predicted);
            }
        }
    }
    input
}

fn pixels(value: CGFloat) -> Pixels {
    px(value as f32)
}
