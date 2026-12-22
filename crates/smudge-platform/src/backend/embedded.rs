//! The window of a surface that a host program draws.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::image::Image;
use smudge_core::window::{Capability, Cursor, SurfaceId, WindowAttributes, WindowCommand};

use super::SurfaceRequest;
use crate::embed::HostRequest;

/// What the surfaces of an embedded app tell their host.
pub(crate) struct Host {
    /// What the host can do.
    pub(super) capabilities: Vec<Capability>,
    /// What the host has not taken yet, oldest first.
    pub(crate) requests: RefCell<Vec<HostRequest>>,
    /// The surface with the host's keyboard focus.
    pub(crate) focused: Cell<Option<SurfaceId>>,
    /// The surface the host itself ends now, which it need not be told.
    pub(crate) ending: Cell<Option<SurfaceId>>,
}

impl Host {
    /// Creates a host that can do what `capabilities` name.
    pub(crate) fn new(capabilities: Vec<Capability>) -> Host {
        Host {
            capabilities,
            requests: RefCell::default(),
            focused: Cell::default(),
            ending: Cell::default(),
        }
    }

    /// Leaves `request` for the host.
    pub(crate) fn push(&self, request: HostRequest) {
        self.requests.borrow_mut().push(request);
    }

    /// Withdraws the request to open `surface`, and returns whether the host
    /// had not taken it yet.
    pub(crate) fn answered(&self, surface: SurfaceId) -> bool {
        let mut requests = self.requests.borrow_mut();
        let before = requests.len();
        requests.retain(|request| {
            !matches!(*request, HostRequest::OpenSurface { surface: open, .. } if open == surface)
        });
        requests.len() < before
    }

    /// Tells the host that `surface` is gone, unless it never heard of it or
    /// ended it.
    pub(crate) fn end(&self, surface: SurfaceId) {
        let unheard = self.answered(surface);
        self.requests.borrow_mut().retain(|request| match *request {
            HostRequest::Window(of, ref command) => {
                of != surface || *command == WindowCommand::Quit
            }
            HostRequest::Title(of, _) | HostRequest::Icon(of, _) | HostRequest::Cursor(of, _) => {
                of != surface
            }
            _ => true,
        });
        if self.focused.get() == Some(surface) {
            self.focused.set(None);
        }
        if !unheard && self.ending.get() != Some(surface) {
            self.push(HostRequest::CloseSurface(surface));
        }
    }
}

/// A window that exists only as what the host was told of it.
pub(crate) struct EmbeddedWindow {
    pub(crate) host: Rc<Host>,
    /// The surface the window shows, or `None` while the app is created.
    pub(crate) surface: Option<SurfaceId>,
    /// Whether the surface wants a frame that has not run yet.
    pub(crate) wanted: Rc<Cell<bool>>,
    /// Whether the host shows the surface, so its frames are worth waking for.
    pub(crate) visible: bool,
    /// Whether the surface has a size without pixels, so it cannot have the
    /// focus.
    pub(crate) is_empty: bool,
    title: String,
    icon: Option<Image>,
    /// The shape of the cursor while it shows.
    cursor: Cursor,
    cursor_visible: bool,
}

impl EmbeddedWindow {
    /// Creates the window of `surface`, whose `attributes` the host knows.
    pub(crate) fn new(
        host: Rc<Host>,
        surface: Option<SurfaceId>,
        attributes: &WindowAttributes,
    ) -> EmbeddedWindow {
        EmbeddedWindow {
            host,
            surface,
            wanted: Rc::default(),
            visible: true,
            is_empty: false,
            title: attributes.title.clone(),
            icon: attributes.icon.clone(),
            cursor: Cursor::Default,
            cursor_visible: true,
        }
    }

    /// Names the first surface of the app and asks the host to open it, before
    /// anything else that the app asks for.
    pub(crate) fn open_first(&mut self, surface: SurfaceId, attributes: &WindowAttributes) {
        self.surface = Some(surface);
        self.host.push(HostRequest::OpenSurface {
            surface,
            parent: None,
            attributes: Box::new(attributes.clone()),
        });
    }

    /// Hands `request` to the host, and returns whether it has taken effect.
    ///
    /// A move or a resize has not, because the host may ignore it. The press
    /// behind it goes on until the host cancels it.
    pub(super) fn request(&mut self, request: &SurfaceRequest<'_>) -> bool {
        let Some(surface) = self.surface else {
            return false;
        };
        match *request {
            SurfaceRequest::Title(title) => {
                if self.title != title {
                    title.clone_into(&mut self.title);
                    self.host
                        .push(HostRequest::Title(surface, title.to_owned()));
                }
            }
            SurfaceRequest::Icon(icon) => {
                if self.icon.as_ref() != icon {
                    self.icon = icon.cloned();
                    self.host.push(HostRequest::Icon(surface, icon.cloned()));
                }
            }
            SurfaceRequest::Command(ref command) => {
                self.host
                    .push(HostRequest::Window(surface, command.clone()));
                return !matches!(command, WindowCommand::Move | WindowCommand::Resize(_));
            }
            SurfaceRequest::Cursor(cursor) => {
                self.cursor = cursor;
                if self.cursor_visible {
                    self.host.push(HostRequest::Cursor(surface, cursor));
                }
            }
            SurfaceRequest::CursorVisible(visible) => {
                self.cursor_visible = visible;
                let cursor = if visible { self.cursor } else { Cursor::Hidden };
                self.host.push(HostRequest::Cursor(surface, cursor));
            }
            _ => return false,
        }
        true
    }

    pub(super) fn focused(&self) -> bool {
        !self.is_empty && self.surface.is_some() && self.host.focused.get() == self.surface
    }

    pub(super) fn redraw_handle(&self) -> Rc<dyn Fn()> {
        let wanted = Rc::clone(&self.wanted);
        Rc::new(move || wanted.set(true))
    }
}
