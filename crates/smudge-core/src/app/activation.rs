//! What another start of the app hands to the one that runs.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
use {
    super::App,
    crate::reactive::runtime::{self, ContextGuard, OwnerData},
    crate::window::SharedBook,
    std::cell::RefCell,
    std::collections::VecDeque,
    std::rc::{Rc, Weak},
};

/// How many activations wait for a handler.
#[cfg(not(target_arch = "wasm32"))]
const MAX_WAITING: usize = 64;

/// One start of the app: the arguments and the place that it was started with.
///
/// [`on_activate`] receives it. Its fields come from another process of the same
/// person, so an app treats them like the arguments of its own start.
#[derive(Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Activation {
    /// The arguments, as the program handed them over.
    pub args: Vec<OsString>,
    /// The working directory, to which relative paths in `args` belong. It is
    /// missing where the program had none that can be read.
    pub cwd: Option<PathBuf>,
    /// What lets a window of the app come to the front, if the program that asked
    /// for the start gave it something. It is missing for the start of the running
    /// app itself, whose first window uses it already.
    pub token: Option<String>,
}

impl Activation {
    /// Creates an activation with `args` alone.
    ///
    /// ```
    /// use smudge_core::app::Activation;
    ///
    /// let mut activation = Activation::new(["notes.txt".into()]);
    /// activation.cwd = Some("/home/ada".into());
    /// ```
    pub fn new(args: impl IntoIterator<Item = OsString>) -> Activation {
        Activation {
            args: args.into_iter().collect(),
            ..Activation::default()
        }
    }
}

impl fmt::Debug for Activation {
    /// Leaves out what the arguments say and the token, which belong to the person.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Activation")
            .field("args", &self.args.len())
            .finish_non_exhaustive()
    }
}

/// Runs `handler` for each start of the app: the one of this process, and each
/// later one that was forwarded to it.
///
/// `single_instance` of the windowing layer forwards them. An app that does not
/// call it hears of none, also not of its own start.
///
/// An app has one handler, which is the last one that was set, and it lives as long
/// as the scope that set it. Up to 64 activations wait while there is none, and
/// the next handler gets them in their order before this returns. Each activation
/// is handed over once. On the web nothing starts an app twice, so `handler` never
/// runs there.
///
/// ```
/// use smudge_core::app::on_activate;
/// use smudge_core::reactive::{RwSignal, prelude::*};
///
/// let files = RwSignal::new(Vec::new());
/// on_activate(move |start| {
///     let folder = start.cwd.unwrap_or_default();
///     files.update(|files| files.extend(start.args.iter().map(|file| folder.join(file))));
/// });
/// ```
pub fn on_activate(handler: impl Fn(Activation) + 'static) {
    #[cfg(target_arch = "wasm32")]
    drop(handler);
    #[cfg(not(target_arch = "wasm32"))]
    if let Some((owner, book)) = runtime::app_service(|root| &root.window_book) {
        let shared = Rc::clone(&book.borrow().shared);
        shared.borrow_mut().activations.handler = Some(Handler {
            owner: Rc::downgrade(&owner),
            run: Rc::new(crate::hot::wrap1(handler)),
        });
        deliver(&shared);
    }
}

/// The activations of an app and what takes them.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct Activations {
    waiting: VecDeque<Activation>,
    handler: Option<Handler>,
}

/// The code of the app that takes the activations.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
struct Handler {
    owner: Weak<OwnerData>,
    run: Rc<dyn Fn(Activation)>,
}

/// Hands over what waits, as long as somebody takes it. No book is borrowed while
/// the handler runs.
#[cfg(not(target_arch = "wasm32"))]
fn deliver(shared: &RefCell<SharedBook>) {
    loop {
        let handler = shared.borrow().activations.handler.clone();
        let Some(handler) = handler else {
            return;
        };
        let Some(_scope) = ContextGuard::enter_live(&handler.owner) else {
            return;
        };
        let next = shared.borrow_mut().activations.waiting.pop_front();
        let Some(activation) = next else {
            return;
        };
        (handler.run)(activation);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl App {
    /// Hands `activation` to the handler of [`on_activate`], or keeps it until there
    /// is one. Returns `false` and drops it when 64 wait already.
    ///
    /// The windowing layer calls this outside a frame, on the thread of the app.
    pub fn activate(&mut self, activation: Activation) -> bool {
        let takes = self.shared.borrow().activations.waiting.len() < MAX_WAITING;
        if takes {
            let waiting = &mut self.shared.borrow_mut().activations.waiting;
            waiting.push_back(activation);
        }
        deliver(&self.shared);
        self.note_handled();
        takes
    }
}
