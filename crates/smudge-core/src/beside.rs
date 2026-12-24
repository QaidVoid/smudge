//! How an overlay leaves its window: when it does, where it goes, and what the
//! window system says about its surface.

use std::num::NonZeroU16;

use crate::damage::DamageAccumulator;
use crate::geometry::{Point, Rect, Size};
use crate::paint::DisplayList;
use crate::reactive::RwSignal;
use crate::style::{Edges, WritingDirection};
use crate::window::{PopupAlign, PopupPlace, PopupSide};

use super::layout::{CONTENT_SIZED, Place};
use super::overlay::{Layer, MARK_ROOM, Overlay, Placement};
use super::picture::{Canvas, Picture};
use super::{WidgetId, WidgetTree};

/// What there is around a window for the overlays that do not fit into it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Beside {
    /// How large something can be there.
    pub(crate) room: Size,
    /// Whether a menu there can take the keyboard. Inside of a popup it cannot,
    /// and it needs not to, since the popup has it.
    pub(crate) grabs: bool,
}

/// Whether an overlay shows in a surface of its own.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Leaving {
    /// It has not had a size yet.
    #[default]
    Undecided,
    /// It shows in the window, which has room for it.
    Stays,
    /// It shows in a surface of its own.
    Leaves,
    /// It shows in the window, because the window system did not show it.
    Refused,
}

impl Picture {
    /// Returns whether the surface has something new to show.
    pub(crate) fn is_stale(&self) -> bool {
        self.painted > 0 || !self.damage.is_empty()
    }
}

impl WidgetTree {
    /// Returns the picture that `canvas` names, while there is one.
    pub(crate) fn picture_mut(&mut self, canvas: Canvas) -> Option<&mut Picture> {
        self.pictures.iter_mut().find(|one| one.canvas == canvas)
    }

    /// Returns whether something is pressed, so that the pointer reaches the
    /// whole tree wherever it is.
    pub(crate) fn is_held(&self) -> bool {
        self.holds_pointer() || self.touch.has_contacts()
    }

    /// Takes what there is beside the window, if overlays can show there. When they
    /// no longer can, those that do go back into the window.
    pub(crate) fn set_beside(&mut self, beside: Option<Beside>) {
        if self.beside == beside {
            return;
        }
        self.beside = beside;
        self.layout_dirty |= !self.pictures.is_empty();
        if beside.is_none() {
            while let Some(canvas) = self.pictures.last().map(|picture| picture.canvas) {
                self.return_picture(canvas);
            }
        }
    }

    /// Lets the overlays that show for the first time, and those that fitted into a
    /// window larger than `viewport`, have the size of their content, by which
    /// [`WidgetTree::place_beside`] decides. Notes which of those beside the window
    /// have other content now.
    pub(super) fn reconsider_leaving(&mut self, viewport: Size) {
        if self.beside.is_none() {
            return;
        }
        for picture in &mut self.pictures {
            let node = self.nodes[picture.root].taffy;
            let is_dirty = self.taffy.dirty(node);
            if is_dirty.expect("every node has a live layout node") {
                picture.measured = None;
            }
        }
        let before = self.viewport.unwrap_or(viewport);
        let shrinks = viewport.width < before.width || viewport.height < before.height;
        for at in 0..self.overlays.len() {
            let overlay = &mut self.overlays[at];
            if shrinks && overlay.leaving == Leaving::Stays {
                overlay.leaving = Leaving::Undecided;
            }
            let overlay = &self.overlays[at];
            if overlay.leaving == Leaving::Undecided
                && overlay.room.is_some()
                && may_leave(overlay)
                && self.overlay_shown(overlay)
            {
                self.free_height(at);
            }
        }
    }

    /// Takes the overlay `root` back into the window when it now goes where only
    /// the window can show it. One that comes from there can leave.
    pub(super) fn reconsider_place(&mut self, root: WidgetId) {
        let mut overlays = self.overlays.iter();
        let Some(at) = overlays.position(|overlay| overlay.root == root) else {
            return;
        };
        let may_leave = may_leave(&self.overlays[at]);
        match self.overlays[at].leaving {
            Leaving::Leaves if !may_leave => self.take_back(root, Leaving::Undecided),
            Leaving::Undecided if may_leave => self.free_height(at),
            _ => {}
        }
    }

    /// Lets the overlay at `at` have the height of its content in the next layout,
    /// whatever room it had so far.
    fn free_height(&mut self, at: usize) {
        self.overlays[at].room = None;
        let root = self.overlays[at].root;
        let style = self.node_taffy_style(root);
        self.set_engine_style(self.nodes[root].taffy, style);
        self.layout_dirty = true;
    }

    /// Ends the surface of the overlay `root`, which shows in the window from the
    /// next layout on, as `leaving` says.
    fn take_back(&mut self, root: WidgetId, leaving: Leaving) {
        self.pictures.retain(|picture| picture.root != root);
        self.pictures_changed = true;
        let mut overlays = self.overlays.iter_mut();
        if let Some(overlay) = overlays.find(|overlay| overlay.root == root) {
            overlay.leaving = leaving;
            overlay.room = None;
            self.re_resolve(root);
            self.layout_dirty = true;
        }
    }

    /// Returns whether the overlay at `at` shows in a surface of its own, which
    /// is decided once it has a size. One that fits into the window stays there.
    /// One inside of a picture leaves that.
    fn leaves(&mut self, at: usize, place: Option<&PopupPlace>, host: Canvas) -> bool {
        let overlay = &self.overlays[at];
        if overlay.leaving != Leaving::Undecided {
            return overlay.leaving == Leaving::Leaves;
        }
        let size = self.margin_box(overlay.root);
        if !may_leave(overlay)
            || size.width <= 0.0
            || size.height <= 0.0
            || !self.overlay_shown(overlay)
        {
            return false;
        }
        let window = self.viewport.unwrap_or_default();
        let free = self.uncovered(Rect::new(0.0, 0.0, window.width, window.height));
        let leaves = place.is_some_and(|place| host != Canvas::WINDOW || !fits(place, size, free));
        self.overlays[at].leaving = if leaves {
            Leaving::Leaves
        } else {
            Leaving::Stays
        };
        leaves
    }

    /// Places the overlay at `at` beside the window when it does not fit into it.
    /// Returns whether any rectangle or clip changed, or `None` when it shows in
    /// the window.
    pub(super) fn place_beside(
        &mut self,
        at: usize,
        anchor: Rect,
        direction: WritingDirection,
        now: bool,
    ) -> Option<bool> {
        let beside = self.beside?;
        let overlay = &self.overlays[at];
        let root = overlay.root;
        let host = self.nodes[self.nodes[root].parent?].canvas;
        if overlay.marks {
            return self.mark_in_picture(at, anchor, host, now);
        }
        let above = hangs_below(overlay.placement, anchor);
        let place = popup_place(overlay, anchor, direction);
        if !self.leaves(at, place.as_ref(), host) {
            return None;
        }
        let place = place?;

        let mut known = self.pictures.iter().position(|one| one.root == root);
        // A surface stays beside the one that it opened beside, so what hangs off
        // another one now needs a new surface.
        if let Some(at) = known
            && self.pictures[at].host != host
        {
            self.pictures.remove(at);
            self.pictures_changed = true;
            known = None;
        }
        let limit = known.and_then(|known| self.pictures[known].limit);
        let room = (beside.room.height - above).max(1.0);
        let is_measured = known.is_some_and(|known| self.pictures[known].measured == Some(room));
        let mut wanted = None;
        if let Some(limit) = limit {
            if now && !is_measured {
                wanted = Some(self.measure_beside(at, room));
            }
            self.fit_beside(at, limit.min(room), now);
        } else {
            self.fit_beside(at, room, now);
            wanted = Some(ceil(self.margin_box(root)));
        }
        let size = ceil(self.margin_box(root));

        let known = known.unwrap_or_else(|| {
            let shadow = self.shadow_around(root);
            let canvas = self.next_canvas();
            self.pictures.push(Picture {
                canvas,
                root,
                host,
                area: Rect::default(),
                place: place.shadow(shadow),
                wanted: Size::default(),
                measured: None,
                position: None,
                limit: None,
                given: None,
                hidden: false,
                ended: false,
                draws: false,
                moved: true,
                damage: DamageAccumulator::new(),
                painted: 0,
            });
            self.pictures_changed = true;
            self.pictures.len() - 1
        });
        let window = Rect::default();
        let start = self.canvas_area(host, window).origin();
        let hidden = !self.overlay_shown(&self.overlays[at]);
        let picture = &mut self.pictures[known];
        let shadow = picture.place.shadow;
        let place = PopupPlace {
            anchor: place.anchor.translated(Point {
                x: -start.x,
                y: -start.y,
            }),
            grab: overlay_grabs(&self.overlays[at], beside, host),
            ..place.shadow(shadow)
        };
        let around = |size: Size| Size {
            width: size.width + shadow.left + shadow.right,
            height: size.height + shadow.top + shadow.bottom,
        };
        let wanted = wanted.map_or(picture.wanted, around);
        let size = picture.given.map_or(around(size), |given| {
            let size = around(size);
            Size {
                width: size.width.min(given.width),
                height: size.height.min(given.height),
            }
        });
        let position = picture.position.unwrap_or_else(|| {
            let far = Rect::new(-FAR, -FAR, FAR, FAR);
            place.place(wanted, far).origin()
        });
        let origin = Point {
            x: start.x + position.x,
            y: start.y + position.y,
        };
        let area = Rect::new(
            origin.x,
            origin.y,
            origin.x + size.width,
            origin.y + size.height,
        );
        if now {
            picture.measured = Some(room);
        }
        if (picture.place, picture.wanted) != (place, wanted) {
            (picture.place, picture.wanted) = (place, wanted);
            picture.moved = true;
        }
        if picture.hidden != hidden {
            picture.hidden = hidden;
            self.pictures_changed = true;
        }
        let picture = &mut self.pictures[known];
        let is_same = picture.area == area;
        if !is_same {
            picture.area = area;
            picture.damage.add_full();
        }
        let canvas = picture.canvas;
        let content = Point {
            x: area.x0 + self.whole_pixels(shadow.left),
            y: area.y0 + self.whole_pixels(shadow.top),
        };
        if !now && is_same && self.overlays[at].origin == content {
            return Some(false);
        }
        self.overlays[at].origin = content;
        Some(self.update_on(canvas, root, content, area, hidden))
    }

    /// Returns `length` rounded up to whole physical pixels, which whole logical
    /// ones are not at every scale. What begins there is sharp.
    fn whole_pixels(&self, length: f32) -> f32 {
        (length * self.scale).ceil() / self.scale
    }

    /// Lays out the overlay `root` on `canvas`, as
    /// [`WidgetTree::update_overlay`] does on the window.
    fn update_on(
        &mut self,
        canvas: Canvas,
        root: WidgetId,
        origin: Point,
        clip: Rect,
        hidden: bool,
    ) -> bool {
        self.walked = canvas;
        let changed = self.update_overlay(root, origin, clip, hidden);
        self.walked = Canvas::WINDOW;
        changed
    }

    /// Places what marks a rectangle of a node in the picture `host` in the same
    /// picture. Returns `None` when the node is in the window.
    fn mark_in_picture(
        &mut self,
        at: usize,
        anchor: Rect,
        host: Canvas,
        now: bool,
    ) -> Option<bool> {
        let area = self.picture(host)?.area;
        let overlay = &self.overlays[at];
        let root = overlay.root;
        let line = overlay.mark()?.translated(anchor.origin());
        let lowest = if (line.y0 + line.y1) * 0.5 < area.y1 {
            area.y1 - MARK_ROOM
        } else {
            f32::INFINITY
        };
        let origin = Point {
            x: line.x0,
            y: line.y1.min(lowest),
        };
        if !now && origin == overlay.origin {
            return Some(false);
        }
        let hidden = !self.overlay_shown(overlay);
        self.overlays[at].origin = origin;
        Some(self.update_on(host, root, origin, area, hidden))
    }

    /// Gives the overlay at `at` a room of this `height` below what it hangs off.
    fn fit_beside(&mut self, at: usize, height: f32, now: bool) {
        let (anchor, free) = self.free_beside(at, height);
        self.fit_overlay(at, anchor, free, now);
    }

    /// Returns an anchor and what is free around it, between which the overlay at
    /// `at` has a room of this `height`.
    fn free_beside(&self, at: usize, height: f32) -> (Rect, Rect) {
        let top = match self.overlays[at].placement {
            Placement::BelowRect(rect) => -rect.y1,
            _ => 0.0,
        };
        let free = Rect::new(0.0, 0.0, FAR, height);
        (Rect::new(0.0, top, 0.0, top), free)
    }

    /// Returns the size that the overlay at `at` would have in a room of this
    /// `height`, and leaves it as it is, with what it has scrolled to.
    fn measure_beside(&mut self, at: usize, height: f32) -> Size {
        let root = self.overlays[at].root;
        let engine = self.nodes[root].taffy;
        let (anchor, free) = self.free_beside(at, height);
        let room = self.overlay_room(at, anchor, free);
        let before = self.overlays[at].room.replace(room);
        let limit = self.overlay_max_height(root);
        self.overlays[at].room = before;
        let Some(limit) = limit else {
            return ceil(self.margin_box(root));
        };
        let style = self.engine_style(engine).clone();
        let mut free = style.clone();
        free.max_size.height = taffy::LengthPercentageAuto::length(limit);
        self.run_with_style(root, free);
        let size = ceil(self.margin_box(root));
        self.run_with_style(root, style);
        size
    }

    fn run_with_style(&mut self, root: WidgetId, style: taffy::Style) {
        self.set_engine_style(self.nodes[root].taffy, style);
        self.run_engine(root, CONTENT_SIZED);
        self.round_child(root, Place::default());
    }

    fn next_canvas(&mut self) -> Canvas {
        loop {
            self.canvases = self.canvases.checked_add(1).unwrap_or(NonZeroU16::MIN);
            let canvas = Canvas(self.canvases);
            if canvas != Canvas::WINDOW && self.picture(canvas).is_none() {
                return canvas;
            }
        }
    }

    /// Returns how far the shadows of `root` reach over its margin at each edge,
    /// in whole logical pixels.
    fn shadow_around(&self, root: WidgetId) -> Edges<f32> {
        let node = &self.nodes[root];
        let margin = node.layout.margin;
        let mut reach = Edges::all(0.0_f32);
        for shadow in node
            .resolved
            .paint
            .shadows
            .iter()
            .flat_map(|all| all.iter())
        {
            let out = shadow.spread + shadow.blur.max(0.0) * 1.5;
            let past = |out: f32, margin: f32| (out - margin).ceil().clamp(0.0, MOST_SHADOW);
            reach.top = reach.top.max(past(out - shadow.offset.y, margin.top));
            reach.right = reach.right.max(past(out + shadow.offset.x, margin.right));
            reach.bottom = reach.bottom.max(past(out + shadow.offset.y, margin.bottom));
            reach.left = reach.left.max(past(out - shadow.offset.x, margin.left));
        }
        reach
    }

    /// Takes where the window system put the surface of `canvas` on the one it
    /// goes beside.
    pub(crate) fn picture_put(&mut self, canvas: Canvas, position: Point) {
        let is_finite = position.x.is_finite() && position.y.is_finite();
        if let Some(picture) = self.picture_mut(canvas)
            && is_finite
            && picture.position != Some(position)
        {
            picture.position = Some(position);
            self.move_overlays();
        }
    }

    /// Takes the size that the window system gave the surface of `canvas`. When
    /// that is less than the overlay wants, a list in it scrolls, and what is
    /// still too large ends at the edge. A size without any room says nothing.
    pub(crate) fn picture_sized(&mut self, canvas: Canvas, size: Size) {
        if size.width < 1.0 || size.height < 1.0 {
            return;
        }
        let Some(picture) = self.picture_mut(canvas) else {
            return;
        };
        let shadow = picture.place.shadow;
        let is_lower = size.height.round() < picture.wanted.height;
        let is_less = is_lower || size.width.round() < picture.wanted.width;
        let limit = is_lower.then(|| (size.height - shadow.top - shadow.bottom).max(1.0));
        let given = is_less.then_some(size);
        if (picture.limit, picture.given) != (limit, given) {
            (picture.limit, picture.given) = (limit, given);
            self.layout_dirty = true;
        }
    }

    /// Returns whether the surface of `canvas` is to be there.
    pub(crate) fn picture_shows(&self, canvas: Canvas) -> bool {
        canvas == Canvas::WINDOW
            || self.picture(canvas).is_some_and(|picture| {
                !picture.ended && !picture.hidden && self.picture_shows(picture.host)
            })
    }

    /// Notes that the surface of `canvas` is gone, and returns the signal that
    /// keeps its overlay open. What is left of the overlay shows nowhere.
    pub(crate) fn end_picture(&mut self, canvas: Canvas) -> Option<RwSignal<bool>> {
        let picture = self.picture_mut(canvas)?;
        (picture.ended, picture.draws) = (true, false);
        let root = picture.root;
        self.pictures_changed = true;
        let mut overlays = self.overlays.iter();
        let overlay = overlays.find(|overlay| overlay.root == root)?;
        Some(overlay.open.clone())
    }

    /// Returns an overlay beside the window that the window system did not close.
    pub(crate) fn unended_picture(&self) -> Option<Canvas> {
        let picture = self.pictures.iter().find(|picture| !picture.ended)?;
        Some(picture.canvas)
    }

    /// Shows the overlay of `canvas` in the window, because the window system
    /// shows no surface for it.
    pub(crate) fn return_picture(&mut self, canvas: Canvas) {
        if let Some(root) = self.picture(canvas).map(|picture| picture.root) {
            self.take_back(root, Leaving::Refused);
        }
    }

    /// Opens the picture of the overlay `root` again after its surface closed,
    /// because the overlay is open again.
    pub(super) fn reopen_picture(&mut self, root: WidgetId) {
        let mut pictures = self.pictures.iter_mut();
        if let Some(picture) = pictures.find(|one| one.root == root)
            && picture.ended
        {
            picture.ended = false;
            (picture.position, picture.limit, picture.given) = (None, None, None);
            picture.damage.add_full();
            self.layout_dirty = true;
            self.pictures_changed = true;
        }
    }

    /// Forgets the pictures of the overlays in `gone`.
    pub(super) fn drop_pictures(&mut self, gone: &[WidgetId]) {
        let before = self.pictures.len();
        self.pictures
            .retain(|picture| !gone.contains(&picture.root));
        self.pictures_changed |= self.pictures.len() < before;
    }

    /// Returns whether a menu beside the window has the keyboard or gets it.
    pub(crate) fn has_menu_beside(&self) -> bool {
        self.pictures
            .iter()
            .any(|one| one.place.grab && self.picture_shows(one.canvas))
    }

    /// Returns the canvas that the pointer is on when it is over the surface of
    /// `canvas`. A tooltip lets it through to what is below.
    pub(crate) fn pointer_canvas(&self, canvas: Canvas) -> Canvas {
        let Some(picture) = self.picture(canvas) else {
            return canvas;
        };
        let mut overlays = self.overlays.iter();
        let passes = overlays.any(|one| one.root == picture.root && one.passes_pointer);
        if passes { picture.host } else { canvas }
    }

    /// Rebuilds `list` with what shows on `canvas`, moved to the corner of its
    /// surface.
    pub(crate) fn build_picture_list(&self, canvas: Canvas, list: &mut DisplayList) {
        list.clear();
        if let Some(picture) = self.picture(canvas) {
            let start = picture.area.origin();
            list.push_offset(Point {
                x: -start.x,
                y: -start.y,
            });
            for overlay in &self.overlays {
                if self.nodes[overlay.root].canvas == canvas && self.overlay_shown(overlay) {
                    self.emit(overlay.root, list, None);
                }
            }
            list.pop_offset();
        }
        list.finish();
    }
}

/// The largest shadow at one edge, in logical pixels.
const MOST_SHADOW: f32 = 512.0;

/// Further than any monitor reaches, in logical pixels.
const FAR: f32 = 65536.0;

/// Returns whether `overlay` asks for the keyboard beside the window. A tooltip
/// never does. A submenu needs it as little as inside of the window, since the
/// menu it hangs off has it.
fn overlay_grabs(overlay: &Overlay, beside: Beside, host: Canvas) -> bool {
    overlay.layer == Layer::Popup && beside.grabs && host == Canvas::WINDOW
}

fn ceil(size: Size) -> Size {
    Size {
        width: size.width.ceil(),
        height: size.height.ceil(),
    }
}

/// Returns whether `overlay` can show beside the window. A dialog, a toast and
/// what covers the window or sits in its corner cannot.
fn may_leave(overlay: &Overlay) -> bool {
    let is_popup = matches!(overlay.layer, Layer::Popup | Layer::Tooltip) && !overlay.marks;
    let direction = WritingDirection::default();
    is_popup && popup_place(overlay, Rect::default(), direction).is_some()
}

/// Returns the height of what an overlay goes below or above, which it leaves
/// free on the monitor.
fn hangs_below(placement: Placement, anchor: Rect) -> f32 {
    match placement {
        Placement::Below | Placement::Above | Placement::BelowEnd | Placement::AboveEnd => {
            anchor.height()
        }
        Placement::BelowRect(rect) => rect.height(),
        _ => 0.0,
    }
}

/// Returns the place beside the window that `overlay` stands for, or `None` for
/// one that belongs to the window.
fn popup_place(overlay: &Overlay, anchor: Rect, direction: WritingDirection) -> Option<PopupPlace> {
    let from = |rect: Rect| rect.translated(anchor.origin());
    let (anchor, side, align) = match overlay.placement {
        Placement::Below => (anchor, PopupSide::Below, PopupAlign::Start),
        Placement::Above => (anchor, PopupSide::Above, PopupAlign::Start),
        Placement::BelowEnd => (anchor, PopupSide::Below, PopupAlign::End),
        Placement::AboveEnd => (anchor, PopupSide::Above, PopupAlign::End),
        Placement::After => (anchor, PopupSide::After, PopupAlign::Start),
        Placement::BelowRect(rect) => (from(rect), PopupSide::Below, PopupAlign::Start),
        Placement::At(at) => {
            let point = from(Rect::new(at.x, at.y, at.x, at.y));
            (point, PopupSide::Below, PopupAlign::Start)
        }
        _ => return None,
    };
    let place = PopupPlace::new(anchor).side(side).align(align);
    Some(place.direction(direction))
}

/// Returns whether an overlay of `size` fits in `free` at `place` without
/// covering what it belongs to.
fn fits(place: &PopupPlace, size: Size, free: Rect) -> bool {
    let shown = place.place(size, free);
    let is_whole = size.width <= free.width() && size.height <= free.height();
    let covers = !shown.intersect(place.anchor).is_empty();
    is_whole && !covers
}
