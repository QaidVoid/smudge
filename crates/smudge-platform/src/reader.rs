//! The connection of a window to the assistive technology of the system, on the backends
//! that talk to the window system themselves.
//!
//! A window has one only while it shows and may be read. The adapter waits on a thread of
//! its own until assistive technology asks for something, and an app without a message bus
//! goes on without one.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use accesskit_unix::Adapter;

use crate::a11y_delivery::ReaderLink;
use crate::backend::Waker;

/// What assistive technology reads of one window.
pub(crate) struct Reader {
    adapter: Adapter,
    /// The root of the tree that was handed out, if one was.
    root: Option<NodeId>,
}

impl Reader {
    /// Connects a window that has the input focus or not, as `focused` says. Also returns
    /// the count of its readers, which wake the run through `waker`.
    pub(crate) fn new(waker: &Waker, focused: bool) -> (Reader, Arc<AtomicUsize>) {
        let (link, readers) = ReaderLink::new(waker);
        let mut adapter = Adapter::new(link.clone(), link.clone(), link);
        adapter.update_window_focus_state(focused);
        let root = None;
        (Reader { adapter, root }, readers)
    }

    /// Hands over `update`, if anybody reads the window.
    pub(crate) fn tell(&mut self, update: impl FnOnce() -> TreeUpdate) {
        let root = &mut self.root;
        self.adapter.update_if_active(|| {
            let update = update();
            *root = update.tree.as_ref().map(|tree| tree.root).or(*root);
            update
        });
    }

    /// Tells whether the window has the input focus.
    pub(crate) fn tell_focus(&mut self, focused: bool) {
        self.adapter.update_window_focus_state(focused);
    }

    /// Tells where the window is on the desktop, with its frame and without it, in
    /// physical pixels.
    #[cfg(feature = "x11")]
    pub(crate) fn tell_place(&mut self, outer: accesskit::Rect, inner: accesskit::Rect) {
        self.adapter.set_root_window_bounds(outer, inner);
    }
}

impl Drop for Reader {
    /// Empties the tree first. The thread of the adapter holds the tree too, and
    /// could hand it out until it hears that the adapter ended. The nodes that are
    /// gone from the tree also leave the bus, where they would stay otherwise.
    fn drop(&mut self) {
        let Some(root) = self.root else {
            return;
        };
        self.adapter.update_window_focus_state(false);
        self.adapter.update_if_active(|| TreeUpdate {
            nodes: vec![(root, Node::new(Role::Window))],
            tree: Some(TreeInfo::new(root)),
            tree_id: TreeId::ROOT,
            focus: root,
        });
    }
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;
