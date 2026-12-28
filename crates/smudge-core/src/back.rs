//! The handlers of the system's back action, and which one it reaches.

use crate::sort::sort_by_key;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::reactive::runtime::{self, ContextGuard, OwnerData};
use crate::reactive::{Owner, RwSignal, prelude::*};
use crate::tree::{WidgetId, WidgetTree};
use crate::window::WindowBook;

/// One handler of the back action.
pub(crate) struct Handler {
    /// Names it for as long as it lives.
    id: u64,
    /// When it was added, or came back with what faded out around it, in the
    /// count that also orders the overlays.
    added: u64,
    /// The node it belongs to, which has to show for the handler to count.
    node: Option<WidgetId>,
    /// The scope that added it and that it runs in.
    owner: Weak<OwnerData>,
    run: Rc<RefCell<dyn FnMut()>>,
}

/// What the back action reaches.
enum Taker {
    /// An open popup or dialog, which it closes.
    Overlay(RwSignal<bool>),
    /// A handler, which runs in the scope that added it.
    Handler(Weak<OwnerData>, Rc<RefCell<dyn FnMut()>>),
}

/// Adds `handler` for as long as the current scope lives. With no scope or no
/// app above it, `handler` is dropped.
pub(crate) fn add(node: Option<WidgetId>, handler: impl FnMut() + 'static) {
    let (Some(book), Some(owner)) = (crate::window::running_book(), runtime::current_owner())
    else {
        return;
    };
    let id = runtime::next_gesture();
    book.borrow_mut().back.push(Handler {
        id,
        added: id,
        node,
        owner: Rc::downgrade(&owner),
        run: Rc::new(RefCell::new(handler)),
    });
    let book = Rc::downgrade(&book);
    Owner::on_cleanup(move || {
        let removed = book.upgrade().and_then(|book| {
            let back = &mut book.borrow_mut().back;
            let at = back.iter().position(|handler| handler.id == id)?;
            Some(back.remove(at))
        });
        drop(removed);
    });
}

/// Counts the overlays that are `top` or opened inside it, and the handlers
/// added below its `owner`, as opened and added now, in the order they had.
pub(crate) fn renew(tree: &mut WidgetTree, top: WidgetId, owner: &Owner) {
    let within = Rc::downgrade(owner.data());
    let book = owner.with(crate::window::running_book);
    let mut book = book.as_ref().map(|book| book.borrow_mut());
    let mut opened = tree.opened_within(top);
    let mut added: Vec<&mut u64> = book
        .iter_mut()
        .flat_map(|book| &mut book.back)
        .filter(|handler| is_within(&handler.owner, &within))
        .map(|handler| &mut handler.added)
        .collect();
    added.append(&mut opened);
    sort_by_key(&mut added, |number| **number);
    for number in added {
        *number = runtime::next_gesture();
    }
    if let Some(book) = &mut book {
        sort_by_key(&mut book.back, |handler| handler.added);
    }
}

/// Whether `owner` is `ancestor` or lies below it.
fn is_within(owner: &Weak<OwnerData>, ancestor: &Weak<OwnerData>) -> bool {
    let mut next = Some(owner.clone());
    while let Some(owner) = next {
        if owner.ptr_eq(ancestor) {
            return true;
        }
        next = owner.upgrade().and_then(|owner| owner.parent.clone());
    }
    false
}

/// Returns what was opened or added last among the open popups and dialogs and
/// the handlers whose nodes show.
fn taker(book: &RefCell<WindowBook>, tree: &WidgetTree) -> Option<Taker> {
    let book = book.borrow();
    let handler = book
        .back
        .iter()
        .rev()
        .find(|handler| handler.node.is_none_or(|node| tree.shown(node)));
    let overlay = tree.open_overlay_for_back();
    match (overlay, handler) {
        (Some((opened, open)), handler) if handler.is_none_or(|handler| handler.added < opened) => {
            Some(Taker::Overlay(open))
        }
        (_, Some(handler)) => Some(Taker::Handler(
            handler.owner.clone(),
            Rc::clone(&handler.run),
        )),
        (_, None) => None,
    }
}

/// Whether the back action would reach anything in the app.
pub(crate) fn taken(book: &RefCell<WindowBook>, tree: &WidgetTree) -> bool {
    taker(book, tree).is_some()
}

/// Hands the back action to what was opened or added last, and returns whether
/// anything took it.
pub(crate) fn go(book: &RefCell<WindowBook>, tree: &WidgetTree) -> bool {
    match taker(book, tree) {
        Some(Taker::Overlay(open)) => open.set(false),
        Some(Taker::Handler(owner, run)) => {
            if let Some(_scope) = ContextGuard::enter_live(&owner)
                && let Ok(mut run) = run.try_borrow_mut()
            {
                run();
            }
        }
        None => return false,
    }
    true
}
