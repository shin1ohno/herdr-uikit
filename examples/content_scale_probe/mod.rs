#[allow(
    dead_code,
    reason = "shared with the premise probe; this fixture uses a subset"
)]
#[path = "../native_search_premise/native.rs"]
mod native;
#[allow(
    dead_code,
    reason = "shared with the input mode probe; this fixture uses a subset"
)]
#[path = "../input_mode_probe/uikit.rs"]
mod uikit;

mod cases;
mod screen;

use gpui::{
    AnyWindowHandle, App, AsyncApp, Bounds, ClickEvent, Context, ElementInputHandler,
    EntityInputHandler, FocusHandle, Pixels, Point, UTF16Selection, Window, WindowHandle,
    WindowOptions, canvas, div, point, prelude::*, px, rgb, size,
};
use objc2::MainThreadMarker;
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    time::Duration,
};

/// An element of the fixture: its rectangle in GPUI pixels and its color,
/// which nothing else on the screen has.
#[derive(Clone, Copy)]
pub(super) struct Patch {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
}

impl Patch {
    pub fn bounds(self) -> Bounds<Pixels> {
        Bounds::new(point(px(self.x), px(self.y)), size(px(self.w), px(self.h)))
    }
}

/// The document is twelve cells in a row; three are drawn selected.
pub(super) const CELL: (f32, f32) = (12.0, 20.0);
pub(super) const TEXT: &str = "abcdefghijkl";
pub(super) const ROW: (f32, f32) = (97.0, 121.0);
pub(super) const SELECTED: Range<usize> = 4..7;
pub(super) const SELECTION: Patch = Patch {
    x: ROW.0 + 4.0 * CELL.0,
    y: ROW.1,
    w: 3.0 * CELL.0,
    h: CELL.1,
    color: 0x00ffff,
};
/// Counts the clicks that hit it.
pub(super) const BUTTON: Patch = Patch {
    x: 97.0,
    y: 203.0,
    w: 45.0,
    h: 27.0,
    color: 0xff00ff,
};
/// The label the native inline field covers.
pub(super) const LABEL: Patch = Patch {
    x: 97.0,
    y: 283.0,
    w: 131.0,
    h: 21.0,
    color: 0xffff00,
};
/// The search panel's and the edit menu's anchor.
pub(super) const ANCHOR: Patch = Patch {
    x: 241.0,
    y: 203.0,
    w: 33.0,
    h: 27.0,
    color: 0x00ff00,
};

/// The window's geometry as GPUI and the SDK gave it to the app at one moment.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seen {
    /// "bounds" from the window's bounds observer, "render" from a render.
    pub by: &'static str,
    pub content_scale: f32,
    pub viewport: (f32, f32),
    pub scale_factor: f32,
    pub safe_area: [f32; 4],
    pub keyboard: f32,
    pub controls: [f32; 4],
}

#[derive(Default)]
pub(super) struct Log {
    pub seen: Vec<Seen>,
    /// Clicks on the button, and where GPUI said they were.
    pub hits: Vec<Point<Pixels>>,
    /// Clicks anywhere else.
    pub misses: Vec<Point<Pixels>>,
    /// Where UIKit's point queries landed, in GPUI pixels.
    pub queried: Option<Point<Pixels>>,
}

pub(super) fn check(ok: bool, name: &str) {
    if ok {
        eprintln!("SCALE_CHECK: {name}");
    } else {
        eprintln!("SCALE_ASSERT: {name}");
        native::set_phase("failed");
        std::process::exit(2);
    }
}

pub(super) fn record(text: String) {
    eprintln!("SCALE_RECORD: {text}");
}

pub(super) struct Host {
    focus: FocusHandle,
    log: Rc<RefCell<Log>>,
}

impl Host {
    fn see(&self, by: &'static str, window: &Window) {
        let handle = window.window_handle();
        let edges = |e: gpui::Edges<Pixels>| [e.top, e.right, e.bottom, e.left].map(f32::from);
        let (viewport, insets) = (window.viewport_size(), window.insets());
        self.log.borrow_mut().seen.push(Seen {
            by,
            content_scale: herdr_uikit::window_content_scale(handle),
            viewport: (viewport.width.into(), viewport.height.into()),
            scale_factor: window.scale_factor(),
            safe_area: edges(insets.safe_area),
            keyboard: insets.ime.bottom.into(),
            controls: edges(herdr_uikit::window_control_insets(handle)),
        });
    }

    fn hit(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.log.borrow_mut().hits.push(event.position());
        cx.stop_propagation();
    }

    fn missed(&mut self, event: &ClickEvent, _: &mut Window, _: &mut Context<Self>) {
        self.log.borrow_mut().misses.push(event.position());
    }
}

fn patch(patch: Patch) -> gpui::Div {
    div()
        .absolute()
        .left(px(patch.x))
        .top(px(patch.y))
        .w(px(patch.w))
        .h(px(patch.h))
        .bg(rgb(patch.color))
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.see("render", window);
        let entity = cx.entity();
        let focus = self.focus.clone();
        div()
            .id("root")
            .size_full()
            .bg(rgb(0x1c1c22))
            .track_focus(&self.focus)
            .on_click(cx.listener(Self::missed))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(patch(SELECTION))
            .children(TEXT.chars().enumerate().map(|(index, cell)| {
                div()
                    .absolute()
                    .left(px(ROW.0 + index as f32 * CELL.0))
                    .top(px(ROW.1))
                    .text_size(px(14.0))
                    .line_height(px(CELL.1))
                    .text_color(rgb(0x808080))
                    .child(cell.to_string())
            }))
            .child(patch(BUTTON).id("button").on_click(cx.listener(Self::hit)))
            .child(
                patch(LABEL)
                    .text_size(px(14.0))
                    .line_height(px(LABEL.h))
                    .text_color(rgb(0x000000))
                    .child("session-search"),
            )
            .child(patch(ANCHOR))
    }
}

impl EntityInputHandler for Host {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let end = range.end.min(TEXT.len());
        let range = range.start.min(end)..end;
        *adjusted = Some(range.clone());
        TEXT.get(range).map(str::to_owned)
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(TEXT.len())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: SELECTED.start..SELECTED.start,
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let x = ROW.0 + range.start as f32 * CELL.0;
        let width = range.len() as f32 * CELL.0;
        Some(Bounds::new(
            point(px(x), px(ROW.1)),
            size(px(width), px(CELL.1)),
        ))
    }
    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.log.borrow_mut().queried = Some(at);
        let cell = ((f32::from(at.x) - ROW.0) / CELL.0).max(0.0) as usize;
        Some(cell.min(TEXT.len()))
    }
}

#[derive(Clone)]
pub(super) struct Probe {
    pub handle: WindowHandle<Host>,
    pub cx: AsyncApp,
    pub log: Rc<RefCell<Log>>,
    pub mtm: MainThreadMarker,
    requests: Rc<Cell<u32>>,
}

impl Probe {
    pub fn any(&self) -> AnyWindowHandle {
        self.handle.into()
    }
    pub async fn sleep(&self, ms: u64) {
        self.cx
            .background_executor()
            .timer(Duration::from_millis(ms))
            .await;
    }
    /// Polls `ready` every 50 ms for up to `ms`.
    pub async fn wait(&self, ms: u64, mut ready: impl FnMut(&Probe) -> bool) -> bool {
        for _ in 0..(ms / 50).max(1) {
            if ready(self) {
                return true;
            }
            self.sleep(50).await;
        }
        ready(self)
    }
    /// Runs `f` inside a GPUI update of the fixture's window.
    pub fn update(&self, f: impl FnOnce(&mut Host, &mut Window, &mut Context<Host>)) {
        let mut cx = self.cx.clone();
        if self.handle.update(&mut cx, f).is_err() {
            check(false, "fixture-window-update");
        }
    }
    /// Asks the XCUITest for a finger tap at `x`, `y` window points and waits
    /// until GPUI has had a click.
    pub async fn tap(&self, x: f64, y: f64) -> bool {
        let clicks = |p: &Self| {
            let log = p.log.borrow();
            log.hits.len() + log.misses.len()
        };
        let before = clicks(self);
        self.requests.set(self.requests.get() + 1);
        native::set_phase(&format!("act-{}-tap:{x:.2}:{y:.2}", self.requests.get()));
        self.wait(150_000, |p| clicks(p) > before).await
    }
}

pub fn run() {
    herdr_uikit::application().run(|cx: &mut App| {
        eprintln!(
            "SCALE_SCOPE: content scale geometry on a Simulator; iPadOS hardware, trackpad and IME UNVERIFIED"
        );
        let Some(mtm) = MainThreadMarker::new() else {
            check(false, "main-thread");
            return;
        };
        let log = Rc::new(RefCell::new(Log::default()));
        let shared = log.clone();
        let handle = match cx.open_window(WindowOptions::default(), |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                cx.observe_window_bounds(window, |host: &mut Host, window, _| {
                    host.see("bounds", window);
                })
                .detach();
                Host { focus, log: shared }
            })
        }) {
            Ok(handle) => handle,
            Err(error) => {
                eprintln!("SCALE_ASSERT: open-window {error:?}");
                std::process::exit(2);
            }
        };
        let probe = Probe {
            handle,
            cx: cx.to_async(),
            log,
            mtm,
            requests: Rc::default(),
        };
        cx.spawn(async move |_| cases::run(probe).await).detach();
    });
}
