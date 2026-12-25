use super::cascade::StyleChange;
use super::{WidgetId, WidgetTree};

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
        self.re_resolve(content);
        self.refresh_writing_direction(content);
        self.styles_changed(StyleChange::Ancestry(content));
        self.retry_pending_kept_placements(content);
    }
}
