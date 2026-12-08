//! An editable document as GPUI's input handler. Text it receives goes to the
//! log beside the keys.

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{
    Bounds, Context, EntityInputHandler, IntoElement, Pixels, Point, Render, UTF16Selection,
    Window, div, point, px, size,
};

use super::log;

#[derive(Clone, Debug, Default)]
pub(super) struct Document {
    pub(super) text: Vec<u16>,
    pub(super) selection: Range<usize>,
    pub(super) marked: Option<Range<usize>>,
}

impl Document {
    pub(super) fn new(text: &str, selection: Range<usize>) -> Self {
        Self {
            text: text.encode_utf16().collect(),
            selection,
            marked: None,
        }
    }

    pub(super) fn string(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    /// Replaces `range`, the marked text or the selection, and returns where
    /// the new text is.
    fn replace(&mut self, range: Option<Range<usize>>, text: &str) -> Range<usize> {
        let range = range
            .or_else(|| self.marked.take())
            .unwrap_or_else(|| self.selection.clone());
        let start = range.start;
        self.text.splice(range, text.encode_utf16());
        let end = start + text.encode_utf16().count();
        self.selection = end..end;
        self.marked = None;
        start..end
    }
}

pub(super) struct Field(pub(super) Rc<RefCell<Document>>);

/// The one line the field draws; the line above is the document's start and
/// the line below its end.
const LINE_TOP: f32 = 100.0;

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let document = self.0.borrow();
        let len = document.text.len();
        let range = range.start.min(len)..range.end.min(len);
        *adjusted = Some(range.clone());
        String::from_utf16(document.text.get(range)?).ok()
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.0.borrow().selection.clone(),
            reversed: false,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.0.borrow_mut().selection = range;
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.0.borrow().text.len())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.0.borrow().marked.clone()
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.0.borrow_mut().marked = None;
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.0.borrow_mut().replace(range, text);
        if !text.is_empty() {
            log::push(format!("text {text}"));
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        let mut document = self.0.borrow_mut();
        let marked = document.replace(range, text);
        document.marked = Some(marked);
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(
            point(px(0.0), px(LINE_TOP)),
            size(px(1.0), px(10.0)),
        ))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(if point.y < px(LINE_TOP) {
            0
        } else {
            self.0.borrow().text.len()
        })
    }
}
