//! Parts of the view that recover from a panic inside them.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use super::{AnyElement, Binding, Element, IntoElement, Slot, mount_under_slot, unmount_child};
use crate::reactive::runtime::{self, OwnerData};
use crate::reactive::{RenderEffect, RwSignal, prelude::*, provide_context};

/// Mounts what `view` returns, and replaces it with what `fallback` returns
/// once something inside it panics, while the rest of the app runs on.
///
/// The boundary catches a panic of `view` itself and of the bindings,
/// effects, event handlers, timers, channel handlers and
/// [tasks](crate::task) that belong to the elements inside it. The next
/// frame removes the view with everything it owns and mounts the fallback,
/// whose [`Reset`] builds the view again. An event whose handler panicked
/// counts as not handled.
///
/// A panic inside `fallback` goes to the boundary around this one. A panic
/// outside every boundary leaves the app as it does without any. So does one
/// while a widget measures or paints itself, because that is no code of one
/// view.
///
/// Signals that the view shares with the rest of the app keep what the code
/// wrote before it panicked. The panic hook still runs, so the standard
/// library prints the message and the place to the error output.
///
/// The boundary only helps where a panic unwinds. In a program built with
/// `panic = "abort"`, and on the web, a panic still ends the program.
///
/// # Examples
///
/// ```
/// use smudge_core::element::{Reset, catch_error};
/// use smudge_core::widget::panel;
///
/// let view = catch_error(
///     || panel().on_press(|| panic!("no such row")),
///     |failure, reset: Reset| {
///         let message = failure.message().unwrap_or("unknown").to_owned();
///         panel()
///             .accessible_label(format!("This part failed: {message}"))
///             .on_press(move || reset.reset())
///     },
/// );
/// ```
#[cfg_attr(feature = "devtools", track_caller)]
pub fn catch_error<A: IntoElement, B: IntoElement>(
    view: impl Fn() -> A + 'static,
    fallback: impl Fn(&PanicInfo, Reset) -> B + 'static,
) -> Element<Slot> {
    let view = crate::hot::wrap(view);
    let mount: Rc<Mount> = Rc::new(move |boundary| {
        let failure = boundary.failure.borrow().clone();
        match failure {
            Some(failure) => fallback(&failure, Reset(Rc::clone(boundary))).into_any(),
            None => {
                provide_context(Rc::clone(boundary));
                view().into_any()
            }
        }
    });
    let mut element = Element::new(Slot);
    element.bindings.push(Binding {
        key: None,
        install: Box::new(move |id, queue| {
            let queue = queue.clone();
            let mounted = Rc::new(RefCell::new(None));
            let boundary = Rc::new(Boundary {
                failure: RefCell::new(None),
                changed: RwSignal::new(()),
            });
            RenderEffect::new_unwrapped(move || {
                boundary.changed.with(|()| ());
                let (mounted, mount) = (Rc::clone(&mounted), Rc::clone(&mount));
                let boundary = Rc::clone(&boundary);
                queue.push_mount(id, move |tree, queue| {
                    if let Some((child, owner)) = mounted.take() {
                        let removed = runtime::attempt(|| unmount_child(child, &owner, tree));
                        runtime::discard_failure(removed);
                    }
                    let healthy = boundary.failure.borrow().is_none();
                    let mut show = || {
                        let shown = mount_under_slot(id, tree, queue, None, || mount(&boundary));
                        mounted.replace(shown);
                    };
                    if !healthy {
                        return show();
                    }
                    if let Err(payload) = runtime::attempt(&mut show) {
                        for child in tree.children(id).unwrap_or_default().to_vec() {
                            tree.remove(child);
                        }
                        boundary.failure.replace(Some(PanicInfo::new(payload)));
                        let shown = mount_under_slot(id, tree, queue, None, || mount(&boundary));
                        mounted.replace(shown);
                    }
                });
            })
        }),
    });
    element
}

/// What a panic that [`catch_error`] caught left behind.
#[derive(Clone, Debug)]
pub struct PanicInfo {
    message: Option<Rc<str>>,
}

impl PanicInfo {
    fn new(payload: Box<dyn Any + Send>) -> PanicInfo {
        let text = payload
            .downcast_ref::<&'static str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        let message = text.map(Rc::from);
        runtime::discard_failure(Err(payload));
        PanicInfo { message }
    }

    /// Returns the message of the panic, or `None` for one that carried a
    /// value other than text.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }
}

/// Builds the view of a [`catch_error`] again. Clones do the same.
#[derive(Clone)]
pub struct Reset(Rc<Boundary>);

impl Reset {
    /// Replaces the fallback with a new build of the view, with the next
    /// frame. Does nothing while the view has not failed.
    pub fn reset(&self) {
        let failure = self.0.failure.take();
        if failure.is_some() {
            self.0.changed.set(());
        }
    }
}

/// Builds the view of a boundary, or the fallback once that failed.
type Mount = dyn Fn(&Rc<Boundary>) -> AnyElement;

/// The state of a boundary, which the owner of its view holds as a context.
struct Boundary {
    /// The first panic since the view was built.
    failure: RefCell<Option<PanicInfo>>,
    /// Written to swap the view and the fallback.
    changed: RwSignal<()>,
}

/// Reports a panic of code under `owner` to the closest boundary around it,
/// or resumes it when there is none.
#[cold]
pub(crate) fn report(owner: Option<Rc<OwnerData>>, payload: Box<dyn Any + Send>) {
    let mut next = owner;
    while let Some(owner) = next {
        if let Some(boundary) = crate::reactive::clone_local_context::<Rc<Boundary>>(&owner) {
            let failure = PanicInfo::new(payload);
            let first = boundary.failure.borrow().is_none();
            if first {
                boundary.failure.replace(Some(failure));
                boundary.changed.set(());
            }
            return;
        }
        next = owner.parent.as_ref().and_then(std::rc::Weak::upgrade);
    }
    std::panic::resume_unwind(payload);
}
