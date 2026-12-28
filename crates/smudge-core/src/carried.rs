//! The part of a widget tree in a drag that the window system runs.
//!
//! The drag begins like one inside of the app. Once the window system has it, the
//! tree of the source only keeps the preview, and each tree finds its own targets.

use std::any::Any;
use std::rc::Rc;

use super::interaction::Interaction;
use super::overlay::{Layer, Overlay};
use super::{WidgetId, WidgetTree};
use crate::drag::{DragAction, DragActions, DragPayload};
use crate::geometry::{Point, Rect};
use crate::paint::DisplayList;

impl WidgetTree {
    /// Returns the source of the drag that just began, if other apps may have it, with
    /// what they get.
    pub(crate) fn leaving_payload(&mut self) -> Option<(DragPayload, DragActions)> {
        if self.touch.pressing() {
            return None;
        }
        let drag = self.dnd.as_ref().filter(|drag| drag.payload.is_some())?;
        let node = self.nodes.get(drag.source)?;
        let (build, actions) = node.handlers.dnd.as_ref()?.out.as_ref()?;
        Some((node.owner.with(build), *actions))
    }

    /// Returns whether a drag left its source since the last question.
    pub(crate) fn drag_began(&mut self) -> bool {
        std::mem::take(&mut self.dnd_began)
    }

    /// Hands the drag over to the window system. The press is over for the tree, whose
    /// release the window system keeps. Returns the source and what it carries.
    pub(crate) fn hand_over_drag(&mut self) -> Option<(WidgetId, Rc<dyn Any>)> {
        let mut drag = self.dnd.take()?;
        let payload = drag.payload.take()?;
        self.carry_over(drag.target, None);
        self.lifted = Some(drag.source);
        let mut overlays = self.overlays.iter();
        if let Some(preview) = overlays.find(|one| self.is_lifted(one)).map(|one| one.root) {
            self.queue_subtree_damage(preview);
        }
        self.end_press(None);
        Some((drag.source, payload))
    }

    /// Returns the deepest node at `position` that takes `payload`.
    pub(crate) fn carry_target(&self, position: Point, payload: &Rc<dyn Any>) -> Option<WidgetId> {
        self.drop_target_at(position, payload)
    }

    /// Moves the highlight of a target from the node `old` to the node `new`.
    pub(crate) fn carry_over(&mut self, old: Option<WidgetId>, new: Option<WidgetId>) {
        if old != new {
            if let Some(old) = old {
                self.set_bit(old, Interaction::DROP, false);
            }
            if let Some(new) = new {
                self.set_bit(new, Interaction::DROP, true);
            }
        }
    }

    /// Drops `payload` at `position`, and returns whether a node took it.
    pub(crate) fn drop_carried(&mut self, position: Point, payload: Rc<dyn Any>) -> bool {
        let target = self.drop_target_at(position, &payload);
        let Some(target) = target.filter(|&id| self.can_receive_input(id)) else {
            return false;
        };
        let at = self.content_position(target, position);
        self.run_drop(target, payload, at);
        true
    }

    /// Tells `source` that its drag is over, whether somebody `took` it, and what
    /// another app did with it. `missed` is where in this window nobody did.
    pub(crate) fn end_carried(
        &mut self,
        source: WidgetId,
        took: bool,
        missed: Option<Point>,
        action: Option<DragAction>,
    ) {
        self.close_preview(source);
        if let Some(position) = missed {
            self.run_drag_miss(source, position);
        }
        if let Some(action) = action {
            self.run_drag_action(source, action);
        }
        self.run_drag_end(source, took);
    }

    /// Returns whether `overlay` is the preview of a drag that the window system runs,
    /// which shows beside the pointer and not in the window.
    pub(super) fn is_lifted(&self, overlay: &Overlay) -> bool {
        self.lifted.is_some()
            && overlay.passes_pointer
            && overlay.layer == Layer::Dialog
            && self.nodes[overlay.root].parent == self.lifted
    }

    /// Rebuilds `list` with the preview of the drag that the window system runs, and
    /// returns what it covers around the place of the pointer. There is none before a
    /// frame laid it out.
    pub(crate) fn build_lifted_list(&self, list: &mut DisplayList) -> Option<Rect> {
        let overlay = self
            .overlays
            .iter()
            .find(|one| self.is_lifted(one) && self.overlay_shown(one))?;
        let rect = self.nodes[overlay.root].rect;
        if rect.is_empty() {
            return None;
        }
        let shadow = self.shadow_around(overlay.root);
        let area = Rect::new(
            -shadow.left,
            -shadow.top,
            rect.width() + shadow.right,
            rect.height() + shadow.bottom,
        );
        list.clear();
        list.push_offset(Point {
            x: -rect.x0 - area.x0,
            y: -rect.y0 - area.y0,
        });
        self.emit(overlay.root, list, None, false);
        list.pop_offset();
        list.finish();
        Some(area)
    }
}
