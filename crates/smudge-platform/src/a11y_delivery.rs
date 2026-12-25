//! What the reader of the accessibility tree has been sent, and when it is
//! due more.

#[cfg(all(feature = "_window", not(target_os = "android")))]
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use smudge_core::app::App;

#[cfg(all(feature = "_window", not(target_os = "android")))]
use crate::backend::{PlatformEvent, Waker};

/// What the window does about the tree now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum A11yWork {
    /// Nothing is due.
    Idle,
    /// An update is due.
    Publish,
    /// A frame has to run before the update.
    Redraw,
}

/// What the reader's side of the accessibility bridge asks of the window.
#[cfg_attr(
    any(not(feature = "_window"), target_os = "android"),
    expect(dead_code, reason = "the backend asks for the tree there")
)]
pub(crate) enum ReaderEvent {
    /// A reader arrived and needs the whole tree.
    InitialTreeRequested,
    /// The user ran an action in an assistive tool.
    ActionRequested(accesskit::ActionRequest),
    /// The last reader left.
    AccessibilityDeactivated,
}

/// Brings what the readers of one window ask for to the run loop, from the thread
/// of the adapter.
#[cfg(all(feature = "_window", not(target_os = "android")))]
#[derive(Clone)]
pub(crate) struct ReaderLink {
    readers: Arc<AtomicUsize>,
    waker: Waker,
}

#[cfg(all(feature = "_window", not(target_os = "android")))]
impl ReaderLink {
    /// Creates a link that posts through `waker`, and returns it with the count of
    /// the readers that arrived, by which the window knows what is meant for it.
    pub(crate) fn new(waker: &Waker) -> (ReaderLink, Arc<AtomicUsize>) {
        let readers = Arc::<AtomicUsize>::default();
        let link = ReaderLink {
            readers: Arc::clone(&readers),
            waker: waker.clone(),
        };
        (link, readers)
    }

    fn send(&self, generation: usize, event: ReaderEvent) {
        let readers = Arc::clone(&self.readers);
        self.waker
            .post(PlatformEvent::A11y(readers, generation, event));
    }
}

#[cfg(all(feature = "_window", not(target_os = "android")))]
impl accesskit::ActivationHandler for ReaderLink {
    fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
        let next = self.readers.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.send(next, ReaderEvent::InitialTreeRequested);
        None
    }
}

#[cfg(all(feature = "_window", not(target_os = "android")))]
impl accesskit::ActionHandler for ReaderLink {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        self.send(
            self.readers.load(Ordering::Acquire),
            ReaderEvent::ActionRequested(request),
        );
    }
}

#[cfg(all(feature = "_window", not(target_os = "android")))]
impl accesskit::DeactivationHandler for ReaderLink {
    fn deactivate_accessibility(&mut self) {
        self.send(
            self.readers.load(Ordering::Acquire),
            ReaderEvent::AccessibilityDeactivated,
        );
    }
}

/// The reader being served and what it still has to hear.
#[derive(Default)]
pub(crate) struct A11yDelivery {
    generation: usize,
    active: bool,
    /// Whether the next update carries the whole tree.
    pub(crate) full: bool,
    /// The current window root, always available after a full update.
    root: Option<accesskit::NodeId>,
    /// The focus last sent to this reader.
    sent: Option<accesskit::NodeId>,
    /// A tentative target, its focus visit and whether its owner changed
    /// again on recheck.
    pending: Option<(accesskit::NodeId, u64, bool)>,
    /// Consecutive frames held while a paint wake settles.
    held: u8,
}

impl A11yDelivery {
    /// The full tree covers changes from before activation. Announcements
    /// from that time are stale.
    pub(crate) fn activate(app: &mut App) -> Self {
        let _ = app.take_a11y_changes();
        Self {
            active: true,
            full: true,
            ..Self::default()
        }
    }

    /// Returns whether a reader is being served.
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// Starts a reader once, even when a pending update reached the new
    /// reader before its request reached the event loop.
    fn start(&mut self, app: &mut App, generation: usize) -> bool {
        if self.active && self.generation == generation {
            return false;
        }
        *self = Self::activate(app);
        self.generation = generation;
        true
    }

    /// Returns whether the event can have left frame work. Stale requests
    /// must not operate on a later reader's tree.
    pub(crate) fn event(
        &mut self,
        app: &mut App,
        projection: &smudge_a11y::Projection,
        current: &AtomicUsize,
        generation: usize,
        event: ReaderEvent,
    ) -> bool {
        if generation != current.load(Ordering::Acquire) {
            return false;
        }
        match event {
            ReaderEvent::InitialTreeRequested => self.start(app, generation),
            ReaderEvent::ActionRequested(request) => {
                if !self.active || generation != self.generation {
                    return false;
                }
                crate::a11y_actions::dispatch(app, projection, request);
                true
            }
            ReaderEvent::AccessibilityDeactivated => {
                *self = Self::default();
                false
            }
        }
    }

    /// The initial tree is due at the first frame. After that a paint
    /// wake already requested the next frame. Outside a paced run, give
    /// the binding and a resulting repaint a chance to settle.
    /// Further consecutive wakes count as continuous motion too, whether
    /// they come from timers, queued messages or repeated input.
    pub(crate) fn work(
        &mut self,
        app: &App,
        app_woke: bool,
        before_wait: bool,
        driven: bool,
    ) -> A11yWork {
        if !self.active || before_wait && app_woke {
            return A11yWork::Idle;
        }
        if !app_woke {
            self.held = 0;
        } else if self.root.is_some() && !driven && self.held < 2 {
            self.held += 1;
            return A11yWork::Idle;
        }
        if !(self.full || self.pending.is_some() || app.has_a11y_changes()) {
            A11yWork::Idle
        } else if before_wait && app.needs_frame() {
            A11yWork::Redraw
        } else {
            A11yWork::Publish
        }
    }

    /// Check the generation while the adapter accepts the update. A reader
    /// that arrived during projection needs its own full tree, even when
    /// the queued activation and deactivation events have not run yet.
    pub(crate) fn accept(
        &mut self,
        current: &AtomicUsize,
        prepared: accesskit::TreeUpdate,
        projection: &mut smudge_a11y::Projection,
        app: &mut App,
        (size, scale): ((u32, u32), f32),
        app_woke: bool,
    ) -> accesskit::TreeUpdate {
        if self.start(app, current.load(Ordering::Acquire)) {
            self.project(projection, app, size, scale, app_woke)
        } else {
            prepared
        }
    }

    /// Returns the update the reader is due, when there is one.
    pub(crate) fn update(
        &mut self,
        projection: &mut smudge_a11y::Projection,
        app: &mut App,
        size: (u32, u32),
        scale: f32,
        app_woke: bool,
    ) -> Option<accesskit::TreeUpdate> {
        let before = self.sent;
        let update = self.project(projection, app, size, scale, app_woke);
        (before != self.sent || !update.nodes.is_empty() || update.tree.is_some()).then_some(update)
    }

    /// Let the tree and announcements progress while a newly focused
    /// widget might still withdraw itself. A paint wake defers the focus
    /// until the next frame. If that frame invalidates its owner, allow
    /// the resulting binding to run as well. Further invalidations of
    /// the same target are indistinguishable from continuous motion, so
    /// report the target if it still holds focus.
    fn project(
        &mut self,
        projection: &mut smudge_a11y::Projection,
        app: &mut App,
        (width, height): (u32, u32),
        scale: f32,
        app_woke: bool,
    ) -> accesskit::TreeUpdate {
        let full = std::mem::take(&mut self.full);
        let (width, height) = (f64::from(width), f64::from(height));
        let (mut update, invalidated) = if app_woke && self.pending.is_some() {
            projection.update_with_focus_invalidation(app, width, height, scale, full)
        } else {
            (projection.update(app, width, height, scale, full), false)
        };
        if let Some(tree) = &update.tree {
            self.root = Some(tree.root);
        }
        let focus = update.focus;
        let revision = app.focus_revision();
        let previous = self
            .pending
            .take()
            .filter(|&(id, visit, _)| id == focus && visit == revision);
        if app_woke
            && Some(focus) != self.sent
            && Some(focus) != self.root
            && previous.is_none_or(|(_, _, rechecked)| invalidated && !rechecked)
        {
            self.pending = Some((focus, revision, previous.is_some()));
            let valid = self.sent.filter(|&id| {
                let owner = if let Some((owner, index)) = projection.link_target(id) {
                    if index >= app.focus_stops(owner) {
                        return false;
                    }
                    owner
                } else {
                    smudge_core::tree::WidgetId::from_u64(id.0)
                };
                app.is_projected(owner)
                    && projection.contains(id)
                    && !update
                        .nodes
                        .iter()
                        .any(|(node_id, node)| *node_id == id && node.is_disabled())
            });
            if let Some(fallback) = valid.or(self.root) {
                update.focus = fallback;
            }
        }
        self.sent = Some(update.focus);
        update
    }
}
