//! What a platform's input method reads of the focused editors.

use super::App;
use super::surfaces::Surface;
use crate::editor::{EditorEvent, EditorKey, FocusedEditor};
use crate::tree::WidgetId;
use crate::window::SurfaceId;

impl App {
    /// Calls `observer` before and after every change of the focused editor,
    /// whatever makes it, and replaces the observer set before. Every surface
    /// has its own observer, and [`App::surface_mut`] reaches the others.
    ///
    /// It runs inside the change, so it gets the editor and nothing else of
    /// the app, and must not change the editor itself. An editor that loses
    /// the focus is reported by nothing but a new [`App::editor_key`].
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::app::App;
    /// use smudge_core::editor::{EditorOrigin, EditorPhase};
    ///
    /// fn watch(app: &mut App, mut tell: impl FnMut(usize, usize) + 'static) {
    ///     app.set_editor_observer(move |event| {
    ///         let own = event.origin == EditorOrigin::InputMethod && !event.adjusted;
    ///         if event.phase == EditorPhase::Did && !own {
    ///             let (anchor, cursor) = event.editor.span().selection();
    ///             tell(anchor, cursor);
    ///         }
    ///     });
    /// }
    /// ```
    pub fn set_editor_observer(&mut self, observer: impl FnMut(&EditorEvent<'_>) + 'static) {
        let surface = &self.surface;
        surface.tree.editor_book(surface.id).observe(observer);
    }

    /// Applies what the app's code has written to signals since the last
    /// frame, without laying out or painting anything.
    ///
    /// A write reaches the widgets that show it at the next frame. Until then
    /// a field still holds the text from before it. An adapter calls this
    /// before it reads the focused editor or its key between two frames, so it
    /// tells the input method nothing the app has already replaced. The app
    /// does it itself before it applies an
    /// [`InputEvent::ImeEdit`](crate::input::InputEvent::ImeEdit). The next
    /// frame still lays out and paints the changes, and runs what
    /// [`Element::bind_late`](crate::element::Element::bind_late) bound.
    /// [`App::needs_frame`] tells whether there are any.
    ///
    /// Only the widgets of one surface take their changes here. For an editor
    /// on another surface, call it on what [`App::surface_mut`] lends.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::app::App;
    ///
    /// fn cursor(app: &mut App) -> Option<usize> {
    ///     app.apply_updates();
    ///     let key = app.editor_key(app.root_surface())?;
    ///     Some(app.focused_editor(key)?.span().selection().1)
    /// }
    /// ```
    pub fn apply_updates(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            if let Some(mut window) = self.visit(shown.window) {
                window.apply_updates();
            }
            return;
        }
        let mut flushed = false;
        for _ in 0..super::MAX_FLUSH_ROUNDS {
            if !self.flush_and_apply(true) {
                break;
            }
            flushed = true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.apply_backlog(flushed && !self.others.is_empty(), false);
        #[cfg(target_arch = "wasm32")]
        let _ = flushed;
    }

    /// Returns the key of the editor that has the focus on `surface`, or
    /// `None` when the app has no such surface or no editor there takes text,
    /// as while a modal dialog blocks the surface.
    ///
    /// An editor in a menu that shows beside its window has the focus on the
    /// surface of the menu, once that one has the keyboard.
    pub fn editor_key(&self, surface: SurfaceId) -> Option<EditorKey> {
        let window = self.editing(surface)?;
        #[cfg(not(target_arch = "wasm32"))]
        if !window.types_on(surface) {
            return None;
        }
        let key = window.tree.editor_key(window.id)?;
        Some(EditorKey { surface, ..key })
    }

    /// Returns the focused editor `key` names, or `None` when the editor has
    /// changed since, has lost the focus or takes no text now. An answer for
    /// an old key would describe another text. The key names its surface, so
    /// it finds the editor on every surface of the app.
    pub fn focused_editor(&self, key: EditorKey) -> Option<FocusedEditor<'_>> {
        let window = self.editing(key.surface)?;
        let known = EditorKey {
            surface: window.id,
            ..key
        };
        let editor = window.tree.focused_editor(window.id, known)?;
        Some(editor.named(key))
    }

    /// Returns the editor that follows the focused one in the order of the Tab
    /// key, or `None` when it is the last one.
    ///
    /// Everything between two editors is passed over, such as a button. While
    /// a dialog holds the focus, its last editor is the last one. An on-screen
    /// keyboard shows an action that goes on to the next field when there is
    /// one, and [`App::request_focus`] goes there.
    pub fn next_editor(&self) -> Option<WidgetId> {
        self.surface.tree.next_editor()
    }

    /// Returns the open surface of this name, unless a modal dialog keeps the
    /// input away from it.
    fn editing(&self, id: SurfaceId) -> Option<&Surface> {
        let surface = match self.surface.id == id {
            true => &self.surface,
            false => &self.others[self.place(id)?].surface,
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = surface.picture {
            return self.editing(shown.window);
        }
        let over = id != self.root_id && surface.is_over();
        (!over && !self.is_blocked(id)).then_some(surface)
    }

    /// Returns how many [`InputEvent::ImeEdit`](crate::input::InputEvent::ImeEdit)s
    /// changed nothing, because their key was old, their offsets did not fit
    /// or the editor takes no such edit. An edit counts on the surface that
    /// got it, also when its key names another one.
    pub fn refused_editor_edits(&self) -> u64 {
        self.window().tree.refused_editor_edits
    }
}
