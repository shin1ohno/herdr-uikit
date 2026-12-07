//! Host tests for the conversions between UIKit points and GPUI pixels. The
//! window code converts every value through `ContentScale`
//! (`src/window/convert.rs`, `src/window/text_input/geometry.rs`).
#[path = "../src/window/content_scale.rs"]
mod content_scale;

use content_scale::ContentScale;

/// The scales yebisu offers, and the largest this crate takes.
const SCALES: [f32; 7] = [1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 3.0];

/// Window sizes and positions in points, with one no pixel grid holds.
const POINTS: [f64; 9] = [0.0, 0.5, 1.0, 24.0, 59.5, 820.0, 1180.0, 1366.0, 333.333];

/// A hundredth of a device pixel on a 3x display, in points.
const CLOSE: f64 = 0.01 / 3.0;

fn scale(value: f32) -> ContentScale {
    ContentScale::new(value).unwrap_or_else(|| panic!("{value} is a valid content scale"))
}

#[test]
fn values_outside_the_range_are_rejected() {
    for value in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        0.0,
        0.8,
        0.999,
        3.001,
        f32::MAX,
    ] {
        assert_eq!(ContentScale::new(value), None, "{value}");
    }
    for value in SCALES {
        assert_eq!(scale(value).get(), value);
    }
    assert_eq!(scale(ContentScale::MIN), ContentScale::ONE);
    assert_eq!(scale(ContentScale::MAX).get(), 3.0);
}

/// Bit for bit: a window nobody scaled sees the values it saw before.
#[test]
fn one_is_the_identity() {
    let one = ContentScale::ONE;
    for points in POINTS {
        let logical = points as f32;
        assert_eq!(one.to_logical(points).to_bits(), logical.to_bits());
        assert_eq!(
            one.to_points(logical).to_bits(),
            f64::from(logical).to_bits()
        );
        for display in [1.0, 2.0, 3.0] {
            assert_eq!(
                one.snap_down(logical, display).to_bits(),
                ((logical * display).floor() / display).to_bits()
            );
            assert_eq!(
                one.snap_up(logical, display).to_bits(),
                ((logical * display).ceil() / display).to_bits()
            );
        }
    }
    for display in [1.0_f32, 2.0, 3.0] {
        assert_eq!(one.scale_factor(display).to_bits(), display.to_bits());
    }
}

#[test]
fn an_integral_scale_halves_the_window() {
    let two = scale(2.0);
    assert_eq!(two.to_logical(1180.0), 590.0);
    assert_eq!(two.to_logical(820.0), 410.0);
    assert_eq!(two.to_points(410.0), 820.0);
    assert_eq!(two.scale_factor(2.0), 4.0);
}

#[test]
fn a_fractional_scale_keeps_fractions() {
    let scale = scale(1.25);
    assert_eq!(scale.to_logical(1180.0), 944.0);
    // 834 points do not divide evenly: the logical size is not rounded.
    assert!((scale.to_logical(834.0) - 667.2).abs() < 1e-4);
    assert_eq!(scale.to_points(944.0), 1180.0);
    assert_eq!(scale.to_points(0.5), 0.625);
    assert_eq!(scale.scale_factor(2.0), 2.5);
}

#[test]
fn conversions_round_trip() {
    for value in SCALES {
        let scale = scale(value);
        for points in POINTS {
            let back = scale.to_points(scale.to_logical(points));
            assert!((back - points).abs() < CLOSE, "{points} at {value}: {back}");
            let logical = points as f32;
            let back = scale.to_logical(scale.to_points(logical));
            assert!(
                f64::from(back - logical).abs() < CLOSE,
                "{logical} at {value}: {back}"
            );
        }
    }
}

/// The logical window drawn with GPUI's scale factor covers the device pixels
/// the view covers, so content fills the drawable.
#[test]
fn the_logical_window_covers_the_drawable() {
    for value in SCALES {
        let scale = scale(value);
        for display in [1.0_f32, 2.0, 3.0] {
            for points in [744.0_f64, 820.0, 834.0, 1133.0, 1180.0, 1366.0] {
                let device = points * f64::from(display);
                let drawn = f64::from(scale.to_logical(points) * scale.scale_factor(display));
                assert!(
                    (drawn - device).abs() < 0.01,
                    "{points} at {value} on {display}x: {drawn} of {device}"
                );
            }
        }
    }
}

/// The grid is the display's, whatever the content scale: at 1.25 on a 2x
/// display GPUI draws its pixel 10.3 at device pixel 25.75, between 12.5 and
/// 13 points.
#[test]
fn edges_snap_to_the_display_grid() {
    let scale = scale(1.25);
    assert_eq!(scale.snap_down(10.3, 2.0), 12.5);
    assert_eq!(scale.snap_up(10.3, 2.0), 13.0);
    // An edge already on the grid stays there.
    assert_eq!(scale.snap_down(8.0, 2.0), 10.0);
    assert_eq!(scale.snap_up(8.0, 2.0), 10.0);
}

#[test]
fn an_unusable_display_scale_only_converts() {
    for display in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(scale(1.25).snap_down(10.0, display), 12.5);
        assert_eq!(scale(1.25).snap_up(10.0, display), 12.5);
        assert_eq!(ContentScale::ONE.snap_up(1.25, display), 1.25);
    }
}
