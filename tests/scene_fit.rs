//! Host tests for the window fit after a scene geometry change (std only).
//! The scene delegate resets exactly the transforms and sets exactly the
//! frames `fit` returns, and records the codes `codes` returns
//! (`src/window/scene.rs`, `scene_geometry_changed`).
#[path = "../src/window/scene_fit.rs"]
mod scene_fit;

use scene_fit::{Affine, CODES, Fit, Frame, Placement, TOLERANCE, codes, fit};

/// The owner's external-display window (TestFlight 0.1.1, 2026-11-26),
/// measured from the screenshot at 1.44 px per point: a scene about 1467 by
/// 750 pt, with the drawing kept about 1142 pt wide and shifted right by
/// about 325 pt.
const SCENE: Frame = Frame::new(0.0, 0.0, 1467.0, 750.0);
const STALE_WINDOW: Frame = Frame::new(325.0, 0.0, 1142.0, 750.0);

/// The owner's stretched external-display window (SH1-434, 2026-11-29),
/// measured from two screenshots (`screenshot-measure-2.txt` of plan task
/// e5707a864f7543cb): GPUI laid out a 743 by 1119 pt drawing, shown 1.84
/// times wider than tall. The vertical factor is not observed, so it is 1
/// here and the scene is 743 x 1.84 = 1367 pt wide. [Inferred]
const DRAWN: Frame = Frame::new(0.0, 0.0, 743.0, 1119.0);
const STRETCHED_SCENE: Frame = Frame::new(0.0, 0.0, 1367.0, 1119.0);
const STRETCH: Affine = Affine {
    a: 1.84,
    ..Affine::IDENTITY
};

/// A window or view as UIKit reports one with no transform: bounds of its
/// frame's size at the origin.
fn untransformed(frame: Frame) -> Placement {
    Placement {
        frame,
        bounds: Frame::new(0.0, 0.0, frame.width, frame.height),
        transform: Affine::IDENTITY,
    }
}

/// A window or view whose `bounds` keep `drawn` and whose transform makes its
/// frame `frame`.
fn transformed(frame: Frame, drawn: Frame, transform: Affine) -> Placement {
    Placement {
        frame,
        bounds: drawn,
        transform,
    }
}

/// `fit` on untransformed placements, the inputs the frame-only check had.
fn fit_frames(scene: Frame, window: Frame, view: Frame) -> Fit {
    fit(scene, untransformed(window), untransformed(view))
}

#[test]
fn a_window_left_behind_by_a_wider_scene_fills_it_again() {
    let fit = fit_frames(SCENE, STALE_WINDOW, Frame::new(0.0, 0.0, 1142.0, 750.0));
    assert_eq!(fit.window, Some(SCENE));
    // The root view then takes the new window's bounds too.
    assert_eq!(fit.view, Some(SCENE));
}

#[test]
fn a_window_kept_at_the_origin_with_its_old_width_grows() {
    let old = Frame::new(0.0, 0.0, 1142.0, 750.0);
    let fit = fit_frames(SCENE, old, old);
    assert_eq!(fit.window, Some(SCENE));
    assert_eq!(fit.view, Some(SCENE));
}

#[test]
fn a_root_view_left_behind_in_a_resized_window_fills_it() {
    let fit = fit_frames(SCENE, SCENE, Frame::new(325.0, 0.0, 1142.0, 750.0));
    assert_eq!(fit.window, None);
    assert_eq!(fit.view, Some(SCENE));
}

#[test]
fn a_window_that_fills_its_scene_changes_nothing() {
    // Full screen on the iPad and a Mac window: the frames already match.
    for scene in [
        Frame::new(0.0, 0.0, 1376.0, 1032.0),
        Frame::new(0.0, 0.0, 1942.0, 1260.0),
        SCENE,
    ] {
        assert!(fit_frames(scene, scene, scene).is_empty(), "{scene:?}");
    }
}

#[test]
fn rounding_to_pixels_is_not_a_left_behind_frame() {
    let rounded = Frame::new(
        TOLERANCE,
        -TOLERANCE,
        SCENE.width + TOLERANCE,
        SCENE.height - TOLERANCE,
    );
    assert!(fit_frames(SCENE, rounded, rounded).is_empty());
    let past = Frame::new(0.0, 0.0, SCENE.width - 2.0 * TOLERANCE, SCENE.height);
    assert_eq!(fit_frames(SCENE, past, SCENE).window, Some(SCENE));
}

#[test]
fn a_scene_with_no_size_changes_nothing() {
    for scene in [
        Frame::new(0.0, 0.0, 0.0, 750.0),
        Frame::new(0.0, 0.0, 1467.0, 0.0),
        Frame::new(0.0, 0.0, f64::NAN, 750.0),
        Frame::new(f64::INFINITY, 0.0, 1467.0, 750.0),
    ] {
        assert_eq!(
            fit_frames(scene, STALE_WINDOW, STALE_WINDOW),
            Fit::default()
        );
    }
}

#[test]
fn a_scene_bounds_origin_still_puts_the_window_at_zero() {
    // A window's frame is in its scene's coordinates, so it starts at the
    // origin however the scene's bounds are reported.
    let scene = Frame::new(325.0, 40.0, 1467.0, 750.0);
    let fit = fit_frames(scene, scene, Frame::new(0.0, 0.0, 1467.0, 750.0));
    assert_eq!(fit.window, Some(SCENE));
    assert_eq!(fit.view, None);
}

#[test]
fn a_window_scaled_to_fill_its_scene_is_reset_and_resized() {
    // Its frame is the scaled bounding box, already the scene's.
    let window = transformed(STRETCHED_SCENE, DRAWN, STRETCH);
    let fit = fit(STRETCHED_SCENE, window, untransformed(DRAWN));
    assert!(fit.reset_window_transform);
    assert_eq!(fit.window, Some(STRETCHED_SCENE));
    // The root view then takes the window's new bounds too.
    assert!(!fit.reset_view_transform);
    assert_eq!(fit.view, Some(STRETCHED_SCENE));
}

#[test]
fn a_frame_that_matches_the_scene_does_not_hide_short_bounds() {
    // The frame-only check (PR 32) saw nothing here: the window's frame is the
    // scene's while its bounds keep the drawn size.
    let window = transformed(STRETCHED_SCENE, DRAWN, Affine::IDENTITY);
    let view = untransformed(STRETCHED_SCENE);
    let frames_only = fit_frames(STRETCHED_SCENE, window.frame, view.frame);
    assert!(frames_only.is_empty());
    let fit = fit(STRETCHED_SCENE, window, view);
    assert!(!fit.is_empty());
    assert_eq!(fit.window, Some(STRETCHED_SCENE));
    assert!(!fit.reset_window_transform);
}

#[test]
fn a_root_view_scaled_inside_a_fitted_window_is_reset() {
    let view = transformed(STRETCHED_SCENE, DRAWN, STRETCH);
    let fit = fit(STRETCHED_SCENE, untransformed(STRETCHED_SCENE), view);
    assert_eq!(fit.window, None);
    assert!(!fit.reset_window_transform);
    assert!(fit.reset_view_transform);
    assert_eq!(fit.view, Some(STRETCHED_SCENE));
}

#[test]
fn a_translated_window_is_reset_to_the_origin() {
    // The 2026-11-26 offset as a translation instead of a frame origin.
    let shift = Affine {
        tx: 325.0,
        ..Affine::IDENTITY
    };
    let window = transformed(Frame::new(325.0, 0.0, 1467.0, 750.0), SCENE, shift);
    let fit = fit(SCENE, window, untransformed(SCENE));
    assert!(fit.reset_window_transform);
    assert_eq!(fit.window, Some(SCENE));
    assert_eq!(fit.view, None);
    assert!(!fit.reset_view_transform);
}

#[test]
fn a_window_that_fills_its_scene_untransformed_changes_nothing() {
    // Full screen on the iPad, a Mac window, and the fitted external display.
    for scene in [
        Frame::new(0.0, 0.0, 1376.0, 1032.0),
        Frame::new(0.0, 0.0, 1942.0, 1260.0),
        STRETCHED_SCENE,
    ] {
        let fit = fit(scene, untransformed(scene), untransformed(scene));
        assert_eq!(fit, Fit::default(), "{scene:?}");
    }
}

#[test]
fn a_transform_within_rounding_counts_as_identity() {
    let nearly = Affine {
        a: 1.0 + 1e-9,
        d: 1.0 - 1e-9,
        tx: TOLERANCE,
        ty: -TOLERANCE,
        ..Affine::IDENTITY
    };
    let placement = transformed(STRETCHED_SCENE, STRETCHED_SCENE, nearly);
    assert!(fit(STRETCHED_SCENE, placement, placement).is_empty());
    for past in [
        Affine {
            a: 1.0 + 1e-4,
            ..Affine::IDENTITY
        },
        Affine {
            b: 1e-4,
            ..Affine::IDENTITY
        },
        Affine {
            ty: 2.0 * TOLERANCE,
            ..Affine::IDENTITY
        },
        Affine {
            d: f64::NAN,
            ..Affine::IDENTITY
        },
    ] {
        let placement = transformed(STRETCHED_SCENE, STRETCHED_SCENE, past);
        let fit = fit(STRETCHED_SCENE, placement, untransformed(STRETCHED_SCENE));
        assert!(fit.reset_window_transform, "{past:?}");
        assert_eq!(fit.window, Some(STRETCHED_SCENE), "{past:?}");
    }
}

#[test]
fn a_non_drawable_scene_changes_nothing_even_when_transformed() {
    let window = transformed(STRETCHED_SCENE, DRAWN, STRETCH);
    for scene in [
        Frame::new(0.0, 0.0, 0.0, 1119.0),
        Frame::new(0.0, 0.0, f64::NAN, 1119.0),
    ] {
        assert!(!scene.drawable());
        assert_eq!(fit(scene, window, window), Fit::default());
    }
}

#[test]
fn codes_name_each_finding_once() {
    let scaled_window = fit(
        STRETCHED_SCENE,
        transformed(STRETCHED_SCENE, DRAWN, STRETCH),
        untransformed(DRAWN),
    );
    assert_eq!(
        codes(scaled_window, false),
        [
            "scene_fit_view_refit",
            "scene_fit_window_refit",
            "scene_fit_window_transformed"
        ]
    );
    let short_bounds = fit(
        STRETCHED_SCENE,
        transformed(STRETCHED_SCENE, DRAWN, Affine::IDENTITY),
        untransformed(STRETCHED_SCENE),
    );
    assert_eq!(codes(short_bounds, false), ["scene_fit_window_refit"]);
    let scaled_view = fit(
        STRETCHED_SCENE,
        untransformed(STRETCHED_SCENE),
        transformed(STRETCHED_SCENE, DRAWN, STRETCH),
    );
    assert_eq!(
        codes(scaled_view, true),
        [
            "scene_fit_interactive",
            "scene_fit_view_refit",
            "scene_fit_view_transformed"
        ]
    );
    let shift = Affine {
        tx: 325.0,
        ..Affine::IDENTITY
    };
    let translated = fit(
        SCENE,
        transformed(Frame::new(325.0, 0.0, 1467.0, 750.0), SCENE, shift),
        untransformed(SCENE),
    );
    assert_eq!(
        codes(translated, false),
        ["scene_fit_window_refit", "scene_fit_window_transformed"]
    );
    let in_place = fit(SCENE, untransformed(SCENE), untransformed(SCENE));
    assert_eq!(codes(in_place, false), ["scene_fit_in_place"]);
    assert_eq!(
        codes(in_place, true),
        ["scene_fit_in_place", "scene_fit_interactive"]
    );
}

#[test]
fn every_code_is_static_and_sorted() {
    assert!(CODES.windows(2).all(|pair| pair[0] < pair[1]), "{CODES:?}");
    for code in CODES {
        assert!(
            code.starts_with("scene_fit_")
                && code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "{code}"
        );
    }
    // `codes` returns only listed codes, and every listed code is reachable.
    let mut produced = Vec::new();
    for reset_window_transform in [false, true] {
        for reset_view_transform in [false, true] {
            for interactive in [false, true] {
                let fit = Fit {
                    window: reset_window_transform.then_some(SCENE),
                    view: reset_view_transform.then_some(SCENE),
                    reset_window_transform,
                    reset_view_transform,
                };
                let found = codes(fit, interactive);
                assert!(found.windows(2).all(|pair| pair[0] < pair[1]), "{found:?}");
                produced.extend(found);
            }
        }
    }
    produced.sort_unstable();
    produced.dedup();
    assert_eq!(produced, CODES.to_vec());
}
