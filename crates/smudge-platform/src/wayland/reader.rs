//! What assistive technology reads of the windows.
//!
//! A window has an adapter only while it shows and may be read. The adapter waits
//! on a thread of its own until assistive technology asks for something, and an app
//! without a message bus goes on without one.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use accesskit_unix::Adapter;

use super::LayerWindow;
use super::window::Shown;
use crate::a11y_delivery::ReaderLink;
use crate::driver::Driver;

/// The connection of one window to the assistive technology of the system.
pub(super) struct Reader {
    adapter: Adapter,
    /// The root of the tree that was handed out, if one was.
    root: Option<NodeId>,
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

impl Shown {
    /// Returns whether assistive technology may read the window. While the session
    /// is locked only what covers a monitor can be read, because everybody in front
    /// of the machine hears a screen reader.
    fn may_be_read(&self) -> bool {
        self.guard.is_some() || !self.shell.is_locked()
    }
}

impl LayerWindow {
    /// Lets assistive technology read the window, which `shows` something, and
    /// takes it away from there when it may not be read. Returns the count of the
    /// readers from now on if that changed anything. What a reader asked for before
    /// that comes with the old count and reaches no window.
    pub(crate) fn follow_readers(&self, shows: bool) -> Option<Arc<AtomicUsize>> {
        let mut reader = self.0.reader.borrow_mut();
        let is_read = shows && self.0.may_be_read();
        if is_read == reader.is_some() {
            return None;
        }
        if !is_read {
            *reader = None;
            return Some(Arc::default());
        }
        let (link, readers) = ReaderLink::new(&self.0.shell.waker);
        let mut adapter = Adapter::new(link.clone(), link.clone(), link);
        adapter.update_window_focus_state(self.0.has_keyboard());
        *reader = Some(Reader {
            adapter,
            root: None,
        });
        Some(readers)
    }

    /// Hands `update` to the assistive technology that reads the window, if any does.
    pub(crate) fn tell_readers(&self, update: impl FnOnce() -> TreeUpdate) {
        if let Some(reader) = &mut *self.0.reader.borrow_mut() {
            let root = &mut reader.root;
            reader.adapter.update_if_active(|| {
                let update = update();
                *root = update.tree.as_ref().map(|tree| tree.root).or(*root);
                update
            });
        }
    }

    /// Tells assistive technology whether the window has the input focus.
    pub(crate) fn tell_focus(&self, focused: bool) {
        if let Some(reader) = &mut *self.0.reader.borrow_mut() {
            reader.adapter.update_window_focus_state(focused);
        }
    }
}

/// Lets assistive technology read the windows of `driver` that may be read now, and
/// no others.
pub(super) fn follow(driver: &mut Driver) {
    driver.each(|pane, app| pane.follow_readers(app));
}
