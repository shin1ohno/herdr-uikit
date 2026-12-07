//! GPUI's and UIKit's geometry types under a content scale. The arithmetic is
//! `ContentScale`'s (`tests/content_scale.rs`); these check that every field
//! carrying a position or a distance goes through it.

use gpui::{
    Bounds, Corners, Edges, FileDropEvent, LongPressEvent, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent,
    TouchEvent, WindowInsets, point, px, size,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};

use crate::window::{content_scale::ContentScale, convert, state::State};

fn scale(value: f32) -> ContentScale {
    ContentScale::new(value).unwrap_or_else(|| panic!("{value} is a valid content scale"))
}

fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn edges(top: f32, right: f32, bottom: f32, left: f32) -> Edges<Pixels> {
    Edges {
        top: px(top),
        right: px(right),
        bottom: px(bottom),
        left: px(left),
    }
}

/// A 1180x820 window at (100, 50) on a 2x display, in points.
fn state(content_scale: ContentScale) -> State {
    let bounds = Bounds::new(at(100.0, 50.0), size(px(1180.0), px(820.0)));
    let mut state = State::new(bounds, 2.0, String::new());
    state.mouse_position = at(600.0, 410.0);
    state.insets = WindowInsets {
        safe_area: edges(25.0, 0.0, 20.0, 0.0),
        ime: edges(0.0, 0.0, 350.0, 0.0),
        corner_radii: Corners::all(px(30.0)),
    };
    state.window_controls = edges(0.0, 0.0, 0.0, 65.0);
    state.content_scale = content_scale;
    state
}

#[test]
fn an_unscaled_window_reports_its_points() {
    let state = state(ContentScale::ONE);
    assert_eq!(state.logical_bounds(), state.bounds);
    assert_eq!(state.logical_insets(), state.insets);
    assert_eq!(state.logical_mouse_position(), state.mouse_position);
    assert_eq!(state.logical_window_controls(), state.window_controls);
    assert_eq!(state.gpui_scale_factor(), 2.0);
}

#[test]
fn a_scaled_window_reports_gpui_pixels() {
    let state = state(scale(1.25));
    assert_eq!(
        state.logical_bounds(),
        Bounds::new(at(80.0, 40.0), size(px(944.0), px(656.0)))
    );
    assert_eq!(
        state.logical_insets(),
        WindowInsets {
            safe_area: edges(20.0, 0.0, 16.0, 0.0),
            ime: edges(0.0, 0.0, 280.0, 0.0),
            corner_radii: Corners::all(px(24.0)),
        }
    );
    assert_eq!(state.logical_mouse_position(), at(480.0, 328.0));
    assert_eq!(state.logical_window_controls(), edges(0.0, 0.0, 0.0, 52.0));
    assert_eq!(state.gpui_scale_factor(), 2.5);
}

/// The device pixels GPUI draws on are the view's at every scale.
#[test]
fn the_device_size_does_not_depend_on_the_content_scale() {
    for value in [1.0, 1.1, 1.25, 1.5, 1.75, 2.0] {
        let state = state(scale(value));
        let device = state
            .logical_bounds()
            .size
            .to_device_pixels(state.gpui_scale_factor());
        assert_eq!(device, state.bounds.size.to_device_pixels(2.0), "{value}");
    }
}

#[test]
fn rectangles_for_uikit_are_in_points() {
    let bounds = Bounds::new(at(80.0, 40.0), size(px(100.0), px(20.0)));
    assert_eq!(
        convert::cg_rect(bounds, scale(1.25)),
        CGRect::new(CGPoint::new(100.0, 50.0), CGSize::new(125.0, 25.0))
    );
    assert_eq!(
        convert::cg_rect(bounds, ContentScale::ONE),
        CGRect::new(CGPoint::new(80.0, 40.0), CGSize::new(100.0, 20.0))
    );
    assert_eq!(
        convert::cg_point(at(80.0, 40.0), scale(2.0)),
        CGPoint::new(160.0, 80.0)
    );
}

/// The positions and distances of `input` at 1.25, from (100, 50) points.
fn converted(input: PlatformInput) -> Vec<Point<Pixels>> {
    match convert::logical_input(input, scale(1.25)) {
        PlatformInput::MouseDown(event) => vec![event.position],
        PlatformInput::MouseUp(event) => vec![event.position],
        PlatformInput::MouseMove(event) => vec![event.position],
        PlatformInput::MouseExited(event) => vec![event.position],
        PlatformInput::Touch(event) => {
            let mut all = vec![event.position];
            all.extend(event.predicted_position);
            all
        }
        PlatformInput::LongPress(event) => vec![event.start_position, event.position],
        PlatformInput::Scroll(event) => match event.delta {
            ScrollDelta::Pixels(delta) => vec![event.position, delta],
            ScrollDelta::Lines(lines) => vec![event.position, at(lines.x, lines.y)],
        },
        PlatformInput::FileDrop(FileDropEvent::Pending { position }) => vec![position],
        other => panic!("no expectation for {other:?}"),
    }
}

#[test]
fn every_event_position_is_converted() {
    let position = at(100.0, 50.0);
    let logical = at(80.0, 40.0);
    for input in [
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            ..Default::default()
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            ..Default::default()
        }),
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            ..Default::default()
        }),
        PlatformInput::MouseExited(MouseExitEvent {
            position,
            ..Default::default()
        }),
        PlatformInput::FileDrop(FileDropEvent::Pending { position }),
        PlatformInput::Touch(TouchEvent {
            position,
            ..Default::default()
        }),
    ] {
        let label = format!("{input:?}");
        assert_eq!(converted(input), [logical], "{label}");
    }
    assert_eq!(
        converted(PlatformInput::Touch(TouchEvent {
            position,
            predicted_position: Some(at(110.0, 60.0)),
            ..Default::default()
        })),
        [logical, at(88.0, 48.0)]
    );
    assert_eq!(
        converted(PlatformInput::LongPress(LongPressEvent {
            start_position: position,
            position: at(110.0, 60.0),
            ..Default::default()
        })),
        [logical, at(88.0, 48.0)]
    );
}

/// A trackpad's distance is on the screen, a wheel's is in lines of text.
#[test]
fn scroll_distances_are_converted_and_lines_are_not() {
    let scroll = |delta| {
        PlatformInput::Scroll(ScrollEvent {
            position: at(100.0, 50.0),
            delta,
            ..Default::default()
        })
    };
    assert_eq!(
        converted(scroll(ScrollDelta::Pixels(at(0.0, -25.0)))),
        [at(80.0, 40.0), at(0.0, -20.0)]
    );
    assert_eq!(
        converted(scroll(ScrollDelta::Lines(point(0.0, -3.0)))),
        [at(80.0, 40.0), at(0.0, -3.0)]
    );
}
