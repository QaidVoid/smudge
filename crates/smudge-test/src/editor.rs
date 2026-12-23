//! A text editor that is no field of the library, for tests of what reads and
//! edits the focused editor.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use smudge_core::editor::{
    EditorChangeKind, EditorEdit, EditorLink, EditorSpan, EditorState, editor_change,
};
use smudge_core::element::Element;
use smudge_core::geometry::Rect;
use smudge_core::paint::PaintOp;
use smudge_core::style::px;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Widget};

/// A line of text that a test changes while an input method reads it.
///
/// It draws nothing and has no undo. Clones are handles of the same line.
#[derive(Clone, Default)]
pub struct TestEditor(Rc<Line>);

#[derive(Default)]
struct Line {
    text: RefCell<String>,
    selection: Cell<(usize, usize)>,
    composing: RefCell<Option<Range<usize>>>,
    sensitive: Cell<bool>,
    multiline: Cell<bool>,
    link: EditorLink,
    /// Where the line was painted, once it was.
    area: Cell<Option<Rect>>,
}

impl TestEditor {
    /// Creates a line that holds `text`, with the caret at its end.
    pub fn new(text: &str) -> TestEditor {
        let editor = TestEditor::default();
        editor.0.text.replace(text.to_owned());
        editor.0.selection.set((text.len(), text.len()));
        editor
    }

    /// Returns the text.
    pub fn text(&self) -> String {
        self.0.text.borrow().clone()
    }

    /// Writes `text` over the old one and puts the caret at its end.
    pub fn write(&self, text: &str) {
        editor_change(&mut self.clone(), EditorChangeKind::Text, |editor| {
            editor.0.text.replace(text.to_owned());
            editor.0.selection.set((text.len(), text.len()));
        });
    }

    /// Sets whether the text is a secret from now on.
    pub fn set_sensitive(&self, sensitive: bool) {
        self.0.sensitive.set(sensitive);
    }

    /// Sets whether the text can have several lines from now on.
    pub fn set_multiline(&self, multiline: bool) {
        self.0.multiline.set(multiline);
    }

    /// Creates the widget that edits this line.
    pub fn element(&self) -> Element<impl Widget + use<>> {
        Element::new(TestEditorWidget(self.clone()))
            .width(px(100.0))
            .height(px(20.0))
            .focusable()
    }
}

impl EditorState for TestEditor {
    fn editor_link(&self) -> &EditorLink {
        &self.0.link
    }

    fn editor_span(&self) -> EditorSpan {
        let len = self.0.text.borrow().len();
        let composing = self.0.composing.borrow().clone();
        EditorSpan::new(len, self.0.selection.get(), composing).unwrap_or_default()
    }

    fn editor_boundary(&self, byte: usize) -> bool {
        self.0.text.borrow().is_char_boundary(byte)
    }

    fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
        visit(self.0.text.borrow().get(range).unwrap_or_default());
    }

    fn editor_multiline(&self) -> bool {
        self.0.multiline.get()
    }

    fn editor_sensitive(&self) -> bool {
        self.0.sensitive.get()
    }
}

struct TestEditorWidget(TestEditor);

impl Widget for TestEditorWidget {
    fn paint(&self, cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
        self.0.0.area.set(Some(cx.content));
    }

    fn ime_area(&self) -> Option<Rect> {
        self.0.0.area.get()
    }

    fn editor_state(&self) -> Option<&dyn EditorState> {
        Some(&self.0)
    }

    fn apply_editor_edit(&mut self, edit: &EditorEdit) -> Option<Dirty> {
        editor_change(&mut self.0, EditorChangeKind::Text, |editor| {
            for (range, new) in edit.replace.iter().rev() {
                editor.0.text.borrow_mut().replace_range(range.clone(), new);
            }
            editor.0.selection.set(edit.selection);
            editor.0.composing.replace(edit.composing.clone());
        });
        Some(Dirty::Paint)
    }
}
