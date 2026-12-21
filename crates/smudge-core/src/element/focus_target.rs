use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use crate::reactive::Owner;
use crate::reactive::runtime::Scope;
use crate::tree::WidgetId;

use super::{GestureOrder, Update, UpdateQueue};

/// A focus destination that follows an element across mounts.
///
/// Attach it with [`Element::focus_target`](super::Element::focus_target).
/// Use a separate target for each destination. A new mount of the same
/// target takes over from its previous mount.
///
/// ```
/// use smudge_core::element::FocusTarget;
/// use smudge_core::widget::panel;
///
/// let target = FocusTarget::default();
/// let destination = panel().focus_target(&target).focusable();
/// let jump = panel().on_press(move || target.request_focus(None));
/// let view = panel().child(destination).child(jump);
/// ```
#[derive(Clone, Default)]
pub struct FocusTarget(Rc<RefCell<Option<Mounted>>>);

struct Mounted {
    id: WidgetId,
    queue: Weak<RefCell<VecDeque<Update>>>,
    scope: Weak<Scope>,
}

/// Clears the keyboard focus on the next frame, so no node holds it and the
/// next key starts at the root.
///
/// Call it from any handler or effect of a running app. The clear is queued
/// like [`FocusTarget::request_focus`], and the latest of the two made before
/// a frame wins. The node that loses the focus blurs as it does when a click
/// lands outside it: a text field hides its caret and cancels an open
/// composition. While a focus trap is active the focus moves to the trap's
/// container instead, because the trap keeps the keyboard inside it, as Tab
/// does. Outside a running app this does nothing.
///
/// ```
/// use smudge_core::element::clear_focus;
/// use smudge_core::input::{Handled, Key};
/// use smudge_core::widget::panel;
///
/// let view = panel().on_key(|event| {
///     if event.pressed && event.key == Key::Escape {
///         clear_focus();
///         return Handled::Yes;
///     }
///     Handled::No
/// });
/// ```
pub fn clear_focus() {
    let Some((owner, queue)) = crate::reactive::runtime::app_service(|root| &root.update_queue)
    else {
        return;
    };
    let scope = Rc::clone(&owner.scope);
    drop(owner);
    let order = GestureOrder::now();
    scope.focus_moved.set(order.0);
    UpdateQueue(queue).push(Box::new(move |tree| tree.clear_focus(order)));
    wake(&scope);
}

pub(super) fn wake(scope: &Scope) {
    if !scope.quiet.get() {
        let wake = scope.wake.borrow().clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

impl FocusTarget {
    /// Requests focus on the next frame, after mounts and overlay changes.
    ///
    /// Tries the last focused node in the destination's subtree, then the
    /// destination or its first Tab stop. If none can take focus, tries
    /// `fallback` in the same app. Hidden and disabled nodes and nodes
    /// outside the active focus trap cannot take focus. An unattached target
    /// can only request focus through an attached fallback. When multiple
    /// requests are made before a frame, only the latest one is resolved.
    pub fn request_focus(&self, fallback: Option<&Self>) {
        let mounted_app = |target: &Self| {
            let mounted = target.0.borrow();
            let mounted = mounted.as_ref()?;
            Some((mounted.queue.upgrade()?, mounted.scope.upgrade()?))
        };
        let Some((queue, scope)) = mounted_app(self).or_else(|| fallback.and_then(mounted_app))
        else {
            return;
        };
        let order = GestureOrder::now();
        let (primary, fallback) = (self.clone(), fallback.cloned());
        UpdateQueue(queue).push(Box::new(move |tree| {
            tree.pending_focus_target = Some((primary, fallback, order));
        }));
        wake(&scope);
    }

    pub(crate) fn mount(&self, id: WidgetId, queue: &UpdateQueue, owner: &Owner) {
        *self.0.borrow_mut() = Some(Mounted {
            id,
            queue: Rc::downgrade(&queue.0),
            scope: Rc::downgrade(&owner.data().scope),
        });
        let target = self.clone();
        let queue_id = Rc::downgrade(&queue.0);
        Owner::on_cleanup(move || {
            let mut mounted = target.0.borrow_mut();
            if mounted
                .as_ref()
                .is_some_and(|mounted| mounted.id == id && mounted.queue.ptr_eq(&queue_id))
            {
                *mounted = None;
            }
        });
    }

    pub(crate) fn mounted(&self) -> Option<(WidgetId, Rc<Scope>)> {
        let mounted = self.0.borrow();
        let mounted = mounted.as_ref()?;
        Some((mounted.id, mounted.scope.upgrade()?))
    }
}
