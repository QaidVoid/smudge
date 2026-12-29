//! The window of a surface that a host program draws.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use smudge_core::app::DragOut;
use smudge_core::image::Image;
use smudge_core::window::{
    Capability, Cursor, SurfaceId, WindowAttributes, WindowCommand, WindowState,
};

use super::{SurfaceInfo, SurfaceRequest};
use crate::drag_out::DragIcon;
use crate::embed::{HostDrag, HostDragIcon, HostRequest, HostTextInput};

/// What the surfaces of an embedded app tell their host.
pub(crate) struct Host {
    /// What the host can do.
    pub(crate) capabilities: Vec<Capability>,
    /// What the host has not taken yet, oldest first.
    pub(crate) requests: RefCell<Vec<HostRequest>>,
    /// The surface with the host's keyboard focus.
    pub(crate) focused: Cell<Option<SurfaceId>>,
    /// The surface the host itself ends now, which it need not be told.
    pub(crate) ending: Cell<Option<SurfaceId>>,
    /// The state of every open window, as the host said last.
    pub(crate) states: RefCell<HashMap<SurfaceId, WindowState>>,
    /// The open surfaces that the host opened, which only it closes.
    pub(crate) own: RefCell<HashSet<SurfaceId>>,
    /// The surfaces whose wanted size the host knows.
    pub(crate) measured: RefCell<Vec<SurfaceId>>,
    /// The field that the host knows of, or hears of with a request that
    /// waits.
    pub(crate) field: RefCell<Option<HostTextInput>>,
}

impl Host {
    /// Creates a host that can do what `capabilities` name.
    pub(crate) fn new(capabilities: Vec<Capability>) -> Host {
        Host {
            capabilities,
            requests: RefCell::default(),
            focused: Cell::default(),
            ending: Cell::default(),
            states: RefCell::default(),
            own: RefCell::default(),
            measured: RefCell::default(),
            field: RefCell::default(),
        }
    }

    /// Leaves `request` for the host.
    pub(crate) fn push(&self, request: HostRequest) {
        self.requests.borrow_mut().push(request);
    }

    /// Lets the window of `surface` start as its `attributes` ask, unless the
    /// host reported a state already.
    pub(crate) fn asked(&self, surface: SurfaceId, attributes: &WindowAttributes) {
        let state = WindowState::default().with_resizable(attributes.resizable);
        self.states.borrow_mut().entry(surface).or_insert(state);
    }

    /// Returns the state of the window of `surface`.
    pub(crate) fn state(&self, surface: SurfaceId) -> WindowState {
        let states = self.states.borrow();
        states.get(&surface).copied().unwrap_or_default()
    }

    /// Describes `surface` at `size` physical pixels and `scale`.
    pub(crate) fn info(&self, surface: SurfaceId, size: (u32, u32), scale: f32) -> SurfaceInfo {
        let mut info = SurfaceInfo::new(size, scale);
        info.geometry = self.state(surface).with_size(info.geometry.size);
        info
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

    /// Notes that the host knows the size that `surface` wants, and withdraws
    /// the news that it has another one.
    pub(crate) fn measured(&self, surface: SurfaceId) {
        let mut measured = self.measured.borrow_mut();
        if !measured.contains(&surface) {
            measured.push(surface);
        }
        let mut requests = self.requests.borrow_mut();
        requests
            .retain(|request| !matches!(*request, HostRequest::WantedSize(of) if of == surface));
    }

    /// Tells the host which field takes text `now`, unless it knows that. Only
    /// the newest state of a field waits.
    pub(crate) fn tell_field(&self, mut now: Option<HostTextInput>) {
        let mut requests = self.requests.borrow_mut();
        let stays = |one: &HostTextInput, other: &Option<HostTextInput>| {
            let other = other.as_ref();
            other.is_some_and(|other| one.key.stay == other.key.stay)
        };
        let waits = requests.iter().find_map(|request| match request {
            HostRequest::TextInput(_, Some(field)) => Some(field),
            _ => None,
        });
        if let Some(waits) = waits.filter(|waits| stays(waits, &now))
            && let Some(now) = &mut now
        {
            now.by_input_method &= waits.by_input_method;
        }
        let before = self.field.replace(now.clone());
        if before == now {
            return;
        }
        requests.retain(|request| !matches!(*request, HostRequest::TextInput(_, Some(_))));
        if let Some(before) = before.filter(|before| !stays(before, &now)) {
            let ended = before.key.editor.surface;
            let waits = |request: &HostRequest| matches!(*request, HostRequest::TextInput(surface, None) if surface == ended);
            if !requests.iter().any(waits) {
                requests.push(HostRequest::TextInput(ended, None));
            }
        }
        if let Some(now) = now {
            let surface = now.key.editor.surface;
            requests.push(HostRequest::TextInput(surface, Some(now)));
        }
    }

    /// Tells the host that `surface` is gone, unless it never heard of it or
    /// ended it.
    pub(crate) fn end(&self, surface: SurfaceId) {
        let unheard = self.answered(surface);
        self.states.borrow_mut().remove(&surface);
        self.own.borrow_mut().remove(&surface);
        self.measured.borrow_mut().retain(|of| *of != surface);
        self.requests.borrow_mut().retain(|request| match *request {
            HostRequest::Window(of, ref command) => {
                of != surface || *command == WindowCommand::Quit
            }
            HostRequest::Title(of, _)
            | HostRequest::Icon(of, _)
            | HostRequest::Cursor(of, _)
            | HostRequest::WantedSize(of) => of != surface,
            _ => true,
        });
        if self.focused.get() == Some(surface) {
            self.focused.set(None);
            self.tell_field(None);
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
    pub(crate) title: String,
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
        self.host.asked(surface, attributes);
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
                return !matches!(
                    command,
                    WindowCommand::Move | WindowCommand::Resize(_) | WindowCommand::SetResizable(_)
                );
            }
            SurfaceRequest::Cursor(cursor) => {
                self.cursor = cursor;
                if self.cursor_visible {
                    self.host.push(HostRequest::Cursor(surface, cursor));
                }
            }
            SurfaceRequest::CursorVisible(visible) => {
                self.cursor_visible = visible;
                self.host.push(HostRequest::Cursor(surface, self.cursor()));
            }
            _ => return false,
        }
        true
    }

    /// Hands `out` to the host, which said that it runs drags.
    pub(crate) fn start_drag(&self, out: &DragOut) -> bool {
        let drag = HostDrag {
            payload: out.payload.clone(),
            actions: out.actions,
        };
        self.host.push(HostRequest::Drag(out.surface, Some(drag)));
        true
    }

    /// Hands the host the picture of the drag that began on this surface.
    pub(crate) fn show_drag(&self, icon: &DragIcon) {
        if let Some(surface) = self.surface {
            self.host
                .push(HostRequest::DragIcon(surface, HostDragIcon::of(icon)));
        }
    }

    /// Takes the drag back, also when the host has not heard of it yet.
    pub(crate) fn end_drag(&self) {
        let Some(surface) = self.surface else {
            return;
        };
        let mut requests = self.host.requests.borrow_mut();
        let before = requests.len();
        requests.retain(|request| !matches!(request, HostRequest::Drag(_, Some(_))));
        let unheard = requests.len() < before;
        requests.retain(|request| !matches!(request, HostRequest::DragIcon(..)));
        if !unheard {
            requests.push(HostRequest::Drag(surface, None));
        }
    }

    /// Returns what the pointer looks like over the surface.
    pub(crate) fn cursor(&self) -> Cursor {
        match self.cursor_visible {
            true => self.cursor,
            false => Cursor::Hidden,
        }
    }

    /// Returns the state the host reported last.
    pub(super) fn state(&self) -> WindowState {
        self.surface
            .map_or_else(WindowState::default, |surface| self.host.state(surface))
    }

    pub(super) fn focused(&self) -> bool {
        !self.is_empty && self.surface.is_some() && self.host.focused.get() == self.surface
    }

    pub(super) fn redraw_handle(&self) -> Rc<dyn Fn()> {
        let wanted = Rc::clone(&self.wanted);
        Rc::new(move || wanted.set(true))
    }
}
