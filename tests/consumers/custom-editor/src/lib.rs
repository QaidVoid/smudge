//! A text editor of the application's own, which input methods read and edit
//! through the public editor contract alone.

use std::ops::Range;

use smudge::core::editor::{
    EditorChangeKind, EditorEdit, EditorLink, EditorSpan, EditorState, editor_change,
};
use smudge::core::paint::PaintOp;
use smudge::core::tree::Dirty;
use smudge::core::widget::{PaintCx, Widget};
use smudge::prelude::*;

/// The smallest editor there is: a text, a selection and a mark.
#[derive(Default)]
struct Line {
    text: String,
    selection: (usize, usize),
    composing: Option<Range<usize>>,
    link: EditorLink,
}

impl EditorState for Line {
    fn editor_link(&self) -> &EditorLink {
        &self.link
    }

    fn editor_span(&self) -> EditorSpan {
        EditorSpan::new(self.text.len(), self.selection, self.composing.clone()).unwrap_or_default()
    }

    fn editor_boundary(&self, byte: usize) -> bool {
        self.text.is_char_boundary(byte)
    }

    fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
        visit(self.text.get(range).unwrap_or_default());
    }
}

/// The widget around a [`Line`].
struct LineEditor(Line);

impl Widget for LineEditor {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn editor_state(&self) -> Option<&dyn EditorState> {
        Some(&self.0)
    }

    fn apply_editor_edit(&mut self, edit: &EditorEdit) -> Option<Dirty> {
        let kind = if edit.replace.is_empty() {
            EditorChangeKind::Selection
        } else {
            EditorChangeKind::Text
        };
        editor_change(&mut self.0, kind, |line| {
            for (range, new) in edit.replace.iter().rev() {
                line.text.replace_range(range.clone(), new);
                line.link.replaced(range.clone(), new.len());
            }
            line.selection = edit.selection;
            line.composing = edit.composing.clone();
        });
        Some(Dirty::Paint)
    }
}

/// Builds an editor that starts with `text`.
pub fn line_editor(text: &str) -> Element<impl Widget> {
    Element::new(LineEditor(Line {
        text: text.into(),
        selection: (text.len(), text.len()),
        ..Line::default()
    }))
    .width(px(200.0))
    .height(px(24.0))
    .focusable()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use smudge::core::app::{App, AppConfig, RepaintMode};
    use smudge::core::editor::EditorPhase;
    use smudge::core::geometry::{Color, Point, Size};
    use smudge::core::input::{InputEvent, Pointer, PointerButton};

    use super::*;

    fn focused(build: impl FnOnce() -> Element<Panel>) -> App {
        let mut app = App::new(
            AppConfig {
                viewport: Size::new(240.0, 100.0),
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            build,
        );
        app.frame();
        app.handle_event(InputEvent::PointerDown {
            position: Point { x: 5.0, y: 5.0 },
            button: PointerButton::Primary,
            pointer: Pointer::MOUSE,
        });
        app
    }

    #[test]
    fn an_input_method_reads_and_edits_an_editor_of_another_crate() {
        let mut app = focused(|| column().child(line_editor("ある日")));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        let replaced = Rc::new(RefCell::new(Vec::new()));
        let parts = Rc::clone(&replaced);
        app.set_editor_observer(move |event| {
            let part = event.replaced.as_ref();
            parts
                .borrow_mut()
                .push(part.map(|part| (part.range.clone(), part.len)));
            let text = event.editor.text(0..event.editor.span().len());
            log.borrow_mut()
                .push((event.phase, text, event.editor.key()));
        });

        let key = app.editor_key(app.root_surface()).unwrap();
        let editor = app.focused_editor(key).unwrap();
        assert_eq!(editor.text_around(6).unwrap().text(), "る日");
        let mut edit = editor.span().edit();
        edit.replace = vec![(6..9, "夜😀".into())];
        edit.selection = (13, 13);
        edit.composing = Some(6..13);
        app.handle_event(InputEvent::ImeEdit { key, edit });

        let seen = seen.borrow();
        assert_eq!(seen.len(), 2);
        let (phase, text, before) = &seen[0];
        assert_eq!(
            (*phase, text.as_deref()),
            (EditorPhase::Will, Some("ある日"))
        );
        assert_eq!(*before, key);
        let (phase, text, after) = &seen[1];
        assert_eq!(
            (*phase, text.as_deref()),
            (EditorPhase::Did, Some("ある夜😀"))
        );

        assert!(app.focused_editor(key).is_none());
        let editor = app.focused_editor(*after).unwrap();
        assert_eq!(
            editor.span(),
            EditorSpan::new(13, (13, 13), Some(6..13)).unwrap()
        );
        assert_eq!(app.refused_editor_edits(), 0);
        assert_eq!(*replaced.borrow(), [None, Some((6..9, 7))]);
    }
}
