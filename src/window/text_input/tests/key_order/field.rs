//! An editable document as GPUI's input handler. Text it receives goes to the
//! log beside the keys.

use std::ops::Range;

use gpui::{
    Bounds, Context, EntityInputHandler, IntoElement, Pixels, Point, Render, UTF16Selection,
    Window, div,
};

use super::log;

#[derive(Default)]
pub(super) struct Field {
    text: Vec<u16>,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
}

impl Field {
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
        let len = self.text.len();
        let range = range.start.min(len)..range.end.min(len);
        *adjusted = Some(range.clone());
        String::from_utf16(self.text.get(range)?).ok()
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.selection.clone(),
            reversed: false,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.selection = range;
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.len())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone()
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.replace(range, text);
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
        let marked = self.replace(range, text);
        self.marked = Some(marked);
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        None
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
