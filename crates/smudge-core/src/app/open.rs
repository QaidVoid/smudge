//! Opening and closing the surfaces of an app.

use std::rc::Rc;

use super::surfaces::{Slot, Surface, SurfaceOwner};
use super::{App, AppConfig};
use crate::element::{AnyElement, IntoElement};
use crate::geometry::{Point, Size};
use crate::input::GesturePhase;
use crate::reactive::{DeferredWakes, Owner, prelude::*};
use crate::window::{
    Capability, SurfaceError, SurfaceId, SurfaceRole, SurfaceState, ToplevelKind, WindowAttributes,
    WindowChange, WindowHandle, WindowState,
};

impl App {
    /// Opens a surface that shows what `build` returns, under the app's root
    /// owner, so it stays open until something closes it.
    ///
    /// Code inside the app opens a surface with
    /// [`window::open`](crate::window::open) instead.
    /// This is for code that holds the app, such as the configure step of a
    /// run or a host that draws the surfaces itself. The surface can take
    /// frames and events at once. The windowing layer opens a window for it
    /// when it next takes [`App::take_window_changes`].
    ///
    /// Where the window system cannot show the surface, `build` never runs and
    /// the handle fails like that of [`window::open`](crate::window::open).
    ///
    /// # Panics
    ///
    /// Panics when `build` panics.
    pub fn open_surface<E: IntoElement>(
        &mut self,
        attributes: WindowAttributes,
        build: impl FnOnce() -> E,
    ) -> WindowHandle {
        let handle = WindowHandle::new(&self.shared);
        let missing = self.shared.borrow().lacks(&attributes);
        if let Some(missing) = missing {
            let missing = SurfaceError::Unsupported(missing);
            self.set_surface_state(handle.id(), SurfaceState::Failed(missing));
            return handle;
        }
        let owner = self.root.surface();
        self.mount_surface(handle.id(), self.surface.id, owner, attributes, build);
        handle
    }

    /// Puts `frame` around the content of every ordinary window that opens from
    /// now on and wants decorations. The windowing layer calls this where the
    /// window system draws none.
    ///
    /// `first` says whether the first window is such a window. It has the frame
    /// when this is called in the setup of [`App::prepared`].
    #[doc(hidden)]
    pub fn set_client_frame(&mut self, frame: Rc<dyn Fn(AnyElement) -> AnyElement>, first: bool) {
        self.client_frame = Some(frame);
        self.frames_first = first;
    }

    /// Puts `frame` around the content of the surface, or takes the one there is
    /// away with `None`, and returns whether that changes what the surface shows.
    /// The content stays mounted and keeps its state. The surface keeps its size,
    /// so the frame takes its room from the content.
    ///
    /// The windowing layer calls this when the window system says who draws the
    /// frame of a window. While there is a frame, another one changes nothing.
    #[doc(hidden)]
    pub fn set_window_frame(
        &mut self,
        frame: Option<Rc<dyn Fn(AnyElement) -> AnyElement>>,
    ) -> bool {
        let changes = frame.is_some() != self.surface.frame.is_some();
        if changes {
            self.surface.frame = frame;
            self.surface.show_frame();
        }
        changes
    }

    /// Adds the surface `id`, which shares the services and the look of the
    /// others.
    fn mount_surface<E: IntoElement>(
        &mut self,
        id: SurfaceId,
        parent: SurfaceId,
        owner: Owner,
        mut attributes: WindowAttributes,
        build: impl FnOnce() -> E,
    ) {
        if let SurfaceRole::Popup(place) = &mut attributes.role {
            let window = self.surface.window.borrow();
            place.direction = place
                .direction
                .or(Some(window.direction.read(|direction| *direction)));
        }
        let (from, to) = (self.root.data(), owner.data());
        to.timer_book.replace(from.timer_book.borrow().clone());
        to.channel_book.replace(from.channel_book.borrow().clone());
        to.clipboard.replace(from.clipboard.borrow().clone());
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        to.hot_patch_book
            .replace(from.hot_patch_book.borrow().clone());
        let shows_through = self.shared.borrow().has(Capability::Transparency);
        let config = AppConfig {
            viewport: attributes.size,
            scale: self.scale_of(parent),
            clear_color: attributes.clears_with(shows_through),
            ..self.surface.config
        };
        let tree = self.surface.tree.beside();
        let owner = SurfaceOwner(owner);
        let mut surface = Surface::new(id, owner, tree, config, self.now(), &self.shared);
        self.shared.borrow().catch_up(
            &mut surface.tree,
            &self.surface.window.borrow(),
            &surface.window,
        );
        crate::window::show_title(&surface.window, attributes.title.clone());
        crate::window::report_role(&surface.window, &attributes.role);
        let mut state = WindowState::default().with_resizable(attributes.resizable);
        if let SurfaceRole::Toplevel(_) = attributes.role {
            let least = attributes.min_size.unwrap_or_default();
            let most = attributes
                .max_size
                .unwrap_or(Size::new(f32::INFINITY, f32::INFINITY));
            state = state
                .with_size(Size::new(
                    attributes.size.width.max(least.width).min(most.width),
                    attributes.size.height.max(least.height).min(most.height),
                ))
                .with_maximized(attributes.maximized)
                .with_fullscreen(attributes.fullscreen);
        }
        crate::window::set_state(&surface.window, state);
        if let SurfaceRole::Popup(place) = attributes.role {
            surface.place = Some(place);
        }
        let frame = self.client_frame.clone().filter(|_| {
            matches!(attributes.role, SurfaceRole::Toplevel(_)) && attributes.decorations
        });
        match frame {
            Some(frame) => surface.mount(|| frame(build().into_any())),
            None => surface.mount(build),
        }
        if attributes.role == SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true })
            && let Some(mut parent) = self.surface_mut(parent)
        {
            parent.let_go();
            surface.blocks = Some(parent.id());
        }
        self.add_surface(surface, parent, attributes);
    }

    /// Adds `surface` and tells the windowing layer to open a window for it.
    pub(super) fn add_surface(
        &mut self,
        surface: Surface,
        parent: SurfaceId,
        attributes: WindowAttributes,
    ) {
        let id = surface.id;
        let slot = Slot {
            id,
            surface: Box::new(surface),
        };
        if let Err(at) = self.slot(id) {
            self.others.insert(at, slot);
        }
        self.shared.borrow_mut().changes.push(WindowChange::Open {
            surface: id,
            parent,
            attributes: Box::new(attributes),
        });
    }

    /// Returns the scale of the surface `id`, or that of the first one when it
    /// is gone.
    pub(super) fn scale_of(&self, id: SurfaceId) -> f32 {
        let other = self.place(id).filter(|_| id != self.surface.id);
        let surface = other.map_or(&self.surface, |at| &self.others[at].surface);
        surface.config.scale
    }

    /// Ends every hold the user has on the surface, whose end it may never
    /// hear of.
    fn let_go(&mut self) {
        DeferredWakes::run(|_| {
            let tree = &mut self.surface.tree;
            tree.ime_preedit("", None);
            tree.release_pointer_lock();
            tree.release_press();
            tree.pointer_left();
            tree.file_hover_cancel();
            tree.touchpad_gesture(GesturePhase::Cancelled, 1.0, Point::default());
        });
    }

    /// Reports what the window system can do, which
    /// [`window::supports`](crate::window::supports) reads.
    ///
    /// The windowing layer calls this in the setup it gives
    /// [`App::prepared`], so the first build knows it already. An app
    /// it never told anything, such as one in a headless test, can open
    /// ordinary windows and has no other capability. From then on
    /// [`window::open`](crate::window::open) fails without
    /// [`Capability::SeveralWindows`] among `capabilities`, or without the one
    /// that the role of the new window needs.
    ///
    /// When [`Capability::Popup`] goes, the overlays that show in surfaces of
    /// their own go back into their windows with the next frame.
    pub fn set_capabilities(&mut self, capabilities: impl IntoIterator<Item = Capability>) {
        let signal = self.shared.borrow().capabilities.clone();
        let capabilities: Vec<_> = capabilities.into_iter().collect();
        if let Some(known) = signal
            && known.read(|known| *known != capabilities)
        {
            #[cfg(not(target_arch = "wasm32"))]
            if !capabilities.contains(&Capability::Popup) {
                self.return_pictures();
            }
            known.set(capabilities);
        }
    }

    /// Returns whether the app asked for something about its windows that the
    /// windowing layer has not taken yet, which is a command or a new window.
    ///
    /// A windowing layer that sleeps until something happens asks this first,
    /// because code outside the app can hold a [`WindowHandle`] and close its
    /// window at any time.
    pub fn has_window_requests(&self) -> bool {
        let shared = self.shared.borrow();
        !shared.commands.is_empty()
            || !shared.requests.is_empty()
            || !shared.changes.is_empty()
            || self.pictures_changed()
    }

    /// Takes what happened to the app's surfaces since the last call: those
    /// that opened and need a window, and those that closed by themselves
    /// because the code that opened them is gone.
    ///
    /// Mounts what [`window::open`](crate::window::open) asked for, so the
    /// surfaces it names can take frames and events. The windowing layer calls
    /// this after it hands events over and after a frame, and answers with
    /// [`App::set_surface_state`].
    ///
    /// # Panics
    ///
    /// Panics when the build of a new surface panics.
    pub fn take_window_changes(&mut self) -> Vec<WindowChange> {
        self.drop_abandoned();
        loop {
            let request = self.shared.borrow_mut().requests.pop_front();
            let Some(request) = request else {
                break;
            };
            let id = request.handle.id();
            if request.owner.data().cleaned.get() {
                self.set_surface_state(id, SurfaceState::Closed);
                continue;
            }
            self.mount_surface(
                id,
                request.parent,
                request.owner,
                request.attributes,
                request.build,
            );
        }
        self.follow_pictures();
        std::mem::take(&mut self.shared.borrow_mut().changes)
    }

    /// Reports what became of the window of `surface`, which
    /// [`WindowHandle::state`] reads.
    ///
    /// A surface that failed or closed goes away with everything its build
    /// created, whose cleanup runs before this returns. A press and a finger
    /// on it are cancelled first, so no release is reported. One that still
    /// waits to be built never is, and no [`WindowChange::Open`] reports one
    /// that nobody has heard of. While a surface is lent, the state changes at
    /// once and the rest waits for the end of the loan. The root surface is
    /// the exception: it keeps its tree, so its window can be shown again.
    pub fn set_surface_state(&mut self, surface: SurfaceId, state: SurfaceState) {
        if state.is_over() {
            self.end_pictures(surface, &state);
        }
        let ends = state.is_over() && surface != self.root_id;
        let handle = self.shared.borrow().handle(surface);
        let mut request = None;
        if ends {
            request = self.shared.borrow_mut().withdraw(surface);
            self.any_closed = true;
            if self.surface.id == surface {
                self.surface.closed = true;
            } else if let Some(at) = self.place(surface) {
                self.others[at].surface.closed = true;
            }
            self.drop_closed();
        }
        drop(request);
        if let Some(handle) = handle {
            handle.report(state);
        }
        if ends {
            self.shared.borrow_mut().forget(surface);
        }
    }

    /// Ends every surface but the root in `state`, which says that its window
    /// closed or failed. The windowing layer does this when the run ends or
    /// the window system is gone.
    pub fn end_surfaces(&mut self, state: SurfaceState) {
        loop {
            let open = self.shared.borrow().first_open();
            let Some(surface) = open else {
                return;
            };
            self.set_surface_state(surface, state);
        }
    }

    /// Drops the surfaces that closed, unless one is lent.
    pub(super) fn drop_closed(&mut self) {
        if !self.any_closed || self.surface.id != self.root_id {
            return;
        }
        self.any_closed = false;
        while let Some(at) = self.others.iter().position(|slot| slot.surface.closed) {
            let mut gone = self.others.remove(at).surface;
            if !gone.is_abandoned() {
                gone.tree.release_press();
            }
        }
    }

    /// Drops the surfaces whose opener was cleaned up, unless one is lent.
    fn drop_abandoned(&mut self) {
        if self.surface.id != self.root_id {
            return;
        }
        let abandoned = |slot: &Slot| slot.surface.is_abandoned();
        while let Some(at) = self.others.iter().position(abandoned) {
            let id = self.others[at].id;
            self.set_surface_state(id, SurfaceState::Closed);
            self.shared
                .borrow_mut()
                .changes
                .push(WindowChange::Closed(id));
        }
    }
}
