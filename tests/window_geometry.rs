//! Host tests for the conversion from UIKit's values to `WindowGeometry`
//! (`src/window/geometry.rs`, read by `herdr_uikit::window_geometry`), with
//! the numbers of the owner's external-display pictures (std only).
#[path = "../src/window/geometry.rs"]
mod geometry;

use geometry::{Reading, WindowGeometry};

const IDENTITY: [f64; 4] = [1.0, 0.0, 0.0, 1.0];

fn reading(
    scene: (f64, f64),
    window: (f64, f64),
    window_transform: [f64; 4],
    view: (f64, f64),
) -> Reading {
    Reading {
        scene,
        window,
        window_transform,
        view,
        screen: (1920.0, 1080.0),
        screen_scale: 2.0,
        external_screen: true,
    }
}

#[test]
fn a_stretched_window_reports_one_size_everywhere() {
    // The system stretched the drawing: no value differs.
    let size = (744.0, 1133.0);
    let g = reading(size, size, IDENTITY, size).geometry();
    assert_eq!((g.scene, g.window, g.view), (size, size, size));
    assert_eq!(g.window_scale, (1.0, 1.0));
}

#[test]
fn a_transformed_window_reports_its_scale_and_its_old_bounds() {
    let (scene, bounds) = ((1100.0, 770.0), (744.0, 1133.0));
    let transform = [scene.0 / bounds.0, 0.0, 0.0, scene.1 / bounds.1];
    let g = reading(scene, bounds, transform, bounds).geometry();
    assert_eq!((g.scene, g.window, g.view), (scene, bounds, bounds));
    assert_eq!(g.window_scale, (scene.0 / bounds.0, scene.1 / bounds.1));
}

#[test]
fn a_normal_window_has_no_scale() {
    let size = (1100.0, 770.0);
    let g = reading(size, size, IDENTITY, size).geometry();
    assert_eq!(g.window_scale, (1.0, 1.0));
    assert_eq!((g.scene, g.window, g.view), (size, size, size));
}

#[test]
fn a_rotation_is_not_a_scale() {
    let size = (1100.0, 770.0);
    let g = reading(size, size, [0.0, 1.0, -1.0, 0.0], size).geometry();
    assert_eq!(g.window_scale, (1.0, 1.0));
}

#[test]
fn the_screen_values_pass_through() {
    let size = (1100.0, 770.0);
    let g: WindowGeometry = reading(size, size, IDENTITY, size).geometry();
    assert_eq!(g.screen, (1920.0, 1080.0));
    assert_eq!(g.screen_scale, 2.0);
    assert!(g.external_screen);
}
