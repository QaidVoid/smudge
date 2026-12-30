//! The surfaces that show an overlay of another surface.
//!
//! Such a surface has no tree of its own. Its frames, its events and what the
//! windowing layer asks about it go to the surface that the overlay is in, which
//! is called its window here, also when it is a popup itself.

use std::ops::{Deref, DerefMut};
use std::time::Duration;

use web_time::Instant;

use super::surfaces::{Surface, SurfaceOwner};
use super::{App, AppConfig, FrameOutput, RepaintMode};
use crate::geometry::{Color, Point, Rect, Size};
use crate::input::{InputEvent, Pointer, PointerButton, PointerKind};
use crate::reactive::prelude::*;
use crate::tree::WidgetTree;
use crate::tree::beside::Beside;
use crate::tree::picture::Canvas;
use crate::window::{
    Capability, PopupPlace, SurfaceId, SurfaceRole, SurfaceState, WindowAttributes, WindowChange,
    WindowHandle, output_size,
};

/// How long a window keeps the input focus after its last surface lost it, since
/// the window system takes it from the one before it gives it to the next.
const FOCUS_PATIENCE: Duration = Duration::from_millis(100);

/// How many pieces of damage a surface keeps that draws no frames.
const MOST_DAMAGE: usize = 1024;

/// The room beside a window whose monitor is not known, in logical pixels.
const UNKNOWN_ROOM: Size = Size {
    width: 16384.0,
    height: 16384.0,
};

/// What a surface shows that has no tree of its own.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    /// The surface that the overlay is in.
    pub(super) window: SurfaceId,
    /// What names the overlay there.
    pub(super) canvas: Canvas,
}

/// Which surfaces of a window have the keyboard and the pointer.
#[derive(Debug, Default)]
pub(super) struct Holders {
    /// The surface with the keyboard, once the window system named one.
    keyboard: Option<SurfaceId>,
    /// The surface under the pointer, once it was over one.
    pointer: Option<SurfaceId>,
    /// The pointers that are down, with the surface that heard the press.
    down: Vec<(Pointer, PointerButton, SurfaceId)>,
    /// When the window loses the input focus, unless another one of its surfaces
    /// gets the keyboard before.
    pub(super) ends: Option<Instant>,
}

/// The window of a lent surface in its place, until this is dropped.
pub(super) struct Visit<'a> {
    app: &'a mut App,
    from: SurfaceId,
}

impl Deref for Visit<'_> {
    type Target = App;

    fn deref(&self) -> &App {
        self.app
    }
}

impl DerefMut for Visit<'_> {
    fn deref_mut(&mut self) -> &mut App {
        self.app
    }
}

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        if let Some(at) = self.app.place(self.from) {
            std::mem::swap(&mut self.app.surface, &mut self.app.others[at].surface);
        }
    }
}

impl App {
    /// Returns whether this surface shows an overlay of another one, such as a
    /// menu that does not fit into its window.
    ///
    /// It shows the same nodes as the window that the overlay belongs to, and its
    /// input reaches them there. What belongs to a tree is told about that window
    /// alone, such as the focus and the accessibility tree.
    pub fn shows_overlay(&self) -> bool {
        self.surface.picture.is_some()
    }

    /// Returns whether the pointer stops at this surface. It goes through one that
    /// shows a tooltip, as through a tooltip inside of a window, so a windowing
    /// layer that can leaves the input of such a surface to what is below it.
    pub fn takes_pointer(&self) -> bool {
        let shown = self.surface.picture;
        shown.is_none_or(|shown| {
            let tree = &self.window().tree;
            tree.pointer_canvas(shown.canvas) == shown.canvas
        })
    }

    /// Takes where the window system put this popup, which is its top left corner
    /// on the surface it goes beside, in logical pixels.
    ///
    /// Only an overlay needs it that shows in a surface of its own, as
    /// [`App::shows_overlay`] tells. A drag from the window into the overlay finds
    /// its way by it. Without it the app takes the place that
    /// [`PopupPlace::place`] gives where there is room on every side.
    pub fn set_popup_position(&mut self, position: Point) {
        if let Some(shown) = self.surface.picture
            && let Some(mut window) = self.visit(shown.window)
        {
            window.surface.tree.picture_put(shown.canvas, position);
            window.wake_stale(None);
        }
    }

    /// Puts the surface `window` in the place of the lent one. Returns `None` when
    /// it is gone.
    pub(super) fn visit(&mut self, window: SurfaceId) -> Option<Visit<'_>> {
        let at = self.place(window)?;
        let from = self.surface.id;
        std::mem::swap(&mut self.surface, &mut self.others[at].surface);
        Some(Visit { app: self, from })
    }

    /// Returns the surface whose tree this one shows.
    pub(super) fn window(&self) -> &Surface {
        let window = self
            .surface
            .picture
            .and_then(|shown| self.place(shown.window));
        window.map_or(&self.surface, |at| &self.others[at].surface)
    }

    /// Returns where the overlay is that this surface shows, in the coordinates of
    /// its window.
    pub(super) fn picture_origin(&self) -> Point {
        let shown = self.surface.picture;
        let picture = shown.and_then(|shown| self.window().tree.picture(shown.canvas));
        picture.map_or(Point::default(), |picture| picture.area.origin())
    }

    /// Returns `area`, which is in the coordinates of the window, in those of this
    /// surface, if this is the surface of the window that has the keyboard.
    pub(super) fn typed_area(&self, area: Rect) -> Option<Rect> {
        let window = self.window();
        let origin = self.picture_origin();
        window.types_on(self.surface.id).then(|| {
            area.translated(Point {
                x: -origin.x,
                y: -origin.y,
            })
        })
    }

    /// Returns where the popup of the overlay goes now and how large it wants to
    /// be, at most as large as `room`.
    pub(super) fn wanted_picture(&self, shown: Shown, room: Size) -> Option<(PopupPlace, Size)> {
        let picture = self.window().tree.picture(shown.canvas)?;
        let shadow = picture.place.shadow;
        let most = Size {
            width: room.width + shadow.left + shadow.right,
            height: room.height + shadow.top + shadow.bottom,
        };
        let size = Size {
            width: picture.wanted.width.min(most.width),
            height: picture.wanted.height.min(most.height),
        };
        Some((picture.place, size))
    }

    /// Returns whether the overlay goes elsewhere or has another size since the
    /// last question.
    pub(super) fn take_picture_move(&mut self, shown: Shown) -> bool {
        let window = self.place(shown.window);
        window.is_some_and(|at| {
            let picture = self.others[at].surface.tree.picture_mut(shown.canvas);
            picture.is_some_and(|picture| std::mem::take(&mut picture.moved))
        })
    }

    /// Tells the window the size of the surface that shows its overlay.
    pub(super) fn size_picture(&mut self, shown: Shown, size: Size) {
        if let Some(at) = self.place(shown.window) {
            let tree = &mut self.others[at].surface.tree;
            tree.picture_sized(shown.canvas, size);
        }
    }

    /// Tells the tree what there is beside its window, before it lays overlays
    /// out.
    pub(super) fn look_beside(&mut self) {
        let shared = self.shared.borrow();
        let known = shared.capabilities.as_ref();
        let shows_popups =
            known.is_some_and(|known| known.read(|known| known.contains(&Capability::Popup)));
        let beside = shows_popups.then(|| {
            let window = self.surface.window.borrow();
            let own = output_size(&window);
            let largest = || {
                let outputs = shared.outputs.as_ref()?;
                outputs.read(|outputs| {
                    let sizes = outputs.iter().map(|output| output.size);
                    sizes.max_by(|one, other| one.height.total_cmp(&other.height))
                })
            };
            let is_known = |size: &Size| size.width > 0.0 && size.height > 0.0;
            Beside {
                room: own
                    .or_else(largest)
                    .filter(is_known)
                    .unwrap_or(UNKNOWN_ROOM),
                grabs: self.surface.place.is_none(),
            }
        });
        self.surface.tree.set_beside(beside);
    }

    /// Takes every overlay back into its window, because the window system shows no
    /// popups any more.
    pub(super) fn return_pictures(&mut self) {
        self.each_surface(|surface| {
            if !surface.tree.pictures.is_empty() {
                surface.tree.set_beside(None);
                surface.owner.0.wake();
            }
        });
    }

    /// Runs one frame of a surface that shows an overlay.
    ///
    /// When the overlay waits for something, the frame brings the whole tree of the
    /// window up to date, and what that changes elsewhere gets its frames next.
    pub(super) fn picture_frame(&mut self, shown: Shown, time: Option<Instant>) -> FrameOutput<'_> {
        let canvas = shown.canvas;
        let full = std::mem::take(&mut self.surface.force_full)
            || self.surface.config.repaint == RepaintMode::Full;
        let mut list = std::mem::take(&mut self.surface.list);
        let mut damage = std::mem::take(&mut self.surface.damage);
        damage.clear();
        let mut painted = 0;
        if let Some(mut window) = self.visit(shown.window) {
            let tree = &mut window.surface.tree;
            if let Some(picture) = tree.picture_mut(canvas) {
                picture.draws = true;
            }
            let retest = if tree.waits_for(canvas)
                || tree.moves_on(canvas)
                || window.has_pending_updates()
            {
                window.advance(time, false)
            } else {
                None
            };
            let tree = &mut window.surface.tree;
            if let Some(picture) = tree.picture_mut(canvas) {
                damage.append(&mut picture.damage);
                painted = std::mem::take(&mut picture.painted);
            }
            if full || painted > 0 || !damage.is_empty() {
                tree.build_picture_list(canvas, &mut list);
            }
            if let Some(retest) = retest {
                tree.retest_pointer_after_clip(retest);
            }
            if window.needs_frame() {
                window.surface.owner.0.wake();
            }
            window.wake_stale(Some(canvas));
        }
        if full {
            damage.add_full();
        }
        (self.surface.list, self.surface.damage) = (list, damage);
        self.surface.stats.nodes_painted = painted;
        self.surface.damage_taken = true;
        self.finish_damage();
        FrameOutput {
            list: &self.surface.list,
            externals: self.window().tree.externals(),
            damage: self.surface.damage.finished(),
            full,
            clear_color: Color::TRANSPARENT,
            scale: self.surface.config.scale,
        }
    }

    /// Returns whether the overlay that this surface shows waits for a frame.
    pub(super) fn picture_needs_frame(&self, shown: Shown) -> bool {
        let Some(at) = self.place(shown.window) else {
            return false;
        };
        let tree = &self.others[at].surface.tree;
        let is_stale = |canvas| tree.picture(canvas).is_some_and(|one| one.is_stale());
        self.surface.force_full || is_stale(shown.canvas) || tree.waits_for(shown.canvas)
    }

    /// Asks for frames of the surfaces whose overlays changed, except the one that
    /// draws right now.
    pub(super) fn wake_stale(&mut self, drawing: Option<Canvas>) {
        let own = self.surface.id;
        let tree = &mut self.surface.tree;
        for picture in tree.pictures.iter_mut() {
            picture.damage.limit(MOST_DAMAGE);
            if Some(picture.canvas) == drawing || !picture.is_stale() {
                continue;
            }
            let shown = Some(Shown {
                window: own,
                canvas: picture.canvas,
            });
            let mut others = self.others.iter();
            if let Some(slot) = others.find(|slot| slot.surface.picture == shown) {
                slot.surface.owner.0.wake();
            }
        }
        if drawing.is_some() {
            self.surface.damage.limit(MOST_DAMAGE);
        }
    }

    /// Hands `event` of a surface that shows an overlay to the window.
    pub(super) fn picture_event(&mut self, shown: Shown, event: InputEvent) {
        let source = self.surface.id;
        let origin = self.picture_origin();
        let mut event = event;
        if let Some(position) = event.position_mut() {
            self.surface.window.borrow().pointer.set(*position);
            position.x += origin.x;
            position.y += origin.y;
        }
        if let Some(mut window) = self.visit(shown.window) {
            window.surface_event(source, shown.canvas, event);
        }
    }

    /// Handles `event`, which came from `source`, one of the surfaces that show
    /// this tree.
    pub(super) fn surface_event(&mut self, source: SurfaceId, canvas: Canvas, event: InputEvent) {
        if let Some(event) = self.heed(source, canvas, event) {
            self.apply_event(event);
        }
        let tree = &mut self.surface.tree;
        if tree.pointer_on.is_none() && !tree.is_held() {
            tree.pointer_on = Some(tree.pointer_canvas(canvas));
        }
        if !tree.pictures.is_empty() {
            self.wake_repaints(canvas);
        }
    }

    /// Asks for frames of the surfaces other than that of `canvas` on which nodes
    /// wait to be painted.
    fn wake_repaints(&self, canvas: Canvas) {
        let tree = &self.surface.tree;
        if canvas != Canvas::WINDOW && tree.repaints(Canvas::WINDOW) {
            self.surface.owner.0.wake();
        }
        for slot in &self.others {
            if let Some(shown) = slot.surface.picture
                && shown.window == self.surface.id
                && shown.canvas != canvas
                && tree.repaints(shown.canvas)
            {
                slot.surface.owner.0.wake();
            }
        }
    }

    /// Notes which of the surfaces of a window `event` comes from, and returns it
    /// unless it means nothing for the window as a whole. To its tree, they are one
    /// window with one focus and one pointer.
    ///
    /// What an input method composes belongs to the surface that has the keyboard,
    /// so it ends when another one gets it.
    fn heed(
        &mut self,
        source: SurfaceId,
        canvas: Canvas,
        mut event: InputEvent,
    ) -> Option<InputEvent> {
        let own = self.surface.id;
        let now = self.now();
        let surface = &mut self.surface;
        let holders = &mut surface.holders;
        let types = holders.keyboard.unwrap_or(own) == source;
        holders.follow_buttons(source, &event);
        match &mut event {
            InputEvent::ImeEdit { key, .. } => {
                if key.surface != source || !types {
                    surface.tree.refused_editor_edits += 1;
                    return None;
                }
                key.surface = own;
            }
            InputEvent::PointerLeft { pointer } if pointer.kind != PointerKind::Touch => {
                if holders.pointer.is_some_and(|on| on != source) {
                    return None;
                }
                holders.pointer = None;
            }
            InputEvent::WindowFocus(true) => {
                holders.ends = None;
                holders.keyboard = Some(source);
                if !types {
                    surface.tree.ime_preedit("", None);
                }
            }
            InputEvent::WindowFocus(false) => {
                if !types {
                    return None;
                }
                if source != own || surface.tree.has_menu_beside() {
                    holders.ends.get_or_insert(now + FOCUS_PATIENCE);
                    surface.tree.ime_preedit("", None);
                    return None;
                }
                holders.keyboard = None;
            }
            event if let Some(pointer) = event.pointer() => {
                if pointer.kind != PointerKind::Touch {
                    holders.pointer = Some(source);
                }
                let tree = &mut surface.tree;
                let canvas = tree.pointer_canvas(canvas);
                tree.pointer_on = (!tree.is_held()).then_some(canvas);
            }
            InputEvent::FileHovered { .. }
            | InputEvent::FileDropped { .. }
            | InputEvent::TextHovered { .. }
            | InputEvent::TextDropped { .. } => {
                let tree = &mut surface.tree;
                let canvas = tree.pointer_canvas(canvas);
                tree.pointer_on = (!tree.is_held()).then_some(canvas);
            }
            _ => {}
        }
        Some(event)
    }

    /// Ends the input focus of the window at once.
    pub(super) fn lose_focus(&mut self) {
        self.surface.holders.ends = None;
        self.surface.holders.keyboard = None;
        self.apply_event(InputEvent::WindowFocus(false));
    }

    /// Ends the input focus of every window whose surfaces have been without the
    /// keyboard for long enough.
    pub(super) fn end_focus(&mut self) {
        let now = self.now();
        let is_due = |surface: &Surface| surface.holders.ends.is_some_and(|ends| ends <= now);
        if is_due(&self.surface) {
            self.lose_focus();
        }
        while let Some(id) = self
            .others
            .iter()
            .find(|slot| is_due(&slot.surface) && !slot.surface.is_over())
            .map(|slot| slot.surface.id)
            && let Some(mut window) = self.surface_mut(id)
        {
            window.lose_focus();
        }
    }

    /// Takes the keyboard and the pointer from `source`, a surface that shows an
    /// overlay of this one and goes away.
    fn leave_picture(&mut self, source: SurfaceId) {
        let ends = self.now() + FOCUS_PATIENCE;
        let holders = &mut self.surface.holders;
        let typed = holders.keyboard == Some(source);
        if typed {
            holders.ends.get_or_insert(ends);
        }
        let is_under = holders.pointer == Some(source);
        if is_under {
            holders.pointer = None;
        }
        let mut lost = Vec::new();
        holders.down.retain(|(pointer, _, on)| {
            if *on == source {
                lost.push(*pointer);
            }
            *on != source
        });
        let tree = &mut self.surface.tree;
        if typed {
            tree.ime_preedit("", None);
        }
        for pointer in lost {
            tree.input_cancelled(pointer);
        }
        if is_under {
            tree.pointer_left();
        }
    }

    /// Ends the overlay that `surface` showed, which is over in `state`, and the
    /// surfaces that show an overlay of `surface`.
    pub(super) fn end_pictures(&mut self, surface: SurfaceId, state: &SurfaceState) {
        let known = if self.surface.id == surface {
            Some(&mut self.surface)
        } else {
            let at = self.place(surface);
            at.map(|at| &mut self.others[at].surface)
        };
        let shown = known.and_then(|surface| surface.picture.take());
        if let Some(shown) = shown
            && let Some(mut window) = self.surface_mut(shown.window)
        {
            window.leave_picture(surface);
            let tree = &mut window.surface.tree;
            if matches!(state, SurfaceState::Failed(_)) {
                tree.return_picture(shown.canvas);
                window.surface.owner.0.wake();
            } else if let Some(open) = tree.end_picture(shown.canvas)
                && open.get()
            {
                open.set(false);
            }
        }
        while let Some(id) = self.last_showing(|shown| shown.window == surface) {
            self.set_surface_state(id, SurfaceState::Closed);
            let mut shared = self.shared.borrow_mut();
            shared.changes.push(WindowChange::Closed(id));
        }
        self.end_waiting_pictures(surface);
    }

    /// Ends the overlays of `surface` that wait for a surface of their own, since
    /// there is nothing any more that one could go beside.
    fn end_waiting_pictures(&mut self, surface: SurfaceId) {
        while let Some(tree) = self.tree_of_mut(surface)
            && let Some(canvas) = tree.unended_picture()
        {
            if let Some(open) = tree.end_picture(canvas)
                && open.get()
            {
                open.set(false);
            }
        }
    }

    /// Returns the last opened of the surfaces that show an overlay for which `is`
    /// holds.
    fn last_showing(&self, is: impl Fn(Shown) -> bool) -> Option<SurfaceId> {
        let others = self.others.iter().map(|slot| &*slot.surface);
        others
            .filter(|surface| surface.picture.is_some_and(&is))
            .map(|surface| surface.id)
            .max_by_key(|id| id.order())
    }

    /// Returns whether overlays wait for a surface or for the end of one.
    pub(super) fn pictures_changed(&self) -> bool {
        self.any_surface(|surface| surface.tree.pictures_changed)
    }

    /// Opens a surface for each overlay that left its window since the last call,
    /// and closes those that show nothing anymore.
    pub(super) fn follow_pictures(&mut self) {
        while self.surface.id == self.root_id
            && let Some(window) = self.changed_window()
        {
            while let Some(id) = self.idle_picture(window) {
                if let Some(at) = self.place(id) {
                    self.others[at].surface.picture = None;
                }
                if let Some(mut window) = self.surface_mut(window) {
                    window.leave_picture(id);
                }
                self.set_surface_state(id, SurfaceState::Closed);
                let mut shared = self.shared.borrow_mut();
                shared.changes.push(WindowChange::Closed(id));
            }
            let canvases: Vec<Canvas> = self.tree_of(window).map_or(Vec::new(), |tree| {
                let shown = tree.pictures.iter().map(|picture| picture.canvas);
                shown.filter(|canvas| tree.picture_shows(*canvas)).collect()
            });
            for canvas in canvases {
                let shown = Shown { window, canvas };
                if self.surface_showing(shown).is_none() {
                    self.open_picture(shown);
                }
            }
        }
    }

    /// Returns a surface whose overlays opened or closed, which counts as heard
    /// then.
    fn changed_window(&mut self) -> Option<SurfaceId> {
        let mut changed = None;
        self.each_surface(|surface| {
            if changed.is_none() && std::mem::take(&mut surface.tree.pictures_changed) {
                changed = Some(surface.id);
            }
        });
        changed
    }

    fn tree_of(&self, id: SurfaceId) -> Option<&WidgetTree> {
        Some(&self.surface_of(id)?.tree)
    }

    fn tree_of_mut(&mut self, id: SurfaceId) -> Option<&mut WidgetTree> {
        if self.surface.id == id {
            return Some(&mut self.surface.tree);
        }
        let at = self.place(id)?;
        Some(&mut self.others[at].surface.tree)
    }

    fn surface_of(&self, id: SurfaceId) -> Option<&Surface> {
        if self.surface.id == id {
            return Some(&self.surface);
        }
        Some(&self.others[self.place(id)?].surface)
    }

    /// Returns the surface that shows the overlay of `shown`.
    fn surface_showing(&self, shown: Shown) -> Option<SurfaceId> {
        self.last_showing(|one| one == shown)
    }

    /// Returns the last surface that shows an overlay of `window` which is gone or
    /// hidden.
    fn idle_picture(&self, window: SurfaceId) -> Option<SurfaceId> {
        let tree = self.tree_of(window)?;
        self.last_showing(|shown| shown.window == window && !tree.picture_shows(shown.canvas))
    }

    /// Opens a surface for the overlay of `shown`, beside the one that shows what
    /// the overlay hangs off.
    fn open_picture(&mut self, shown: Shown) {
        let Some(window) = self.surface_of(shown.window) else {
            return;
        };
        let Some(picture) = window.tree.picture(shown.canvas) else {
            return;
        };
        let (host, place, size) = (picture.host, picture.place, picture.wanted);
        let parent = match host {
            Canvas::WINDOW => Some(shown.window),
            canvas => self.surface_showing(Shown { canvas, ..shown }),
        };
        let Some(parent) = parent else {
            return;
        };
        let id = WindowHandle::new(&self.shared).id();
        let attributes = WindowAttributes::new()
            .size(size)
            .role(SurfaceRole::Popup(place))
            .clear_color(Color::TRANSPARENT);
        let config = AppConfig {
            viewport: size,
            scale: self.scale_of(parent),
            clear_color: attributes.clear_color,
            ..window.config
        };
        let owner = SurfaceOwner(self.root.surface());
        let tree = self.surface.tree.beside();
        let mut surface = Surface::new(id, owner, tree, config, self.now(), &self.shared);
        surface.picture = Some(shown);
        self.add_surface(surface, parent, attributes);
    }
}

impl Surface {
    /// Returns whether what is typed into this window comes from `surface`, which
    /// is the window itself or shows one of its overlays.
    pub(super) fn types_on(&self, surface: SurfaceId) -> bool {
        self.holders.keyboard.unwrap_or(self.id) == surface
    }
}

impl Holders {
    /// Notes which buttons and fingers go down on `source` and come up again.
    fn follow_buttons(&mut self, source: SurfaceId, event: &InputEvent) {
        match event {
            InputEvent::PointerDown {
                button, pointer, ..
            } => {
                self.lift(pointer, Some(*button));
                self.down.push((*pointer, *button, source));
            }
            InputEvent::PointerUp {
                button, pointer, ..
            } => self.lift(pointer, Some(*button)),
            InputEvent::PointerCancelled { pointer } => self.lift(pointer, None),
            _ => {}
        }
    }

    /// Forgets that `button` of `pointer` is down, or each of its buttons.
    fn lift(&mut self, pointer: &Pointer, button: Option<PointerButton>) {
        self.down.retain(|(down, held, _)| {
            down.id != pointer.id || button.is_some_and(|button| *held != button)
        });
    }
}

impl InputEvent {
    /// Returns where the event happened, if it has a place.
    fn position_mut(&mut self) -> Option<&mut Point> {
        match self {
            InputEvent::PointerMoved { position, .. }
            | InputEvent::PointerDown { position, .. }
            | InputEvent::PointerUp { position, .. }
            | InputEvent::PointerHandedOver { position, .. }
            | InputEvent::FileHovered { position, .. }
            | InputEvent::FileDropped { position, .. }
            | InputEvent::TextHovered { position }
            | InputEvent::TextDropped { position, .. } => Some(position),
            _ => None,
        }
    }
}
