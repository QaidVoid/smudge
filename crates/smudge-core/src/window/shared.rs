//! What the surfaces of one app share, and opening one from anywhere in it.

use std::collections::VecDeque;
use std::rc::Weak;

use super::*;
use crate::widget_text::Translate;

/// Opens a window that shows what `build` returns, and returns a handle to
/// it.
///
/// The window belongs to the code that opens it. `build` runs under an owner
/// below the current one, so it sees the contexts of the opener, and the
/// window closes when that owner is cleaned up, for example because the
/// widget whose handler opened it is gone. Everything else the app has is
/// shared: signals, timers, stylesheets and the clipboard.
///
/// This never waits for the window system. `build` runs once the running
/// handler has returned, and [`WindowHandle::state`] tells when the window is
/// there. With no live application above the running code nothing opens and
/// the state is [`SurfaceState::Closed`]. Where the window system shows only
/// one window, as the web and Android do, or none with the role that the
/// attributes ask for, `build` never runs and the state is
/// [`SurfaceState::Failed`].
///
/// # Examples
///
/// ```
/// use smudge_core::geometry::Size;
/// use smudge_core::widget::panel;
/// use smudge_core::window::{self, SurfaceRole, ToplevelKind, WindowAttributes};
///
/// let ask = panel().on_press(|| {
///     let attributes = WindowAttributes::new()
///         .title("Delete the file?")
///         .size(Size::new(280.0, 120.0))
///         .role(SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true }));
///     window::open(attributes, || panel().on_press(window::close));
/// });
/// ```
pub fn open<E: IntoElement>(
    attributes: WindowAttributes,
    build: impl FnOnce() -> E + 'static,
) -> WindowHandle {
    let Some(((owner, _), book)) = Owner::app_scope().zip(running_book()) else {
        let nobody = Rc::new(RefCell::new(SharedBook::default()));
        let handle = WindowHandle::new(&nobody);
        handle.report(SurfaceState::Closed);
        return handle;
    };
    let book = book.borrow();
    let handle = WindowHandle::new(&book.shared);
    let missing = book.shared.borrow().lacks(&attributes);
    if let Some(missing) = missing {
        handle.report(SurfaceState::Failed(SurfaceError::Unsupported(missing)));
        book.shared.borrow_mut().forget(handle.id());
        return handle;
    }
    book.shared.borrow_mut().requests.push_back(OpenRequest {
        handle: handle.clone(),
        parent: book.id,
        attributes,
        owner: owner.surface(),
        build: Box::new(move || build().into_any()),
    });
    handle
}

/// A window that [`open`] opened, or the one that [`current_handle`] names.
///
/// The handle does not keep the window open, and dropping it does not close
/// the window. Clones name the same window.
#[derive(Clone)]
pub struct WindowHandle(Rc<Handle>);

struct Handle {
    id: SurfaceId,
    state: RwSignal<SurfaceState>,
    /// Keeps the state readable for as long as there is a handle.
    owner: Owner,
    shared: Weak<RefCell<SharedBook>>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.owner.cleanup();
    }
}

impl WindowHandle {
    /// Names a new surface.
    pub(crate) fn new(shared: &Rc<RefCell<SharedBook>>) -> WindowHandle {
        let handle = WindowHandle::named(SurfaceId::next(), shared);
        shared.borrow_mut().handles.push(handle.clone());
        handle
    }

    /// Creates the handle of the surface `id`.
    pub(crate) fn named(id: SurfaceId, shared: &Rc<RefCell<SharedBook>>) -> WindowHandle {
        let owner = Owner::root();
        WindowHandle(Rc::new(Handle {
            id,
            state: owner.with(|| RwSignal::new(SurfaceState::default())),
            owner,
            shared: Rc::downgrade(shared),
        }))
    }

    /// Returns the name of the window's surface, which
    /// [`App::surface_mut`](crate::App::surface_mut) takes.
    pub fn id(&self) -> SurfaceId {
        self.0.id
    }

    /// Reads where the window is in its life. A binding that reads this
    /// reruns when that changes.
    pub fn state(&self) -> SurfaceState {
        self.0.state.get()
    }

    /// Asks for the window to close, as its close button does.
    pub fn close(&self) {
        self.command(WindowCommand::Close);
    }

    /// Asks for the window to come to the front with the input focus. The window
    /// system decides.
    ///
    /// Many window systems keep a window from coming up that nobody asked for. So
    /// call this in the handler of the click or the key that asks for the window. In
    /// a timer or a task, the window may stay where it is, and some window systems
    /// mark it in their task bar instead.
    ///
    /// It has no effect while the window does not show. On Wayland, only an ordinary
    /// window of an app with [`Capability::Activate`](super::Capability::Activate)
    /// can ask.
    pub fn focus(&self) {
        self.command(WindowCommand::Focus);
    }

    /// Takes the window off the screen, or shows it again as it was, like
    /// [`set_visible`](super::set_visible) in the window's own code.
    ///
    /// A shell can keep a window this way that opens at once when it is asked for:
    ///
    /// ```
    /// use smudge_core::window::WindowHandle;
    ///
    /// fn toggle(notes: &WindowHandle, shows: bool) {
    ///     notes.set_visible(!shows);
    /// }
    /// ```
    pub fn set_visible(&self, visible: bool) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shared) = self.0.shared.upgrade()
            && !shared.borrow().has(Capability::Hide)
        {
            return shared.borrow_mut().warn_of(Capability::Hide);
        }
        self.command(WindowCommand::SetVisible(visible));
    }

    /// Queues `command` for the window while there is one.
    fn command(&self, command: WindowCommand) {
        if let Some(shared) = self.0.shared.upgrade() {
            let mut shared = shared.borrow_mut();
            if shared.handle(self.0.id).is_some() {
                shared.commands.push((self.0.id, command));
            }
        }
    }

    /// Sets the state, unless the window's life is over.
    pub(crate) fn report(&self, state: SurfaceState) {
        let now = self.0.state.read(|state| *state);
        if now != state && !now.is_over() {
            self.0.state.set(state);
        }
    }
}

impl std::fmt::Debug for WindowHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowHandle")
            .field("id", &self.0.id)
            .field("state", &self.0.state.read(|state| *state))
            .finish()
    }
}

/// What happened to the surfaces of an app, which
/// [`App::take_window_changes`](crate::App::take_window_changes) reports to
/// the windowing layer.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum WindowChange {
    /// A surface is there and needs a window.
    Open {
        /// The new surface.
        surface: SurfaceId,
        /// The surface whose code opened it.
        parent: SurfaceId,
        /// What the window opens with.
        attributes: Box<WindowAttributes>,
    },
    /// A surface is gone together with the code that opened it, so its
    /// window has to go too.
    Closed(SurfaceId),
}

/// A surface that waits to be built.
#[cfg_attr(
    target_arch = "wasm32",
    expect(dead_code, reason = "an app on the web opens no surface")
)]
pub(crate) struct OpenRequest {
    pub(crate) handle: WindowHandle,
    pub(crate) parent: SurfaceId,
    pub(crate) attributes: WindowAttributes,
    /// The root owner of the surface, below the code that opened it.
    pub(crate) owner: Owner,
    pub(crate) build: Box<dyn FnOnce() -> AnyElement>,
}

/// A tree that follows the bindings of the app.
struct Follower {
    window: Weak<RefCell<WindowBook>>,
    queue: WeakUpdateQueue,
    owner: Weak<runtime::OwnerData>,
}

/// What the surfaces of one app share.
#[derive(Default)]
pub(crate) struct SharedBook {
    /// What the window system can do.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) capabilities: Option<RwSignal<Vec<Capability>>>,
    /// What the window system lacked for a command of the app.
    #[cfg(not(target_arch = "wasm32"))]
    missed: Vec<Capability>,
    /// Where the windowing layer last said the app stands.
    pub(crate) activity: Option<RwSignal<Activity>>,
    /// The monitors.
    pub(crate) outputs: Option<RwSignal<Vec<Output>>>,
    /// How large the person wants text to be.
    pub(crate) text_scale: Option<RwSignal<TextScale>>,
    /// What the person chose in the system.
    pub(crate) locale: Option<RwSignal<Locale>>,
    /// The language that the app shows.
    pub(crate) language: Option<RwSignal<Option<String>>>,
    /// The languages that the app has texts in.
    pub(crate) languages: Vec<String>,
    /// The language that a binding of the app asks for.
    pub(crate) chosen: Option<String>,
    /// Whether the app itself set the writing direction, which wins over the
    /// one of its language.
    pub(crate) direction_app: bool,
    /// What translates the texts of the widgets.
    pub(crate) widget_texts: Option<Translate>,
    /// The commands queued since the windowing layer last took them.
    pub(crate) commands: Vec<(SurfaceId, WindowCommand)>,
    /// The surfaces that wait to be built.
    pub(crate) requests: VecDeque<OpenRequest>,
    /// What happened since the windowing layer last asked.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "an app on the web opens no surface")
    )]
    pub(crate) changes: Vec<WindowChange>,
    /// The handles of the surfaces that are not over.
    handles: Vec<WindowHandle>,
    /// The handle of the root, which lives as long as the app.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) root: Option<WindowHandle>,
    /// The trees of the app.
    followers: Vec<Follower>,
    /// The starts of the app that were forwarded to it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) activations: crate::app::Activations,
    /// The scheme the app last asked for, which a tree may not show yet.
    pub(crate) scheme: Option<Option<ColorScheme>>,
    /// The latest sheet of every binding, with its place among the app's
    /// sheets.
    sheets: Vec<(usize, Stylesheet)>,
}

impl SharedBook {
    /// Creates the book of an app with the owner `root`.
    pub(crate) fn new(root: &Owner) -> SharedBook {
        SharedBook {
            #[cfg(not(target_arch = "wasm32"))]
            capabilities: Some(
                root.with(|| RwSignal::new(vec![Capability::SeveralWindows, Capability::Toplevel])),
            ),
            outputs: Some(root.with(|| RwSignal::new(Vec::new()))),
            activity: Some(root.with(|| RwSignal::new(Activity::Active))),
            text_scale: Some(root.with(|| RwSignal::new(TextScale::default()))),
            locale: Some(root.with(|| RwSignal::new(Locale::default()))),
            language: Some(root.with(|| RwSignal::new(None))),
            ..SharedBook::default()
        }
    }

    /// Lets the bindings reach the tree behind `queue`.
    pub(crate) fn adopt(
        &mut self,
        window: &Rc<RefCell<WindowBook>>,
        queue: WeakUpdateQueue,
        root: &Owner,
    ) {
        self.followers
            .retain(|follower| follower.queue.strong_count() > 0);
        self.followers.push(Follower {
            window: Rc::downgrade(window),
            queue,
            owner: Rc::downgrade(root.data()),
        });
    }

    /// Returns the handle of `surface` while its life is not over.
    pub(crate) fn handle(&self, surface: SurfaceId) -> Option<WindowHandle> {
        let handles = self.handles.iter();
        #[cfg(not(target_arch = "wasm32"))]
        let handles = handles.chain(&self.root);
        let mut handles = handles;
        handles.find(|handle| handle.id() == surface).cloned()
    }

    /// Returns whether the window system has `capability`, without subscribing the
    /// running effect to it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has(&self, capability: Capability) -> bool {
        let known = self.capabilities.as_ref();
        known.is_some_and(|known| known.read(|known| known.contains(&capability)))
    }

    /// Warns that a command needs `capability`, which the window system lacks,
    /// unless the app was told already.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn warn_of(&mut self, capability: Capability) {
        if !self.missed.contains(&capability) {
            self.missed.push(capability);
            let lacks = SurfaceError::Unsupported(capability);
            crate::diagnostics::warn(&format!("{lacks}, so the command does nothing"));
        }
    }

    /// Returns what the window system lacks to open another surface with
    /// `attributes`, without subscribing the running effect to it.
    pub(crate) fn lacks(&self, attributes: &WindowAttributes) -> Option<Capability> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = attributes;
            Some(Capability::SeveralWindows)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let role = match attributes.role {
                SurfaceRole::Toplevel(_) => Capability::Toplevel,
                SurfaceRole::Popup(_) => Capability::Popup,
                SurfaceRole::Layer(_) => Capability::LayerShell,
            };
            let hide = (!attributes.visible).then_some(Capability::Hide);
            let mut needed = [Some(Capability::SeveralWindows), Some(role), hide]
                .into_iter()
                .flatten();
            needed.find(|wanted| !self.has(*wanted))
        }
    }

    /// Takes back what waits to be built or reported of `surface`, which is
    /// over.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn withdraw(&mut self, surface: SurfaceId) -> Option<OpenRequest> {
        self.changes.retain(
            |change| !matches!(change, WindowChange::Open { surface: id, .. } if *id == surface),
        );
        let mut requests = self.requests.iter();
        let at = requests.position(|request| request.handle.id() == surface)?;
        self.requests.remove(at)
    }

    /// Returns a surface whose life is not over.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn first_open(&self) -> Option<SurfaceId> {
        self.handles.first().map(WindowHandle::id)
    }

    /// Forgets the handle of a surface that is gone.
    pub(crate) fn forget(&mut self, surface: SurfaceId) {
        self.handles.retain(|handle| handle.id() != surface);
    }

    /// Hands a sheet a binding returned to every tree.
    pub(crate) fn bind_stylesheet(&mut self, slot: usize, sheet: Stylesheet) {
        self.sheets.retain(|(other, _)| *other != slot);
        self.sheets.push((slot, sheet.clone()));
        self.each_tree(|queue, _| {
            let sheet = sheet.clone();
            queue.push(Box::new(move |tree| {
                tree.replace_app_stylesheet(slot, sheet);
            }));
        });
    }

    /// Hands a scheme a binding returned to every tree.
    pub(crate) fn bind_scheme(&mut self, scheme: Option<ColorScheme>) {
        self.scheme = Some(scheme);
        self.each_tree(|queue, window| {
            let window = window.clone();
            queue.push(Box::new(move |tree| {
                if let Some(window) = window.upgrade() {
                    tree.scheme_override = scheme;
                    refresh_color_scheme(tree, &window);
                }
            }));
        });
    }

    /// Hands a language a binding returned to every tree.
    pub(crate) fn bind_language(&mut self, language: Option<String>) {
        self.chosen = language;
        self.each_tree(|queue, window| {
            let window = window.clone();
            queue.push(Box::new(move |tree| {
                if let Some(window) = window.upgrade() {
                    DeferredWakes::run(|writes| refresh_language(tree, &window, writes));
                }
            }));
        });
    }

    /// Queues an update for every tree and asks for the frame that applies
    /// it.
    ///
    /// The bindings live under the root surface, which comes first and which
    /// the write that ran them has woken already. A surface whose frame runs
    /// them applies the update in that frame.
    fn each_tree(&self, push: impl Fn(&UpdateQueue, &Weak<RefCell<WindowBook>>)) {
        for (place, follower) in self.followers.iter().enumerate() {
            if let Some(queue) = follower.queue.upgrade() {
                push(&UpdateQueue::from_shared(queue), &follower.window);
            }
            let Some(owner) = follower.owner.upgrade().filter(|_| place > 0) else {
                continue;
            };
            if !owner.scope.quiet.get() {
                Owner::wake_scope(&owner.scope);
            }
        }
    }

    /// Gives a new tree what the bindings returned last, which the tree it
    /// was made beside may not have applied yet.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn catch_up(
        &self,
        tree: &mut WidgetTree,
        from: &WindowBook,
        to: &RefCell<WindowBook>,
    ) {
        for (slot, sheet) in &self.sheets {
            tree.replace_app_stylesheet(*slot, sheet.clone());
        }
        if let Some(scheme) = self.scheme {
            tree.scheme_override = scheme;
        }
        DeferredWakes::run(|writes| {
            let to = to.borrow();
            writes.set(&to.direction, from.direction.read(|direction| *direction));
            writes.set(
                &to.reduced_motion,
                from.reduced_motion.read(|reduced| *reduced),
            );
            writes.set(&to.by_finger, from.by_finger.read(|finger| *finger));
        });
        refresh_color_scheme(tree, to);
    }
}
