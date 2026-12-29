use std::rc::Rc;

use super::cascade::StyleChange;
use super::{WidgetId, WidgetTree};
use crate::geometry::{Color, Corners, Rect};
use crate::paint::{DisplayList, PaintOp};
use crate::style::Shadow;
use crate::theme::Theme;
use crate::window::WindowShape;

/// How far around the window a frame hears the pointer, in logical pixels.
const REACH: f32 = 32.0;

impl WidgetTree {
    /// Takes the root out of the tree, which is empty then, so that a frame can
    /// mount. [`WidgetTree::frame_content`] has to follow at once.
    pub(crate) fn lift_content(&mut self) -> Option<WidgetId> {
        self.root.take()
    }

    /// Puts the lifted `content` in the place of `slot`, a node without children in
    /// the frame that mounted since, and returns whether that worked. Without a slot
    /// inside of the frame, the content is the root again and the frame goes.
    pub(crate) fn frame_content(&mut self, content: WidgetId, slot: Option<WidgetId>) -> bool {
        let place = slot.and_then(|slot| {
            let parent = self.nodes.get(slot)?.parent?;
            let children = &self.nodes[parent].children;
            let at = children.iter().position(|child| *child == slot)?;
            Some((slot, parent, at))
        });
        match place {
            Some((slot, parent, at)) => {
                self.move_subtree(content, parent, at);
                self.remove(slot);
                self.framed = Some(content);
                self.re_resolve(content);
            }
            None => self.put_back(content),
        }
        place.is_some()
    }

    /// Takes the frame away, which has to be there. What was in it is the root again.
    /// The tree is empty if the frame removed that before.
    pub(crate) fn unframe(&mut self) {
        let Some(content) = self.framed.take() else {
            if let Some(frame) = self.root {
                self.remove(frame);
            }
            return;
        };
        self.remember_move(content);
        self.detach_moved_child(content);
        self.put_back(content);
    }

    /// Makes `content`, which has no parent, the root in place of the one there is.
    fn put_back(&mut self, content: WidgetId) {
        if let Some(frame) = self.root {
            self.remove(frame);
        }
        self.root = Some(content);
        self.shape.take();
        self.re_resolve(content);
        self.refresh_writing_direction(content);
        self.styles_changed(StyleChange::Ancestry(content));
        self.retry_pending_kept_placements(content);
    }

    /// Returns the radius of each corner of the window, if one of them is round.
    pub(crate) fn window_corners(&self) -> Option<Corners> {
        let corners = self.shape.borrow().as_ref()?.corners;
        (corners != Corners::ZERO).then_some(corners)
    }

    /// Takes what is behind the content of the window.
    pub(crate) fn set_backing(&mut self, color: Color) {
        self.backing = color;
        if let Some(shape) = &mut *self.shape.borrow_mut()
            && shape.opaque != color.is_opaque()
        {
            Rc::make_mut(shape).opaque = color.is_opaque();
        }
    }

    /// Starts `list` with the round corners of the window and what is behind its
    /// content, and returns whether it has such corners. All that follows is inside
    /// of them until the clip ends.
    pub(super) fn cut_window(&self, list: &mut DisplayList) -> bool {
        let Some((radii, size)) = self.window_corners().zip(self.viewport) else {
            return false;
        };
        let rect = Rect::new(0.0, 0.0, size.width, size.height);
        list.push_rounded_clip(rect, radii);
        if self.backing.a > 0 {
            list.push_op(PaintOp::FillRect {
                rect,
                radius: Corners::ZERO,
                brush: self.backing.into(),
            });
        }
        true
    }

    /// Returns the part of the surroundings of `window` in which its frame hears the
    /// pointer, which grips beside the window need.
    pub(super) fn reach_of_frame(&self, window: Rect) -> Rect {
        if self.framed.is_none() {
            return window;
        }
        Rect::new(
            window.x0 - REACH,
            window.y0 - REACH,
            window.x1 + REACH,
            window.y1 + REACH,
        )
    }
}

/// Keeps the round `corners` and the `shadows` of a window's frame in `shape`, which
/// stays the same one while they do.
pub(super) fn reshape(
    shape: &mut Option<Rc<WindowShape>>,
    corners: Corners,
    shadows: &[Shadow],
    theme: &Theme,
) {
    let is_plain = corners == Corners::ZERO && shadows.is_empty();
    let shadows = shadows.iter().map(|shadow| Shadow {
        color: shadow.color.resolve(theme).into(),
        ..shadow.clone()
    });
    let is_same = shape.as_ref().map_or(is_plain, |known| {
        known.corners == corners && known.shadows.iter().cloned().eq(shadows.clone())
    });
    if !is_same {
        let shadows = shadows.collect();
        let opaque = shape.as_ref().is_some_and(|known| known.opaque);
        *shape = (!is_plain).then(|| {
            Rc::new(WindowShape {
                corners,
                shadows,
                opaque,
            })
        });
    }
}
