use std::rc::Rc;

use super::{Dirty, WidgetId, WidgetTree};
use crate::editor::{
    EditorBook, EditorEdit, EditorHooks, EditorKey, EditorOrigin, FocusedEditor, OriginScope,
};
use crate::geometry::Rect;
use crate::transform::Affine;
use crate::widget::Widget;
use crate::window::SurfaceId;

static HOOKS: EditorHooks = EditorHooks { attach, apply };

impl WidgetTree {
    /// Returns what the readers of this tree's focused editor share with it,
    /// and starts to keep it on the first call.
    pub(crate) fn editor_book(&self, surface: SurfaceId) -> &Rc<EditorBook> {
        self.editors.get_or_init(|| {
            let book = Rc::new(EditorBook::new(surface, &HOOKS));
            attach(self, &book);
            book
        })
    }

    /// Returns the key of the focused editor, gated as
    /// [`WidgetTree::ime_area`] gates its area.
    pub(crate) fn editor_key(&self, surface: SurfaceId) -> Option<EditorKey> {
        let key = self.editor_book(surface).key()?;
        (self.can_hold_focus(key.node) && !self.behind_trap(key.node)).then_some(key)
    }

    pub(crate) fn focused_editor(
        &self,
        surface: SurfaceId,
        key: EditorKey,
    ) -> Option<FocusedEditor<'_>> {
        if self.editor_key(surface) != Some(key) {
            return None;
        }
        let state = self.nodes.get(key.node)?.widget.editor_state()?;
        self.editor_book(surface).view(state)
    }

    /// Applies an input method's edit to the editor `key` names, or counts it
    /// as refused.
    pub(crate) fn ime_edit(&mut self, key: EditorKey, edit: EditorEdit) {
        let apply = self.editors.get().map(|book| book.hooks.apply);
        if !apply.is_some_and(|apply| apply(self, key, edit)) {
            self.refused_editor_edits += 1;
        }
    }

    /// Attributes the changes of the focused editor to `origin` until the
    /// returned scope drops.
    pub(crate) fn editor_origin(&self, origin: EditorOrigin) -> Option<OriginScope> {
        self.editors
            .get()
            .map(|book| OriginScope::enter(book, origin))
    }

    /// Ties the editor that has the focus now to its readers, instead of the
    /// one that had it.
    pub(super) fn editor_refocused(&self) {
        if let Some(book) = self.editors.get() {
            (book.hooks.attach)(self, book);
        }
    }

    /// Records where the content box of the focused node `id` lies now, and what
    /// cuts it.
    pub(super) fn editor_moved(&self, id: WidgetId) {
        if let Some(book) = self.editors.get() {
            self.place_editor(book, id, true);
        }
    }

    fn place_editor(&self, book: &EditorBook, id: WidgetId, laid_out: bool) {
        let content = self.nodes[id].content;
        let map = Affine::translation(content.origin()).then(self.window_map(id));
        book.place(content, self.clip_in(id), map, laid_out);
    }
}

fn attach(tree: &WidgetTree, book: &Rc<EditorBook>) {
    book.blur();
    let Some((id, node)) = tree
        .focused()
        .and_then(|id| tree.nodes.get(id).map(|node| (id, node)))
    else {
        return;
    };
    node.with_widget(|widget| {
        if let Some(state) = widget.editor_state() {
            state.editor_link().attach(book, tree.focus_revision);
            let laid_out = node.rect != Rect::default();
            tree.place_editor(book, id, laid_out);
            book.focus(id, tree.focus_revision, node.owner.clone());
        }
    });
}

fn apply(tree: &mut WidgetTree, key: EditorKey, mut edit: EditorEdit) -> bool {
    let Some(book) = tree.editors.get().cloned() else {
        return false;
    };
    if tree.editor_key(key.surface) != Some(key) {
        return false;
    }
    let id: WidgetId = key.node;
    let fits = tree.nodes[id].with_widget(|widget| {
        widget
            .editor_state()
            .is_some_and(|state| book.expect(state, &edit))
    });
    if !fits {
        return false;
    }
    edit.composing = edit.composing.filter(|range| !range.is_empty());
    let owner = tree.nodes[id].owner.clone();
    let widget = &mut tree.nodes[id].widget;
    let dirty: Option<Dirty> = owner.with(|| Widget::apply_editor_edit(widget.as_mut(), &edit));
    book.applied();
    let Some(dirty) = dirty else {
        return false;
    };
    if book.key() == Some(key) {
        book.advance();
    }
    tree.mark(id, dirty);
    true
}
