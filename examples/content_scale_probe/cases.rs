//! The fixture's cases. At each scale the geometry GPUI reports comes first,
//! then what it drew, then each native counterpart of something drawn, so a
//! missing conversion fails at the check of its own path.

use super::{
    ANCHOR, BUTTON, CELL, LABEL, Patch, Probe, ROW, SELECTED, SELECTION, Seen, check, native,
    record,
    screen::{self, Native, Popover, Rect, close},
    uikit,
};
use herdr_uikit::{
    NativeEditAvailability, NativeInlineFieldEvent, NativeInlineFieldHandle,
    NativeInlineFieldRequest, NativeInlineFieldStyle, NativeSearchEvent, NativeSearchItem,
    NativeSearchRequest, NativeSearchResults, NativeSearchSection, NativeSearchStyle,
    dismiss_native_edit_menu, input_mode_indicator_state, present_native_edit_menu,
    present_native_inline_field, present_native_search, set_native_edit_availability,
    set_window_content_scale, window_content_scale,
};
use objc2_ui_kit::{UIView, UIWindow};

/// One device pixel of the Simulator's 2x display, and rounding.
const PIXEL: f64 = 0.51;

/// `patch` at `scale`, in points.
fn scaled(patch: Patch, scale: f32) -> Rect {
    [patch.x, patch.y, patch.w, patch.h].map(|v| f64::from(v) * f64::from(scale))
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn stop<T>(name: &str) -> T {
    check(false, name);
    std::process::exit(2)
}

pub(super) async fn run(probe: Probe) {
    probe.sleep(500).await;
    let Some(window) = native::gpui_window(probe.mtm) else {
        return stop("gpui-window");
    };
    if let Some(root) = window.rootViewController().and_then(|r| r.viewIfLoaded()) {
        native::phase_label(&root, probe.mtm);
    }
    native::set_phase("starting");
    let Some(text_view) = native::gpui_text_view(&window) else {
        return stop("gpui-text-view");
    };
    let ready = probe.wait(10_000, |_| text_view.isFirstResponder()).await;
    check(ready, "gpui-text-view-first-responder");
    // Let the keyboard's own insets settle before they are compared.
    probe.sleep(1_500).await;

    let base = at_rest(&probe);
    check(base.content_scale == 1.0, "windows-open-at-1.0");
    // Zero insets would agree at every scale.
    check(
        base.keyboard > 0.0 && base.controls.iter().any(|edge| *edge > 0.0),
        "insets-to-compare",
    );
    refused(&probe).await;
    // Every tap comes before the first native field: once the keyboard has
    // moved between the two, XCUITest can wait a minute for each tap.
    for scale in [1.0, 1.25, 2.0, 1.0] {
        rescale(&probe, &window, scale).await;
        geometry(&probe, &window, &base, scale);
        let shot = drawing(&probe, &window, scale).await;
        text(&probe, &text_view, &shot, scale);
        taps(&probe, &shot, scale).await;
    }
    check(at_rest(&probe) == base, "back-at-1.0-nothing-differs");
    let mut at_one = None;
    for scale in [1.0, 1.25, 2.0] {
        rescale(&probe, &window, scale).await;
        let shot = drawing(&probe, &window, scale).await;
        inline_field(&probe, &window, &shot, scale).await;
        edit_menu(&probe, &shot, scale).await;
        search_panel(&probe, &window, &shot, scale, &mut at_one).await;
    }
    last_value_wins(&probe).await;
    field_follows(&probe, &window).await;
    native::set_phase("done");
    eprintln!("SCALE_PASS");
}

/// The geometry of the last render.
fn at_rest(probe: &Probe) -> Seen {
    let seen = probe
        .log
        .borrow()
        .seen
        .iter()
        .rfind(|s| s.by == "render")
        .cloned();
    seen.unwrap_or_else(|| stop("a-render-was-seen"))
}

/// Values outside 1.0 to 3.0 change nothing.
async fn refused(probe: &Probe) {
    let before = probe.log.borrow().seen.len();
    for value in [f32::NAN, f32::INFINITY, -1.0, 0.0, 0.8, 3.5] {
        check(
            !set_window_content_scale(probe.any(), value),
            &format!("refuses-{value}"),
        );
    }
    probe.sleep(300).await;
    let bounds = probe.log.borrow().seen[before..]
        .iter()
        .filter(|s| s.by == "bounds")
        .count();
    check(
        bounds == 0 && window_content_scale(probe.any()) == 1.0,
        "refused-values-change-nothing",
    );
}

/// How often UIKit was asked to read the caret again.
fn caret_reads(probe: &Probe) -> u64 {
    input_mode_indicator_state(probe.any()).map_or(0, |state| state.needs_update_calls)
}

/// Sets `scale` inside a GPUI update. The update ends in the geometry it began
/// with; then everything changes at once, and setting it again does nothing.
async fn rescale(probe: &Probe, window: &UIWindow, scale: f32) {
    let previous = window_content_scale(probe.any());
    let old = at_rest(probe);
    let reads = caret_reads(probe);
    let before = probe.log.borrow().seen.len();
    let mut same = false;
    probe.update(|_, window, _| {
        let handle = window.window_handle();
        let sizes = |w: &gpui::Window| (w.viewport_size(), w.scale_factor(), w.insets());
        let old = sizes(window);
        same = set_window_content_scale(handle, scale)
            && old == sizes(window)
            && window_content_scale(handle) == previous;
    });
    check(same, &format!("set-to-{scale}-waits-for-the-update"));
    let applied = probe
        .wait(5_000, |p| {
            at_rest(p).content_scale == scale && window_content_scale(p.any()) == scale
        })
        .await;
    check(applied, &format!("set-to-{scale}-in-force"));
    let count = |p: &Probe, from: usize| {
        p.log.borrow().seen[from..]
            .iter()
            .filter(|s| s.by == "bounds")
            .count()
    };
    probe.sleep(300).await;
    check(
        count(probe, before) == usize::from(previous != scale),
        &format!("set-to-{scale}-is-one-change"),
    );
    // The caret keeps its place in GPUI's pixels and moves in UIKit's points.
    let reads = caret_reads(probe) - reads;
    record(format!("{scale}: caret read again {reads} times"));
    check(
        (reads > 0) == (previous != scale),
        &format!("set-to-{scale}-rereads-the-caret"),
    );
    // Neither the observer nor any render saw values of two scales mixed.
    let uikit = native_geometry(window);
    let mixed = probe.log.borrow().seen[before..]
        .iter()
        .find(|s| !consistent(s, &uikit, &old))
        .cloned();
    record(format!("{scale}: UIKit {uikit:?}, mixed {mixed:?}"));
    check(mixed.is_none(), &format!("set-to-{scale}-is-consistent"));
    let before = probe.log.borrow().seen.len();
    check(
        set_window_content_scale(probe.any(), scale),
        &format!("set-to-{scale}-again"),
    );
    probe.sleep(300).await;
    check(
        count(probe, before) == 0,
        &format!("set-to-{scale}-again-does-nothing"),
    );
}

fn native_geometry(window: &UIWindow) -> Native {
    screen::native_geometry(window).unwrap_or_else(|| stop("uikit-geometry-readable"))
}

/// Whether one reading's size, scale factor and safe area are UIKit's at the
/// content scale read with them, and its keyboard and window controls cover
/// the points they covered in `old`.
fn consistent(seen: &Seen, uikit: &Native, old: &Seen) -> bool {
    let scale = f64::from(seen.content_scale);
    let points = |value: f32| f64::from(value) * scale;
    let old_points = |value: f32| f64::from(value) * f64::from(old.content_scale);
    near(points(seen.viewport.0), uikit.size.0, 0.01)
        && near(points(seen.viewport.1), uikit.size.1, 0.01)
        && near(
            f64::from(seen.scale_factor),
            uikit.display_scale * scale,
            1e-4,
        )
        && seen
            .safe_area
            .iter()
            .zip(uikit.safe_area)
            .all(|(seen, uikit)| near(points(*seen), uikit, 0.01))
        && near(points(seen.keyboard), old_points(old.keyboard), 0.01)
        && seen
            .controls
            .iter()
            .zip(old.controls)
            .all(|(seen, old)| near(points(*seen), old_points(old), 0.01))
}

/// The keyboard and window control insets cover the points they cover at 1.0,
/// and the drawable keeps the view's pixels.
fn geometry(probe: &Probe, window: &UIWindow, base: &Seen, scale: f32) {
    let seen = at_rest(probe);
    let uikit = native_geometry(window);
    record(format!("{scale}: GPUI {seen:?}"));
    let points = |value: f32| f64::from(value) * f64::from(scale);
    check(
        near(points(seen.keyboard), f64::from(base.keyboard), 0.01),
        &format!("keyboard-inset-at-{scale}"),
    );
    check(
        seen.controls
            .iter()
            .zip(base.controls)
            .all(|(seen, base)| near(points(*seen), f64::from(base), 0.01)),
        &format!("window-controls-at-{scale}"),
    );
    check(
        uikit.drawable
            == (
                (uikit.size.0 * uikit.display_scale).round(),
                (uikit.size.1 * uikit.display_scale).round(),
            )
            && uikit.contents_scale == uikit.display_scale,
        &format!("drawable-is-the-views-at-{scale}"),
    );
}

/// Where each element was drawn.
struct Drawing {
    button: Rect,
    label: Rect,
    selection: Rect,
    anchor: Rect,
}

/// Everything GPUI drew is `scale` times as large and as far from the origin.
async fn drawing(probe: &Probe, window: &UIWindow, scale: f32) -> Drawing {
    // A busy Mac can show the frame late. The fixture draws nothing more by
    // itself, so a frame that was lost stays lost and fails below.
    let mut shots = 0;
    let shown = |shot: &(_, _)| {
        screen::drawn(shot, BUTTON.color)
            .is_some_and(|found| close(found, scaled(BUTTON, scale), PIXEL))
    };
    let shot = loop {
        let Some(shot) = uikit::screenshot(window) else {
            return stop("screenshot");
        };
        shots += 1;
        if shown(&shot) || shots == 20 {
            break shot;
        }
        probe.sleep(250).await;
    };
    record(format!("{scale}: {} pictures of an older frame", shots - 1));
    let find = |patch: Patch, name: &str| {
        let found = screen::drawn(&shot, patch.color);
        let expected = scaled(patch, scale);
        let middle = screen::middle(&shot, expected);
        record(format!(
            "{scale}: {name} drawn {found:?} of {expected:?}, middle {middle:?}"
        ));
        check(
            found.is_some_and(|found| close(found, expected, PIXEL)),
            &format!("{name}-drawn-at-{scale}"),
        );
        found.unwrap_or_default()
    };
    Drawing {
        button: find(BUTTON, "button"),
        label: find(LABEL, "label"),
        selection: find(SELECTION, "selection"),
        anchor: find(ANCHOR, "anchor"),
    }
}

/// UIKit's caret, IME and accessibility rectangles lie on the drawn cells, and
/// a point on a drawn cell finds that cell.
fn text(probe: &Probe, view: &UIView, drawn: &Drawing, scale: f32) {
    let [left, top, width, height] = drawn.selection;
    let first = screen::first_rect(view, SELECTED.start as isize, SELECTED.end as isize);
    record(format!("{scale}: first rect {first:?}"));
    check(
        first.is_some_and(|first| close(first, drawn.selection, PIXEL)),
        &format!("ime-rect-on-drawn-text-at-{scale}"),
    );
    // The caret is UIKit's, two points wide, at the selection's left edge.
    let expected = [left, top, 2.0, height];
    let caret = uikit::uikit_caret(view);
    record(format!("{scale}: caret {caret:?} of {expected:?}"));
    check(
        caret.is_some_and(|caret| close(caret, expected, PIXEL)),
        &format!("caret-on-drawn-text-at-{scale}"),
    );
    let frame = screen::accessibility_frame(view);
    record(format!("{scale}: accessibility frame {frame:?}"));
    check(
        close(frame, expected, PIXEL),
        &format!("accessibility-caret-at-{scale}"),
    );
    let last = SELECTED.end - 1;
    let x = left + width - width / 6.0;
    let offset = screen::closest_offset(view, x, top + height / 2.0);
    let queried = probe.log.borrow().queried;
    record(format!("{scale}: offset {offset:?} from {queried:?}"));
    check(
        offset == isize::try_from(last).ok()
            && queried
                .is_some_and(|at| near(f64::from(at.y), f64::from(ROW.1 + CELL.1 / 2.0), 0.5)),
        &format!("point-finds-drawn-cell-at-{scale}"),
    );
}

/// Finger taps just inside two opposite corners of the drawn button hit it,
/// and one just outside does not.
async fn taps(probe: &Probe, drawn: &Drawing, scale: f32) {
    let [x, y, w, h] = drawn.button;
    for (tap_x, tap_y, inside) in [
        (x + 3.0, y + 3.0, true),
        (x + w - 3.0, y + h - 3.0, true),
        (x + w + 4.0, y + h + 4.0, false),
    ] {
        let (hits, misses) = {
            let log = probe.log.borrow();
            (log.hits.len(), log.misses.len())
        };
        let clicked = probe.tap(tap_x, tap_y).await;
        let (hit, at) = {
            let log = probe.log.borrow();
            let hit = log.hits.len() > hits;
            let missed = log.misses.len() > misses;
            let at = if hit {
                log.hits.last().copied()
            } else {
                log.misses.last().copied().filter(|_| missed)
            };
            (hit, at)
        };
        record(format!("{scale}: tap {tap_x},{tap_y} hit={hit} at {at:?}"));
        check(
            clicked && hit == inside,
            &format!(
                "tap-{}-button-at-{scale}",
                if inside { "hits" } else { "beside" }
            ),
        );
        check(
            at.is_some_and(|at| {
                near(f64::from(at.x) * f64::from(scale), tap_x, 1.0)
                    && near(f64::from(at.y) * f64::from(scale), tap_y, 1.0)
            }),
            &format!("tap-position-at-{scale}"),
        );
    }
}

/// The inline field's box over a label drawn at `label`.
fn field_box(label: Rect, scale: f32) -> Rect {
    let style = NativeInlineFieldStyle::default();
    let points = |value: f32| f64::from(value) * f64::from(scale);
    let [x, y, w, h] = label;
    [
        x - points(style.outset_h),
        y - points(style.outset_v),
        (w + 2.0 * points(style.outset_h)).max(points(style.min_width)),
        h + 2.0 * points(style.outset_v),
    ]
}

async fn open_field(probe: &Probe) -> NativeInlineFieldHandle {
    let request = NativeInlineFieldRequest {
        frame: LABEL.bounds(),
        text: "session-search".into(),
        ..NativeInlineFieldRequest::default()
    };
    let Ok((handle, mut events)) = present_native_inline_field(probe.any(), request) else {
        return stop("inline-field-accepted");
    };
    let opened = probe
        .wait(5_000, |_| {
            events.try_next() == Some(NativeInlineFieldEvent::Opened)
        })
        .await;
    check(opened, "inline-field-opened");
    handle
}

/// Waits until GPUI's text view has first responder again.
async fn settled(probe: &Probe, name: &str) {
    let restored = probe
        .wait(10_000, |p| {
            herdr_uikit::native_modal_active(p.any()) == Some(false)
                && native::gpui_window(p.mtm).is_some_and(|w| native::gpui_first_responders(&w).1)
        })
        .await;
    check(restored, name);
    probe.sleep(600).await;
}

fn covers(window: &UIWindow, expected: Rect, scale: f32, name: &str) {
    let Some((field, shown)) = screen::inline_field(window) else {
        return stop("inline-field-found");
    };
    let font = screen::font_size(field.font());
    record(format!(
        "{scale}: field {shown:?} of {expected:?}, font {font}"
    ));
    check(close(shown, expected, PIXEL), &format!("{name}-at-{scale}"));
    let size = NativeInlineFieldStyle::default().font_size * scale;
    check(
        near(font, f64::from(size), 0.01),
        &format!("{name}-font-at-{scale}"),
    );
}

async fn inline_field(probe: &Probe, window: &UIWindow, drawn: &Drawing, scale: f32) {
    let handle = open_field(probe).await;
    covers(
        window,
        field_box(drawn.label, scale),
        scale,
        "inline-field-covers-label",
    );
    drop(handle);
    settled(probe, "inline-field-closed").await;
}

/// The menu stands centered over the point it was asked for, right above or
/// below it.
async fn edit_menu(probe: &Probe, drawn: &Drawing, scale: f32) {
    let available = NativeEditAvailability {
        copy: true,
        paste: true,
        ..NativeEditAvailability::default()
    };
    set_native_edit_availability(probe.any(), Some(available));
    let Some(token) = present_native_edit_menu(probe.any(), ANCHOR.bounds().center()) else {
        return stop("edit-menu-accepted");
    };
    let shown = probe
        .wait(5_000, |p| screen::edit_menu(p.mtm).is_some())
        .await;
    // Its frame grows into place.
    probe.sleep(700).await;
    let menu = screen::edit_menu(probe.mtm);
    if !shown {
        for line in screen::dump(probe.mtm) {
            record(line);
        }
    }
    let [x, y, w, h] = drawn.anchor;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    record(format!("{scale}: menu {menu:?} for {x},{y}"));
    check(
        menu.is_some_and(|[left, top, width, height]| {
            let gap = (top - y).max(y - (top + height));
            near(left + width / 2.0, x, 2.0) && (0.0..=24.0).contains(&gap)
        }),
        &format!("edit-menu-at-its-point-at-{scale}"),
    );
    check(
        dismiss_native_edit_menu(probe.any(), token),
        "edit-menu-dismissed",
    );
    set_native_edit_availability(probe.any(), None);
    let gone = probe
        .wait(5_000, |p| screen::edit_menu(p.mtm).is_none())
        .await;
    check(gone, "edit-menu-gone");
}

/// The panel is anchored at the drawn element and is `scale` times as large,
/// its texts, their distances from its left edge and its section header
/// included; `at_one` is the panel at 1.0, from the first call.
async fn search_panel(
    probe: &Probe,
    window: &UIWindow,
    drawn: &Drawing,
    scale: f32,
    at_one: &mut Option<Popover>,
) {
    let request = NativeSearchRequest {
        anchor: ANCHOR.bounds(),
        presentation: Default::default(),
        title: "Search".into(),
        cancel_label: "Cancel".into(),
        cancel_accessibility_label: "Cancel search".into(),
        placeholder: "Name".into(),
        query: String::new(),
        width: 260.0,
        height: 230.0,
        style: NativeSearchStyle::default(),
        results: NativeSearchResults {
            status: Some("1 space".into()),
            sections: vec![NativeSearchSection {
                title: "SPACES".into(),
                items: vec![NativeSearchItem {
                    id: 1,
                    title: "first".into(),
                    detail: "pro-dev".into(),
                    dot: Some(gpui::rgb(0x88c0d0)),
                    accessibility_label: "Open first".into(),
                }],
            }],
            ..NativeSearchResults::default()
        },
    };
    let Ok((handle, mut events)) = present_native_search(probe.any(), request) else {
        return stop("search-accepted");
    };
    let opened = probe
        .wait(5_000, |_| {
            events.try_next() == Some(NativeSearchEvent::Opened)
        })
        .await;
    check(opened, "search-opened");
    probe.sleep(700).await;
    let Some(popover) = screen::popover(window) else {
        return stop("search-popover-found");
    };
    record(format!(
        "{scale}: popover {:?} from {:?}, header {:?}, texts {:?}",
        popover.content, popover.anchor, popover.header, popover.texts
    ));
    check(
        close(popover.anchor, drawn.anchor, PIXEL),
        &format!("search-anchor-on-drawn-element-at-{scale}"),
    );
    check(
        near(popover.content[2], 260.0 * f64::from(scale), 1.0),
        &format!("search-width-at-{scale}"),
    );
    let style = NativeSearchStyle::default();
    for (text, size) in [
        ("Search", style.title_size),
        ("1 space", style.caption_size),
        ("first", style.body_size),
        ("pro-dev", style.caption_size),
    ] {
        let shown = popover.texts.iter().find(|shown| shown.shown == text);
        check(
            shown.is_some_and(|shown| near(shown.font, f64::from(size * scale), 0.01)),
            &format!("search-font-of-{text}-at-{scale}"),
        );
    }
    let one = at_one.as_ref().unwrap_or(&popover);
    // UIKit places the placeholder in its field, and centers "Cancel", whose
    // letter spacing depends on its size.
    let placed = |text: &&screen::Text| !["Name", "Cancel"].contains(&text.shown.as_str());
    for text in one.texts.iter().filter(placed) {
        let shown = popover.texts.iter().find(|shown| shown.shown == text.shown);
        check(
            shown.is_some_and(|shown| near(shown.left, text.left * f64::from(scale), 1.0)),
            &format!("search-left-of-{}-at-{scale}", text.shown),
        );
    }
    let cut = popover.texts.iter().find(|shown| !shown.fits);
    if let Some(cut) = cut {
        record(format!("{scale}: cut off {cut:?}"));
    }
    check(cut.is_none(), &format!("search-texts-fit-at-{scale}"));
    let header = one.header.map(|r| r.map(|v| v * f64::from(scale)));
    check(
        popover
            .header
            .zip(header)
            .is_some_and(|(header, expected)| close(header, expected, 1.0)),
        &format!("search-header-at-{scale}"),
    );
    at_one.get_or_insert(popover);
    drop(handle);
    settled(probe, "search-closed").await;
}

/// Two values set in one update are one change, to the second.
async fn last_value_wins(probe: &Probe) {
    let before = probe.log.borrow().seen.len();
    probe.update(|_, window, _| {
        let handle = window.window_handle();
        set_window_content_scale(handle, 1.0);
        set_window_content_scale(handle, 1.25);
    });
    let applied = probe
        .wait(5_000, |p| at_rest(p).content_scale == 1.25)
        .await;
    probe.sleep(300).await;
    let scales: Vec<f32> = probe.log.borrow().seen[before..]
        .iter()
        .filter(|s| s.by == "bounds")
        .map(|s| s.content_scale)
        .collect();
    record(format!("two values in one update: {scales:?}"));
    check(applied && scales == [1.25], "last-value-wins");
}

/// A field that is open while the scale changes keeps covering its label.
async fn field_follows(probe: &Probe, window: &UIWindow) {
    let handle = open_field(probe).await;
    for scale in [2.0, 1.25, 1.0] {
        set_window_content_scale(probe.any(), scale);
        let applied = probe
            .wait(5_000, |p| at_rest(p).content_scale == scale)
            .await;
        check(applied, "scale-changes-under-the-field");
        probe.sleep(200).await;
        covers(
            window,
            field_box(scaled(LABEL, scale), scale),
            scale,
            "open-inline-field-follows",
        );
    }
    drop(handle);
    settled(probe, "open-inline-field-closed").await;
}
