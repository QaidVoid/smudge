//! One surface of a desktop shell and its place on a monitor.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{self, Arc};

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Corners, PixelRect, Point, Rect, Size};
use smudge_core::input::{InputEvent, PointerButton};
use smudge_core::style::Edges;
#[cfg(feature = "gpu")]
use smudge_core::theme::ColorValue;
use smudge_core::window::{
    BlurRegion, Capability, Cursor, ExclusiveZone, KeyboardInteractivity as Keyboard,
    LayerAttributes, OutputId, PopupPlace, ShellLayer, SurfaceId, SurfaceRole, TiledEdges,
    WindowAttributes, WindowCommand, WindowShape,
};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_surface_v1::ExtSessionLockSurfaceV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::{self, WpViewport};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1;
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exported_v2::ZxdgExportedV2;
use wayland_protocols::xdg::shell::client::xdg_popup::XdgPopup;
use wayland_protocols::xdg::shell::client::xdg_surface::XdgSurface;
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};
use web_time::Instant;

use super::blur::Blurred;
use super::lock::Guard;
use super::outputs::SCALE_STEPS;
use super::pointer::Heard;
use super::popup::Popup;
use super::present::ShmPresenter;
use super::shade::{Cast, Shade};
use super::toplevel::Toplevel;
use super::{Shell, State};
use crate::backend::{SurfaceInfo, SurfaceRequest};
use crate::color_scheme::Watch;
use crate::drag_out::DragIcon;
use crate::driver::usable;
use crate::error::PlatformError;
#[cfg(feature = "gpu")]
use crate::gpu::{GpuPath, Target};
use crate::handle::PortalWindow;
use crate::present::Presenter;
use crate::raw_handle::OwnedSurface;
#[cfg(feature = "a11y")]
use crate::reader::Reader;
use crate::renderer::RendererChoice;
use crate::rhythm::Rhythm;
use crate::wayland_data_device::WaylandDataDevice;
use smudge_core::app::DragOut;

/// How many keys wait for the first frame of a window. Those that come after them
/// are dropped, so that what is typed keeps its order.
const WAITING: usize = 256;

/// The protocol object that says what a window is.
pub(super) enum Role {
    /// A surface of a desktop shell.
    Layer {
        /// What sits on the monitor.
        object: ZwlrLayerSurfaceV1,
        /// What it opened as, which is fixed while it is open.
        namespace: String,
    },
    /// A window that belongs to another one.
    Popup {
        /// What takes the sizes of the compositor.
        object: XdgSurface,
        /// What sits beside the parent.
        popup: XdgPopup,
    },
    /// An ordinary window.
    Toplevel {
        /// What takes the sizes of the compositor.
        object: XdgSurface,
        /// What has a title and can be maximized.
        toplevel: XdgToplevel,
        /// What says who draws the frame, where the compositor can.
        decoration: Option<ZxdgToplevelDecorationV1>,
        /// What gives the window a name for other programs, where the compositor can.
        exported: Option<ZxdgExportedV2>,
    },
    /// What covers a monitor while the session is locked.
    Lock(ExtSessionLockSurfaceV1),
}

impl PortalWindow for Shown {
    fn portal_name(&self) -> Option<String> {
        if let Some(popup) = &self.popup {
            return popup.parent()?.portal_name();
        }
        self.objects.borrow().as_ref()?;
        let name = self.toplevel.as_ref()?.name.borrow().clone()?;
        Some(format!("wayland:{name}"))
    }
}

impl Role {
    fn acknowledge(&self, serial: u32) {
        match self {
            Role::Layer { object, .. } => object.ack_configure(serial),
            Role::Popup { object, .. } | Role::Toplevel { object, .. } => {
                object.ack_configure(serial);
            }
            Role::Lock(object) => object.ack_configure(serial),
        }
    }
}

/// The part of a window that nothing shows through.
#[derive(Clone, Copy, Default, PartialEq)]
enum Solid {
    /// Nothing of it.
    #[default]
    None,
    /// All of it, at every size.
    All,
    /// What is inside of its round corners at this size.
    Inside(Corners, (u32, u32)),
}

/// The protocol objects of a window that shows.
struct Objects {
    /// Names them in the events of the compositor.
    key: u64,
    /// Outlives the role while somebody still holds its handle.
    surface: Arc<OwnedSurface>,
    role: Role,
    /// Where the compositor knows that nothing shows through.
    solid: Cell<Solid>,
    /// The shadow around it, whose surfaces go before its own.
    shade: RefCell<Shade>,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
    /// What blurs behind it. It goes before the surface.
    blurred: RefCell<Blurred>,
    /// The part without the shadow that the compositor knows, once it was told.
    framed: Cell<Option<[u32; 4]>>,
    /// Whether it has shown a frame.
    drawn: Cell<bool>,
    /// The size in logical pixels and the scale of that frame.
    shows: Cell<((u32, u32), u32)>,
    /// The `configure` whose size no frame has yet.
    unanswered: Cell<Option<u32>>,
    /// The keys that wait for the first frame, until the app hears of them.
    early: RefCell<Option<Vec<Heard>>>,
}

impl Drop for Objects {
    fn drop(&mut self) {
        self.shade.take();
        self.blurred.take();
        if let Some(fractional) = &self.fractional {
            fractional.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        match &self.role {
            Role::Layer { object, .. } => object.destroy(),
            Role::Popup { object, popup } => {
                popup.destroy();
                object.destroy();
            }
            Role::Toplevel {
                object,
                toplevel,
                decoration,
                exported,
            } => {
                if let Some(exported) = exported {
                    exported.destroy();
                }
                if let Some(decoration) = decoration {
                    decoration.destroy();
                }
                toplevel.destroy();
                object.destroy();
            }
            Role::Lock(object) => object.destroy(),
        }
    }
}

impl Objects {
    /// Tells the compositor that the next commit has the size of its last
    /// `configure`. It may end the app whose next commit has another one.
    fn answer(&self) {
        if let Some(serial) = self.unanswered.take() {
            self.role.acknowledge(serial);
        }
    }

    /// Takes the window off the screen and keeps its objects.
    fn unmap(&self) {
        self.unanswered.take();
        if self.drawn.replace(false) {
            self.surface.attach(None, 0, 0);
            self.surface.commit();
        }
    }
}

/// A popup in the order in which those of a window opened.
struct Stacked {
    /// The name of its protocol objects.
    key: u64,
    window: Weak<Shown>,
    /// Its protocol objects once it is closed, while one that opened later is
    /// still there. The protocol lets an app destroy only the last one.
    left: Option<Objects>,
}

/// What the compositor asked for with a `configure`.
#[derive(Clone, Copy)]
pub(super) struct Configure {
    /// What the app answers it with.
    pub(super) serial: u32,
    /// The size in logical pixels, with zero where the app decides.
    pub(super) size: (u32, u32),
}

/// A window as the run loop, its presenter and the compositor's events share
/// it.
pub(crate) struct Shown {
    /// What it shares with the other windows.
    pub(super) shell: Rc<Shell>,
    /// Whether the app wants it to show.
    visible: Cell<bool>,
    /// Missing while the window is hidden or opens again.
    objects: RefCell<Option<Objects>>,
    /// What assistive technology reads it by, while it may.
    #[cfg(feature = "a11y")]
    pub(super) reader: RefCell<Option<Reader>>,
    /// What it is beside another window, if it belongs to one.
    pub(super) popup: Option<Popup>,
    /// What it is as an ordinary window, if it is one.
    pub(super) toplevel: Option<Toplevel>,
    /// What makes it cover a monitor of a locked session, if it does.
    pub(super) guard: Option<Guard>,
    /// The popups that belong to it and to its popups. A popup keeps none
    /// itself.
    stack: RefCell<Vec<Stacked>>,
    /// The parts that take clicks, in logical pixels, if not all of it does.
    region: RefCell<Option<Vec<Rect>>>,
    /// The parts that blur what is behind them, if some do.
    blur: RefCell<Option<BlurRegion>>,
    /// How it sits as a surface of a desktop shell.
    layer: RefCell<LayerAttributes>,
    /// The round corners and the shadow that the frame of the app has.
    shape: RefCell<Option<Rc<WindowShape>>>,
    /// Whether what is behind it shows through.
    #[cfg(feature = "gpu")]
    see_through: bool,
    /// The size that the app asked for.
    size: Size,
    /// The monitor to open on, if the app chose one.
    output: Cell<Option<OutputId>>,
    /// The monitors that show some of the window.
    entered: RefCell<Vec<WlOutput>>,
    /// What the compositor asked for and the run loop has not answered yet.
    pub(super) configure: Cell<Option<Configure>>,
    /// The size in logical pixels that the compositor agreed to.
    logical: Cell<(u32, u32)>,
    /// The scale in steps of 1/[`SCALE_STEPS`].
    scale: Cell<u32>,
    /// Whether the scale or the size is another one than the app knows.
    outdated: Cell<bool>,
    /// Whether the compositor took the window away.
    pub(super) closed: Cell<bool>,
    /// The other monitor that the app wants the window on, for which it has to
    /// open again.
    moves_to: Cell<Option<OutputId>>,
    /// The space that it reserves by the last request.
    reserved: Cell<i32>,
    /// The cursor over the window, which can be hidden.
    cursor: Cell<Cursor>,
    cursor_visible: Cell<bool>,
    /// Whether the app wants to keep the pointer in place over the window.
    pub(super) locks_pointer: Cell<bool>,
    /// Whether a frame is asked for.
    redraw: Cell<bool>,
    /// Whether the compositor will tell when to draw the next frame.
    waits: Cell<bool>,
    /// When the next frame can start by the clock of this machine, because some
    /// compositors ask for it at once.
    rhythm: Rhythm,
}

/// What happened to a window since the run loop last looked.
pub(super) enum News {
    /// The compositor took it away.
    Closed,
    /// The app hid it.
    Hides,
    /// The app shows it again.
    Shows,
    /// It has to open again.
    Reopens,
    /// It has this extent in physical pixels and this scale. The extent is empty
    /// where the app cannot lay out for it.
    Configured((u32, u32), f32),
}

impl Shown {
    /// Opens the window: it is described to the compositor, whose first
    /// `configure` says how large it is.
    pub(super) fn open(self: &Rc<Shown>) {
        let shell = &self.shell;
        let queue = &shell.queue;
        let key = shell.name(self);
        let surface = OwnedSurface::new(shell.compositor.create_surface(queue, key));
        let role = match (&self.guard, &self.popup, &self.toplevel) {
            (Some(guard), _, _) => guard.show(&surface, shell, key),
            (None, Some(popup), _) => popup.show(&surface, queue, key),
            (None, None, Some(toplevel)) => {
                let outputs = shell.outputs.borrow();
                let output = self.output.get();
                let output = output.and_then(|output| outputs.handle(output));
                toplevel.show(shell, &surface, output, key)
            }
            (None, None, None) => self.show_layer(&surface, key),
        };
        let Some(role) = role else {
            self.closed.set(true);
            return;
        };
        if self.is_passed() || self.region.borrow().is_some() {
            self.tell_region(&surface);
        }
        let outputs = shell.outputs.borrow();
        let parent = self.popup.as_ref().and_then(Popup::parent);
        let viewport = shell.viewporter.as_ref();
        let viewport = viewport.map(|all| all.get_viewport(&surface, queue, ()));
        let fractional = shell.fractional.as_ref();
        let fractional = fractional.map(|all| all.get_fractional_scale(&surface, queue, key));
        let likely = match &parent {
            Some(parent) => Some(parent.scale()),
            None => outputs.likely_scale(self.output.get()),
        };
        self.scale.set(match (&fractional, likely) {
            (Some(_), Some(likely)) => likely,
            _ => SCALE_STEPS,
        });
        self.objects.replace(Some(Objects {
            key,
            surface: Arc::new(surface),
            role,
            solid: Cell::default(),
            shade: RefCell::default(),
            blurred: RefCell::default(),
            framed: Cell::default(),
            drawn: Cell::new(false),
            shows: Cell::default(),
            unanswered: Cell::default(),
            early: RefCell::new(Some(Vec::new())),
            viewport,
            fractional,
        }));
        match parent {
            Some(_) => {
                let window = Rc::downgrade(self);
                if self.popup.as_ref().is_some_and(Popup::is_menu) {
                    shell.menus.borrow_mut().push(Weak::clone(&window));
                }
                self.with_stack(|stack| {
                    stack.push(Stacked {
                        key,
                        window,
                        left: None,
                    });
                });
                shell.connection.display().sync(queue, Opens(key));
            }
            None if self.toplevel.is_some() => self.commit(),
            None => self.arrange(),
        }
    }

    /// Returns whether the window is a surface of a desktop shell.
    fn is_layer(&self) -> bool {
        self.popup.is_none() && self.toplevel.is_none() && self.guard.is_none()
    }

    /// Makes `surface` one of a desktop shell, if the compositor has them.
    fn show_layer(&self, surface: &WlSurface, key: u64) -> Option<Role> {
        let shell = &self.shell;
        let layer = self.layer.borrow();
        let outputs = shell.outputs.borrow();
        let output = self.output.get();
        let object = shell.layers.as_ref()?.get_layer_surface(
            surface,
            output.and_then(|output| outputs.handle(output)),
            level(layer.layer),
            // The protocol ends a text at its first zero byte.
            layer.namespace.replace('\0', ""),
            &shell.queue,
            key,
        );
        Some(Role::Layer {
            object,
            namespace: layer.namespace.clone(),
        })
    }

    /// Takes the window off the screen, after those that belong to it, which
    /// close.
    pub(super) fn hide(&self) {
        while let Some(popup) = self.last_popup() {
            popup.hide();
            popup.closed.set(true);
        }
        self.locks_pointer.set(false);
        if let Some(objects) = self.objects.take() {
            let mut seats = self.shell.seats.borrow_mut();
            seats.follow_pointer_lock(objects.key, self);
            drop(seats);
            self.give_back(objects);
        }
        self.entered.take();
        self.configure.take();
        self.logical.take();
        self.moves_to.take();
        for flag in [&self.outdated, &self.closed, &self.redraw, &self.waits] {
            flag.set(false);
        }
        self.rhythm.reset();
        self.cursor.set(Cursor::Default);
        self.cursor_visible.set(true);
    }

    /// Runs `act` on the popups of the window that this one belongs to in the end,
    /// while that is there.
    fn with_stack<T>(&self, act: impl FnOnce(&mut Vec<Stacked>) -> T) -> Option<T> {
        match &self.popup {
            Some(popup) => popup.parent()?.with_stack(act),
            None => Some(act(&mut self.stack.borrow_mut())),
        }
    }

    /// Returns the last popup that cannot outlive this window, if one is open. Those
    /// are the ones right beside it, and for a menu each that opened later, because
    /// it has the keyboard until its protocol objects go.
    fn last_popup(&self) -> Option<Rc<Shown>> {
        let key = self.objects.borrow().as_ref()?.key;
        let grabs = self.popup.as_ref().is_some_and(|popup| popup.grabs.get());
        self.with_stack(|stack| {
            let later = stack.iter().rev().take_while(|one| one.key != key);
            let mut open = later.filter_map(|one| one.window.upgrade());
            open.find(|one| {
                let popup = one.popup.as_ref();
                one.is_open() && (grabs || popup.is_some_and(|popup| popup.is_beside(self)))
            })
        })?
    }

    /// Lets go of the `objects` that the window had. Those of a popup wait, out of
    /// sight, for the popups that opened after it.
    fn give_back(&self, objects: Objects) {
        let key = objects.key;
        let mut objects = Some(objects);
        self.with_stack(|stack| {
            if let Some(own) = stack.iter_mut().find(|one| one.key == key) {
                own.left = objects.take();
            }
            while stack.pop_if(|last| last.left.is_some()).is_some() {}
            let waits = stack.iter().find(|one| one.key == key);
            if let Some(waits) = waits.and_then(|one| one.left.as_ref()) {
                waits.unmap();
            }
        });
    }

    /// Returns whether the compositor took the window away, or one that it belongs
    /// to. Nothing can belong to it anymore then.
    pub(super) fn is_taken(&self) -> bool {
        let parent = self.popup.as_ref().map(Popup::parent);
        let parent = parent.map(|parent| parent.is_none_or(|parent| parent.is_taken()));
        self.closed.get() || parent.unwrap_or(false)
    }

    /// Returns whether the app hid the window or shows it again since it was last
    /// opened or taken off the screen. A popup cannot hide.
    fn turns(&self) -> bool {
        self.popup.is_none() && self.visible.get() != self.is_open()
    }

    /// Carries out `command` in an ordinary window, and returns whether the
    /// compositor heard of it or the window did it alone.
    fn obey(&self, command: WindowCommand) -> bool {
        let objects = self.objects.borrow();
        let Some(own) = &self.toplevel else {
            return false;
        };
        let Some(objects) = objects.as_ref() else {
            if let WindowCommand::MoveTo(output) = command {
                self.output.set(Some(output));
                return true;
            }
            return own.keep_hidden(&command);
        };
        let Role::Toplevel { toplevel, .. } = &objects.role else {
            return false;
        };
        if let WindowCommand::SetSize(size) = command {
            // The first size comes from the compositor.
            if let Some(size) = own.choose(toplevel, size)
                && self.logical.get().0 > 0
            {
                self.logical.set(size);
                self.outdated.set(true);
            }
            return true;
        }
        let is_limit = matches!(
            command,
            WindowCommand::SetMinSize(_)
                | WindowCommand::SetMaxSize(_)
                | WindowCommand::SetResizable(_)
        );
        let is_heard = own.obey(toplevel, command, &self.shell);
        if is_limit {
            objects.surface.commit();
        }
        is_heard
    }

    /// Returns whether the window has to open again to change what is fixed
    /// while it is open.
    fn reopens(&self) -> bool {
        let objects = self.objects.borrow();
        let renamed = |objects: &Objects| match &objects.role {
            Role::Layer { namespace, .. } => *namespace != self.layer.borrow().namespace,
            Role::Popup { .. } | Role::Toplevel { .. } | Role::Lock(_) => false,
        };
        self.moves_to.get().is_some() || objects.as_ref().is_some_and(renamed)
    }

    /// Sits like `layer` from now on.
    fn sit(&self, layer: LayerAttributes) {
        self.layer.replace(layer);
        if !self.reopens() {
            self.arrange();
        }
    }

    /// Goes to the monitor `output`, and returns whether that is there. A popup
    /// stays beside its parent, what covers a monitor stays there, and the
    /// compositor places an ordinary window.
    fn go_to(&self, output: OutputId) -> bool {
        let there = self.is_layer() && self.shell.outputs.borrow().handle(output).is_some();
        if there && self.objects.borrow().is_none() {
            self.output.set(Some(output));
        } else if there {
            let moves = self.on() != Some(output);
            self.moves_to.set(moves.then_some(output));
        }
        there
    }

    /// Follows what the app changed in `attributes` while the window opens.
    pub(super) fn follow(&self, attributes: &WindowAttributes) {
        self.visible.set(attributes.visible);
        if let (Some(own), Some(objects)) = (&self.toplevel, self.objects.borrow().as_ref())
            && let Role::Toplevel { toplevel, .. } = &objects.role
        {
            own.follow(toplevel, attributes);
        }
        if let SurfaceRole::Layer(layer) = &attributes.role
            && *layer != *self.layer.borrow()
        {
            self.sit(layer.clone());
        }
        if let Some(output) = attributes.output {
            self.go_to(output);
        }
    }

    /// Returns the space to reserve, as the protocol counts it. It follows the
    /// size that the compositor gave, once it did.
    fn zone(&self) -> i32 {
        let (width, height) = self.logical.get();
        let size = if width == 0 {
            self.size
        } else {
            Size::new(width as f32, height as f32)
        };
        zone(&self.layer.borrow(), size)
    }

    /// Sends everything that says where the window sits.
    fn arrange(&self) {
        let objects = self.objects.borrow();
        let Some(objects) = objects.as_ref() else {
            return;
        };
        let Role::Layer { object, .. } = &objects.role else {
            return;
        };
        let layer = self.layer.borrow();
        let (width, height) = wished(self.size, layer.anchor);
        object.set_layer(level(layer.layer));
        object.set_size(width, height);
        object.set_anchor(anchor(layer.anchor));
        self.reserved.set(self.zone());
        object.set_exclusive_zone(self.reserved.get());
        let margin = |length: f32| length.round() as i32;
        object.set_margin(
            margin(layer.margin.top),
            margin(layer.margin.right),
            margin(layer.margin.bottom),
            margin(layer.margin.left),
        );
        object.set_keyboard_interactivity(match layer.keyboard {
            Keyboard::Exclusive => KeyboardInteractivity::Exclusive,
            Keyboard::OnDemand => KeyboardInteractivity::OnDemand,
            _ => KeyboardInteractivity::None,
        });
        objects.surface.commit();
    }

    /// Returns whether the window is hidden and shows with the next news.
    pub(super) fn is_to_show(&self) -> bool {
        self.turns() && !self.is_open()
    }

    /// Returns what happened since the last call, if anything did.
    ///
    /// A `configure` is answered with the first frame that has its size, or with
    /// [`answer_as_it_is`](Self::answer_as_it_is) if no frame comes.
    pub(super) fn news(&self) -> Option<News> {
        if self.closed.take() {
            return Some(News::Closed);
        }
        if self.turns() {
            if !self.is_open() {
                return Some(News::Shows);
            }
            let covers = self.toplevel.as_ref().is_some_and(Toplevel::is_fullscreen);
            let stays = || self.on().filter(|_| covers).or(self.output.get());
            self.output.set(self.moves_to.take().or_else(stays));
            return Some(News::Hides);
        }
        if self.reopens() {
            self.output.set(self.moves_to.take().or_else(|| self.on()));
            return Some(News::Reopens);
        }
        let configure = self.configure.take();
        let outdated = self.outdated.take();
        if let Some(Configure { serial, size }) = configure {
            let own = |length: f32| (length.round() as u32).max(1);
            let own = match (&self.popup, &self.toplevel) {
                (Some(popup), _) => popup.wanted(),
                (None, Some(toplevel)) => toplevel.settle(self.logical.get()),
                (None, None) => (own(self.size.width), own(self.size.height)),
            };
            let decides = self.guard.is_none();
            let or = |given: u32, own: u32| if given == 0 && decides { own } else { given };
            let shadow = self.shadow();
            let size = (
                or(size.0, own.0) + shadow.left + shadow.right,
                or(size.1, own.1) + shadow.top + shadow.bottom,
            );
            self.logical.set(size);
            if let Some(objects) = self.objects.borrow().as_ref() {
                objects.unanswered.set(Some(serial));
                if let Role::Layer { object, .. } = &objects.role {
                    let zone = self.zone();
                    if self.reserved.replace(zone) != zone {
                        object.set_exclusive_zone(zone);
                    }
                }
            }
        } else if !outdated || self.logical.get().0 == 0 {
            // A scale alone says nothing before the first size.
            self.outdated.set(outdated);
            return None;
        }
        let (width, height) = self.logical.get();
        let scale = self.scale.get();
        let (size, scale) = usable(
            (physical(width, scale), physical(height, scale)),
            scale as f32 / SCALE_STEPS as f32,
        );
        Some(News::Configured(size, scale))
    }

    /// Answers a `configure` of the size that shows, such as one that only moves a
    /// popup, without a new picture. It counts from the next commit on.
    pub(super) fn answer_as_it_is(&self) {
        if let Some(objects) = self.objects.borrow().as_ref()
            && objects.unanswered.get().is_some()
            && objects.drawn.get()
            && objects.shows.get() == (self.logical.get(), self.scale.get())
        {
            objects.answer();
            objects.surface.commit();
        }
    }

    /// Returns whether the app draws a frame around the window.
    pub(super) fn is_framed(&self) -> bool {
        self.toplevel.as_ref().is_some_and(Toplevel::is_framed)
    }

    /// Describes the window at `size` physical pixels and `scale`.
    pub(super) fn info(
        &self,
        size: (u32, u32),
        scale: f32,
        hold: Option<web_time::Instant>,
    ) -> SurfaceInfo {
        let mut info = SurfaceInfo::new(size, scale);
        if let Some(toplevel) = &self.toplevel {
            info.geometry = toplevel.state(info.geometry);
        }
        SurfaceInfo {
            output: self.on(),
            first_frame_hold: hold,
            ..info
        }
    }

    /// Returns the monitor the window is on, or the one it will open on.
    pub(super) fn on(&self) -> Option<OutputId> {
        let outputs = self.shell.outputs.borrow();
        let entered = self.entered.borrow();
        let on = entered.iter().find_map(|handle| outputs.id(handle));
        on.or_else(|| match &self.popup {
            Some(popup) => popup.parent()?.on(),
            None => {
                let wished = self.output.get();
                wished.filter(|wished| outputs.handle(*wished).is_some())
            }
        })
    }

    /// Runs `read` with what the window is, while it shows a frame.
    pub(super) fn with_role<T>(&self, read: impl FnOnce(&Role) -> T) -> Option<T> {
        let objects = self.objects.borrow();
        let objects = objects.as_ref().filter(|objects| objects.drawn.get())?;
        Some(read(&objects.role))
    }

    /// Returns whether the window is a popup that shows a frame.
    pub(super) fn is_shown_popup(&self) -> bool {
        self.popup.is_some() && self.with_role(|_| ()).is_some()
    }

    /// Returns whether the window has protocol objects.
    pub(super) fn is_open(&self) -> bool {
        self.objects.borrow().is_some()
    }

    /// Returns the shadow at each edge in logical pixels.
    fn shadow(&self) -> Edges<u32> {
        let popup = self.popup.as_ref();
        popup.map_or(Edges::all(0), Popup::shadow)
    }

    /// Returns the corner and the size of what is not shadow, in logical pixels.
    pub(super) fn frame(&self) -> [u32; 4] {
        let shadow = self.shadow();
        let (width, height) = self.logical.get();
        [
            shadow.left,
            shadow.top,
            width.saturating_sub(shadow.left + shadow.right),
            height.saturating_sub(shadow.top + shadow.bottom),
        ]
    }

    /// Returns whether the pointer goes through the window.
    fn is_passed(&self) -> bool {
        self.popup.as_ref().is_some_and(|popup| popup.is_passed)
    }

    /// Tells the compositor what of the window is not shadow, if some of it is.
    /// The rest counts for no place and takes no clicks.
    ///
    /// The shadow of an ordinary window is on surfaces of its own, which count for the
    /// window unless the compositor knows better.
    fn tell_frame(&self, objects: &Objects) {
        let (object, has_shadow) = match &objects.role {
            Role::Popup { object, .. } => (object, self.shadow() != Edges::all(0)),
            Role::Toplevel { object, .. } => {
                let is_known = objects.framed.get().is_some();
                (object, is_known || self.shape.borrow().is_some())
            }
            Role::Layer { .. } | Role::Lock(_) => return,
        };
        let frame = self.frame();
        if !has_shadow || objects.framed.replace(Some(frame)) == Some(frame) {
            return;
        }
        let [x, y, width, height] = frame.map(|length| length as i32);
        object.set_window_geometry(x, y, width.max(1), height.max(1));
        if self.popup.is_some() {
            self.tell_region(&objects.surface);
        }
    }

    /// Lets the shadow around an ordinary window follow it with the next commit.
    fn tell_shade(&self, objects: &Objects) {
        let Some(toplevel) = &self.toplevel else {
            return;
        };
        let shape = self.shape.borrow();
        let fills = toplevel.is_maximized() || toplevel.is_fullscreen();
        let shape = shape
            .as_ref()
            .filter(|shape| !shape.shadows.is_empty() && !fills);
        let cast = shape.map(|shape| Cast {
            shape: Rc::clone(shape),
            size: (self.logical.get().0 as i32, self.logical.get().1 as i32),
            scale: self.scale.get(),
            tiled: toplevel.tiled(),
            grips: toplevel.is_resizable() && self.region.borrow().is_none(),
        });
        let mut shade = objects.shade.borrow_mut();
        shade.follow(&self.shell, &objects.surface, cast);
    }

    /// Takes the round corners and the shadow of the frame that the next picture has.
    pub(super) fn reshape(&self, shape: Option<Rc<WindowShape>>) {
        self.shape.replace(shape);
    }

    /// Returns the name of the window and the corner of `surface` on it, if that is a
    /// part of its shadow.
    pub(super) fn shaded_by(&self, surface: &WlSurface) -> Option<(u64, (i32, i32))> {
        let objects = self.objects.borrow();
        let objects = objects.as_ref()?;
        let corner = objects.shade.borrow().corner_of(surface)?;
        Some((objects.key, corner))
    }

    /// Tells the compositor where nothing shows through the next picture, which is
    /// `opaque` or not.
    fn tell_solid(&self, objects: &Objects, opaque: bool) {
        let shape = self.shape.borrow();
        let round = shape
            .as_ref()
            .filter(|shape| shape.corners != Corners::ZERO);
        let solid = match round {
            Some(shape) if shape.opaque => Solid::Inside(shape.corners, self.logical.get()),
            None if opaque => Solid::All,
            _ => Solid::None,
        };
        if objects.solid.replace(solid) == solid {
            return;
        }
        let mut rects = Vec::new();
        match solid {
            Solid::None => return objects.surface.set_opaque_region(None),
            Solid::All => rects.push([0, 0, i32::MAX, i32::MAX]),
            Solid::Inside(corners, size) => super::shade::solid(corners, size, &mut rects),
        }
        let region = self.shell.compositor.create_region(&self.shell.queue, ());
        for [x, y, width, height] in rects {
            region.add(x, y, width, height);
        }
        objects.surface.set_opaque_region(Some(&region));
        region.destroy();
    }

    /// Tells the compositor which part of the window with `surface` takes clicks,
    /// where not all of it does. The shadow never takes any.
    fn tell_region(&self, surface: &WlSurface) {
        let region = self.region.borrow();
        let has_shadow = self.shadow() != Edges::all(0);
        if region.is_none() && !has_shadow && !self.is_passed() {
            surface.set_input_region(None);
            return;
        }
        let shell = &self.shell;
        let object = shell.compositor.create_region(&shell.queue, ());
        let [x, y, width, height] = self.frame().map(|length| length as f32);
        let frame = Rect::from_origin_size(Point { x, y }, Size::new(width, height));
        let add = |part: Rect| {
            let part = if has_shadow {
                part.intersect(frame)
            } else {
                part
            };
            let (left, top) = (part.x0.floor() as i32, part.y0.floor() as i32);
            let (right, bottom) = (part.x1.ceil() as i32, part.y1.ceil() as i32);
            if right > left && bottom > top {
                let (width, height) = (right.saturating_sub(left), bottom.saturating_sub(top));
                object.add(left, top, width, height);
            }
        };
        match &*region {
            _ if self.is_passed() => {}
            Some(parts) => parts.iter().copied().for_each(add),
            None => add(frame),
        }
        surface.set_input_region(Some(&object));
        object.destroy();
    }

    /// Tells the compositor what to blur behind the window from the next commit on.
    /// Returns whether that is news.
    fn tell_blur(&self, objects: &Objects) -> bool {
        let mut blurred = objects.blurred.borrow_mut();
        blurred.tell(&self.shell, &objects.surface, &self.blur, self.frame())
    }

    /// Lets `change` what the compositor knows of the blur, and tells it with the next
    /// frame or at the end of the turn.
    pub(super) fn change_blur(&self, change: fn(&mut Blurred)) {
        if let Some(objects) = self.objects.borrow().as_ref() {
            change(&mut objects.blurred.borrow_mut());
            self.shell.blur_changed.set(true);
        }
    }

    /// Lets a new blur count, unless a frame is due that brings it along with what
    /// else changed.
    pub(super) fn commit_blur(&self) {
        if let Some(objects) = self.objects.borrow().as_ref()
            && !self.redraw.get()
            && self.tell_blur(objects)
        {
            objects.surface.commit();
        }
    }

    /// Returns the scale in steps of 1/[`SCALE_STEPS`].
    pub(super) fn scale(&self) -> u32 {
        self.scale.get()
    }

    /// Notes that the monitor has this `room` for a popup, and returns whether it
    /// had another.
    pub(super) fn change_room(&self, room: Size) -> bool {
        let popup = self.popup.as_ref();
        popup.is_some_and(|popup| popup.room.replace(room) != room)
    }

    /// Makes a popup go where the app `wants` it now.
    pub(super) fn follow_content(&self, wants: (PopupPlace, Size)) {
        let popup = self.popup.as_ref();
        self.with_role(|role| {
            if let (Some(own), Role::Popup { popup, .. }) = (popup, role) {
                own.follow(popup, wants, self.scale.get(), &self.shell.queue);
            }
        });
    }

    /// Returns whether the app wants a frame that it has not drawn yet.
    pub(super) fn wants_frame(&self) -> bool {
        self.redraw.get()
    }

    /// Returns whether to draw a frame at `now`, which answers the wish for one. It
    /// waits until the app knows the size that the window has, so no frame has another
    /// one.
    pub(super) fn take_redraw(&self, now: Instant) -> bool {
        let draws = self.draws(now) && !self.is_outdated() && self.redraw.take();
        if draws {
            self.rhythm.begin(now);
        }
        draws
    }

    /// Returns whether the window has another size or scale than the app knows.
    fn is_outdated(&self) -> bool {
        self.outdated.get() && self.logical.get().0 > 0
    }

    /// Returns `heard`, unless it comes too early for the window, because its first
    /// frame decides what has the focus in it. Keys wait for that frame, and the
    /// rest is forgotten.
    pub(super) fn in_time(&self, heard: Heard) -> Option<Heard> {
        let objects = self.objects.borrow();
        let early = objects.as_ref().map(|objects| objects.early.borrow_mut());
        let Some(mut early) = early else {
            return Some(heard);
        };
        let Some(keys) = early.as_mut() else {
            return Some(heard);
        };
        if matches!(heard.input, InputEvent::Key(_)) && keys.len() < WAITING {
            keys.push(heard);
        }
        None
    }

    /// Returns what the app hears first, once the window has shown a frame.
    pub(super) fn first_input(&self) -> Option<Vec<Heard>> {
        let objects = self.objects.borrow();
        let objects = objects.as_ref().filter(|objects| objects.drawn.get())?;
        let keys = objects.early.take()?;
        Some(self.shell.seats.borrow().greet(objects.key, keys))
    }

    /// Returns whether the compositor waits for a frame of the size that it gave.
    pub(crate) fn is_unanswered(&self) -> bool {
        let objects = self.objects.borrow();
        let objects = objects.as_ref();
        objects.is_some_and(|objects| objects.unanswered.get().is_some())
    }

    /// Returns what the app hears again about who is at the window, once it shows a
    /// frame.
    pub(super) fn greeting(&self) -> Vec<Heard> {
        let objects = self.objects.borrow();
        let objects = objects.as_ref().filter(|objects| objects.drawn.get());
        let seats = self.shell.seats.borrow();
        objects.map_or_else(Vec::new, |objects| seats.greet(objects.key, Vec::new()))
    }

    /// Returns whether a frame is asked for and can be drawn at `now`.
    fn draws(&self, now: Instant) -> bool {
        self.redraw.get() && !self.is_blocked(now)
    }

    /// Returns when to draw the frame that is asked for, if only time holds it back.
    pub(super) fn next_frame(&self) -> Option<Instant> {
        let waits = self.redraw.get() && !self.is_held();
        self.rhythm.due().filter(|_| waits)
    }

    /// Returns whether no other frame can be drawn at `now`, because the last one shows
    /// too short a time or nobody sees the window. The compositor waits for one of
    /// another size.
    fn is_blocked(&self, now: Instant) -> bool {
        self.is_held() || self.rhythm.is_early(now) && !self.is_unanswered()
    }

    /// Returns whether the window shows a frame and the compositor wants no other
    /// one now, because it has not drawn that one yet or nobody sees the window.
    fn is_held(&self) -> bool {
        let toplevel = self.toplevel.as_ref();
        let suspended = toplevel.is_some_and(Toplevel::is_suspended);
        self.waits.get() || suspended && self.with_role(|_| ()).is_some()
    }

    /// Returns how often the fastest monitor that shows the window has a new picture,
    /// in thousandths of a hertz.
    fn refresh_rate(&self) -> Option<u32> {
        let outputs = self.shell.outputs.borrow();
        let entered = self.entered.borrow();
        let rates = entered
            .iter()
            .filter_map(|handle| outputs.refresh_rate(handle));
        rates.max()
    }

    /// Asks the compositor to tell with the next commit when to draw again.
    pub(crate) fn await_next_frame(&self) {
        if let Some(objects) = self.objects.borrow().as_ref()
            && !self.waits.replace(true)
        {
            objects.surface.frame(&self.shell.queue, objects.key);
            self.rhythm.follow(self.refresh_rate(), Instant::now());
        }
    }

    /// Returns whether the run loop has something to do for the window at once.
    pub(super) fn is_busy(&self) -> bool {
        let is_ending = self.reopens() || self.closed.get();
        self.draws(Instant::now()) || self.turns() || is_ending || self.is_outdated()
    }

    /// Hands what was asked of the surface to the compositor as one change.
    pub(crate) fn commit(&self) {
        if let Some(objects) = self.objects.borrow().as_ref() {
            self.tell_shade(objects);
            self.tell_blur(objects);
            objects.surface.commit();
        }
    }

    /// Shows `buffer`, which differs in `changed` from what shows now. What is
    /// behind an `opaque` one need not be drawn.
    pub(super) fn present(&self, buffer: &WlBuffer, changed: &[PixelRect], opaque: bool) {
        self.prepare_present(opaque);
        if let Some(objects) = self.objects.borrow().as_ref() {
            let surface = &objects.surface;
            surface.attach(Some(buffer), 0, 0);
            for rect in changed {
                surface.damage_buffer(
                    rect.x as i32,
                    rect.y as i32,
                    rect.width as i32,
                    rect.height as i32,
                );
            }
            surface.commit();
        }
        self.presented();
    }

    /// Sends all that belongs to the next picture but its pixels. They have to come
    /// with the next commit, whoever sends that, and [`presented`](Self::presented)
    /// after it. What is behind an `opaque` picture need not be drawn.
    pub(crate) fn prepare_present(&self, opaque: bool) {
        let objects = self.objects.borrow();
        let Some(objects) = objects.as_ref() else {
            return;
        };
        objects.answer();
        objects.shows.set((self.logical.get(), self.scale.get()));
        self.await_next_frame();
        self.tell_frame(objects);
        self.tell_shade(objects);
        self.tell_blur(objects);
        self.tell_solid(objects, opaque);
        let Objects {
            surface, viewport, ..
        } = objects;
        if let Some(viewport) = viewport {
            let (width, height) = self.logical.get();
            viewport.set_destination(width as i32, height as i32);
        } else {
            surface.set_buffer_scale((self.scale.get() / SCALE_STEPS) as i32);
        }
    }

    /// Notes that the window shows a picture, whose commit was sent.
    pub(crate) fn presented(&self) {
        let objects = self.objects.borrow();
        let Some(objects) = objects.as_ref() else {
            return;
        };
        let is_new = !objects.drawn.replace(true);
        if is_new && let Role::Toplevel { toplevel, .. } = &objects.role {
            self.adopt(toplevel);
        }
    }

    /// Puts the dialogs of the window above it again, whose protocol object is
    /// `toplevel` since it came back.
    fn adopt(&self, toplevel: &XdgToplevel) {
        for (_, window) in self.shell.windows.borrow().iter() {
            let Some(window) = window.upgrade() else {
                continue;
            };
            let parent = window.toplevel.as_ref().and_then(Toplevel::parent);
            let is_own = parent.is_some_and(|parent| std::ptr::eq(&*parent, self));
            if is_own
                && let Some(objects) = window.objects.borrow().as_ref()
                && let Role::Toplevel {
                    toplevel: dialog, ..
                } = &objects.role
            {
                dialog.set_parent(Some(toplevel));
            }
        }
    }

    /// Takes another scale from the compositor.
    fn rescale(&self, scale: u32) {
        if scale > 0 && self.scale.replace(scale) != scale {
            self.outdated.set(true);
            self.change_cursor();
        }
    }

    /// Takes the scale of the monitors the window is on, from a compositor that
    /// tells it in no other way.
    pub(super) fn follow_outputs(&self) {
        let objects = self.objects.borrow();
        let told = objects.as_ref().is_none_or(|objects| {
            let since = wl_surface::EVT_PREFERRED_BUFFER_SCALE_SINCE;
            objects.fractional.is_some() || objects.surface.version() >= since
        });
        let outputs = self.shell.outputs.borrow();
        if !told && let Some(scale) = outputs.whole_scale(&self.entered.borrow()) {
            self.rescale(scale * SCALE_STEPS);
        }
    }

    /// Returns the cursor to show over the window, if any.
    pub(super) fn cursor(&self) -> Option<Cursor> {
        self.cursor_visible.get().then(|| self.cursor.get())
    }

    /// Returns how many pixels of a cursor make a logical one.
    pub(super) fn cursor_scale(&self) -> u32 {
        self.scale.get().div_ceil(SCALE_STEPS)
    }

    /// Shows another cursor to every pointer that is over the window.
    fn change_cursor(&self) {
        if let Some(objects) = self.objects.borrow().as_ref() {
            let mut seats = self.shell.seats.borrow_mut();
            (self.shell.show_cursor)(&mut seats, objects.key, self);
        }
    }

    /// Returns whether a keyboard types into the window.
    pub(super) fn has_keyboard(&self) -> bool {
        let objects = self.objects.borrow();
        let seats = self.shell.seats.borrow();
        objects
            .as_ref()
            .is_some_and(|objects| seats.has_keyboard(objects.key))
    }

    /// Returns whether what is behind the window shows through it.
    #[cfg(feature = "gpu")]
    pub(crate) fn is_see_through(&self) -> bool {
        self.see_through || self.is_framed()
    }

    /// Returns what lends the handles of the window, while it has a surface.
    pub(crate) fn handles(&self) -> Option<sync::Weak<OwnedSurface>> {
        let objects = self.objects.borrow();
        objects
            .as_ref()
            .map(|objects| Arc::downgrade(&objects.surface))
    }

    /// Returns the name of the protocol objects if `surface` is one of them.
    pub(super) fn name_of(&self, surface: &WlSurface) -> Option<u64> {
        let objects = self.objects.borrow();
        let objects = objects.as_ref();
        objects
            .filter(|objects| **objects.surface == *surface)
            .map(|objects| objects.key)
    }

    /// Returns the surface of the window, while it has one.
    pub(super) fn surface(&self) -> Option<WlSurface> {
        let objects = self.objects.borrow();
        objects
            .as_ref()
            .map(|objects| WlSurface::clone(&objects.surface))
    }

    /// Returns whether the protocol objects are those called `key`.
    pub(super) fn is(&self, key: u64) -> bool {
        let objects = self.objects.borrow();
        objects.as_ref().is_some_and(|objects| objects.key == key)
    }
}

/// The backend's side of a window.
pub(crate) struct LayerWindow(pub(super) Rc<Shown>);

impl Drop for LayerWindow {
    fn drop(&mut self) {
        self.0.hide();
    }
}

impl LayerWindow {
    /// Creates a window with `attributes`, which nobody sees until it opens.
    pub(super) fn new(
        shell: &Rc<Shell>,
        attributes: &WindowAttributes,
        popup: Option<Popup>,
        toplevel: Option<Toplevel>,
        guard: Option<Guard>,
    ) -> LayerWindow {
        let layer = match &attributes.role {
            SurfaceRole::Layer(layer) => layer.clone(),
            _ => LayerAttributes::default(),
        };
        let covers = toplevel.as_ref().is_none_or(Toplevel::starts_fullscreen);
        let output = guard.as_ref().map(|guard| guard.output);
        let output = output.or(attributes.output.filter(|_| covers));
        LayerWindow(Rc::new(Shown {
            shell: Rc::clone(shell),
            visible: Cell::new(attributes.visible),
            objects: RefCell::default(),
            #[cfg(feature = "a11y")]
            reader: RefCell::default(),
            popup,
            toplevel,
            guard,
            stack: RefCell::default(),
            region: RefCell::default(),
            blur: RefCell::default(),
            layer: RefCell::new(layer),
            shape: RefCell::default(),
            #[cfg(feature = "gpu")]
            see_through: matches!(
                attributes.clears_with(true),
                ColorValue::Literal(color) if !color.is_opaque()
            ),
            size: attributes.size,
            output: Cell::new(output),
            entered: RefCell::default(),
            configure: Cell::default(),
            logical: Cell::default(),
            scale: Cell::new(SCALE_STEPS),
            outdated: Cell::default(),
            closed: Cell::default(),
            moves_to: Cell::default(),
            reserved: Cell::default(),
            cursor: Cell::default(),
            cursor_visible: Cell::new(true),
            locks_pointer: Cell::new(false),
            redraw: Cell::default(),
            waits: Cell::default(),
            rhythm: Rhythm::default(),
        }))
    }

    /// Lends the handles of the window to the code of `surface`, until the window
    /// hides or opens again.
    pub(crate) fn lend_handles(&self, surface: SurfaceId) {
        let named: Rc<dyn PortalWindow> = Rc::<Shown>::clone(&self.0);
        crate::handle::names(surface, Rc::downgrade(&named));
        if let Some(handles) = self.0.handles() {
            crate::handle::opened(surface, handles);
        }
    }

    /// Returns whether the window has the input focus.
    pub(crate) fn focused(&self) -> bool {
        self.0.has_keyboard()
    }

    /// Shows the next frame with this shape of the frame that the app draws.
    pub(crate) fn reshape(&self, shape: Option<Rc<WindowShape>>) {
        self.0.reshape(shape);
    }

    /// Returns what the windows of this module can do.
    pub(crate) fn capabilities(&self) -> Vec<Capability> {
        self.0.shell.capabilities()
    }

    /// Carries out `request`, and returns whether the window took it. A hidden
    /// window keeps what it says and stays hidden.
    pub(crate) fn request(&mut self, request: SurfaceRequest<'_>) -> bool {
        let shown = &*self.0;
        match request {
            SurfaceRequest::Command(WindowCommand::SetLayer(layer)) if shown.is_layer() => {
                shown.sit(layer);
            }
            SurfaceRequest::Command(WindowCommand::SetVisible(visible))
                if shown.popup.is_none() =>
            {
                shown.visible.set(visible);
            }
            SurfaceRequest::Command(WindowCommand::SetInputRegion(region)) => {
                shown.region.replace(region);
                if let Some(objects) = shown.objects.borrow().as_ref() {
                    shown.tell_region(&objects.surface);
                    shown.tell_shade(objects);
                    objects.surface.commit();
                }
            }
            SurfaceRequest::Command(WindowCommand::SetBackgroundBlur(region)) => {
                shown.blur.replace(region);
                shown.change_blur(Blurred::change);
            }
            SurfaceRequest::Command(WindowCommand::Focus) if shown.toplevel.is_some() => {
                let surface = shown.surface();
                return surface.is_some_and(|surface| shown.shell.bring_to_front(surface));
            }
            SurfaceRequest::Command(WindowCommand::RequestAttention)
                if shown.toplevel.is_some() =>
            {
                let surface = shown.surface();
                return surface.is_some_and(|surface| shown.shell.point_to(surface));
            }
            SurfaceRequest::Command(command) if shown.toplevel.is_some() => {
                return shown.obey(command);
            }
            SurfaceRequest::Command(WindowCommand::MoveTo(output)) => return shown.go_to(output),
            SurfaceRequest::Title(title) => {
                let Some(own) = &shown.toplevel else {
                    return false;
                };
                let objects = shown.objects.borrow();
                let toplevel = objects.as_ref().and_then(|objects| match &objects.role {
                    Role::Toplevel { toplevel, .. } => Some(toplevel),
                    _ => None,
                });
                own.rename(toplevel, title);
            }
            SurfaceRequest::Icon(image) => {
                let objects = shown.objects.borrow();
                let Some(objects) = objects.as_ref() else {
                    return false;
                };
                let Role::Toplevel { toplevel, .. } = &objects.role else {
                    return false;
                };
                // The window has none before its first frame, which brings the icon.
                let shows = objects.drawn.get();
                if !shows && image.is_none() {
                    return false;
                }
                if !shown.shell.set_icon(toplevel, image) {
                    return false;
                }
                if shows {
                    objects.surface.commit();
                }
            }
            SurfaceRequest::Cursor(cursor) => {
                shown.cursor.set(cursor);
                shown.change_cursor();
            }
            SurfaceRequest::PointerLock(locks) => {
                shown.locks_pointer.set(locks);
                if let Some(objects) = shown.objects.borrow().as_ref() {
                    let mut seats = shown.shell.seats.borrow_mut();
                    seats.follow_pointer_lock(objects.key, shown);
                }
            }
            SurfaceRequest::CursorVisible(visible) => {
                shown.cursor_visible.set(visible);
                shown.change_cursor();
            }
            _ => return false,
        }
        true
    }

    /// Returns whether the window is maximized.
    pub(crate) fn maximized(&self) -> bool {
        let toplevel = self.0.toplevel.as_ref();
        toplevel.is_some_and(Toplevel::is_maximized)
    }

    /// Returns whether the window covers its screen.
    pub(crate) fn fullscreen(&self) -> bool {
        let toplevel = self.0.toplevel.as_ref();
        toplevel.is_some_and(Toplevel::is_fullscreen)
    }

    /// Returns the edges that touch another window or the edge of the screen.
    pub(crate) fn tiled(&self) -> TiledEdges {
        let toplevel = self.0.toplevel.as_ref();
        toplevel.map(Toplevel::tiled).unwrap_or_default()
    }

    /// Returns whether the compositor shows the window as the one that a person uses.
    pub(crate) fn active(&self) -> bool {
        let toplevel = self.0.toplevel.as_ref();
        toplevel.is_some_and(Toplevel::is_active)
    }

    /// Returns whether the compositor has yet to tell when to draw the next
    /// frame, which it may not do while the window is covered.
    pub(crate) fn is_blocked(&self) -> bool {
        self.0.is_blocked(Instant::now())
    }

    /// Asks for a frame.
    pub(crate) fn request_redraw(&self) {
        self.0.redraw.set(true);
    }

    /// Returns what asks for a frame while the window is there.
    pub(crate) fn redraw_handle(&self) -> Rc<dyn Fn()> {
        let shown: Weak<Shown> = Rc::downgrade(&self.0);
        Rc::new(move || {
            if let Some(shown) = shown.upgrade() {
                shown.redraw.set(true);
            }
        })
    }

    /// Creates what presents frames of `size` physical pixels with the renderer of
    /// `choice`.
    pub(crate) fn presenter(
        &self,
        choice: RendererChoice,
        size: (u32, u32),
        show_damage: bool,
    ) -> Result<Presenter, PlatformError> {
        let gpu = choice.wants_gpu(show_damage)?;
        #[cfg(feature = "gpu")]
        if let Some(explicit) = gpu {
            let target = Target::Wayland(Rc::clone(&self.0));
            let size = (size.0.max(1), size.1.max(1));
            if let Some(gpu) = GpuPath::new(target, size, explicit)? {
                return Ok(Presenter::Gpu(Box::new(gpu)));
            }
        }
        #[cfg(not(feature = "gpu"))]
        let _ = gpu;
        let presenter = ShmPresenter::new(&self.0, size, show_damage)?;
        Ok(Presenter::Shm(Box::new(presenter)))
    }

    /// Lets `watch` run for as long as the app does.
    pub(crate) fn keep(&self, watch: Watch) {
        self.0.shell.watches.borrow_mut().push(watch);
    }

    /// Lets the compositor run a drag that began in the window, and returns whether it
    /// was asked to.
    ///
    /// A drag with a pen is only offered, so it goes on in the app until the compositor
    /// takes it.
    pub(crate) fn start_drag(&self, out: &DragOut) -> bool {
        let shell = &self.0.shell;
        let Some(data) = &shell.data else {
            return false;
        };
        let press = shell.press.borrow().clone();
        if let Some(press) = press.filter(|press| press.by_pen.is_some()) {
            let seat = press.seat.data().copied();
            if press.by_pen == Some(PointerButton::Primary)
                && let (Some(seat), Some(surface)) = (seat, self.0.surface())
            {
                data.offer_drag(out, surface, seat, press.serial);
            }
            return false;
        }
        data.start_drag(out, |surface| self.0.name_of(surface).is_some())
    }

    /// Shows `icon` beside the pointer that drags.
    pub(crate) fn show_drag(&self, icon: &DragIcon) {
        if let Some(data) = &self.0.shell.data {
            data.show_drag(icon);
        }
    }

    /// Ends the drag that the compositor runs for the app.
    pub(crate) fn end_drag(&self) {
        if let Some(data) = &self.0.shell.data {
            data.end_drag();
        }
    }

    /// Opens the system's clipboard, or one in memory when there is none.
    pub(crate) fn clipboard(&self) -> Box<dyn Clipboard> {
        let core = || self.0.shell.data.as_ref().map(WaylandDataDevice::clipboard);
        crate::clipboard::open(core).unwrap_or_else(|| Box::new(MemoryClipboard::default()))
    }
}

/// Returns how many physical pixels `length` logical ones take at `scale`.
pub(super) fn physical(length: u32, scale: u32) -> u32 {
    let steps = u64::from(length) * u64::from(scale) + u64::from(SCALE_STEPS / 2);
    u32::try_from(steps / u64::from(SCALE_STEPS)).unwrap_or(u32::MAX)
}

/// Returns the size to ask for, with zero where the compositor fits the window
/// between two edges. Zero is an error anywhere else.
pub(super) fn wished(size: Size, anchor: Edges<bool>) -> (u32, u32) {
    let own = |length: f32| (length.round() as u32).max(1);
    (
        if anchor.left && anchor.right {
            0
        } else {
            own(size.width)
        },
        if anchor.top && anchor.bottom {
            0
        } else {
            own(size.height)
        },
    )
}

/// Returns the space that a window of `size` reserves, as the protocol counts
/// it.
pub(super) fn zone(layer: &LayerAttributes, size: Size) -> i32 {
    match layer.exclusive_zone {
        ExclusiveZone::Pixels(length) => i32::try_from(length).unwrap_or(i32::MAX),
        ExclusiveZone::Ignore => -1,
        ExclusiveZone::Auto => {
            let Edges {
                top,
                right,
                bottom,
                left,
            } = layer.anchor;
            let length = if top != bottom && left == right {
                size.height
            } else if left != right && top == bottom {
                size.width
            } else {
                0.0
            };
            length.round() as i32
        }
        _ => 0,
    }
}

fn anchor(anchor: Edges<bool>) -> Anchor {
    let mut edges = Anchor::empty();
    edges.set(Anchor::Top, anchor.top);
    edges.set(Anchor::Right, anchor.right);
    edges.set(Anchor::Bottom, anchor.bottom);
    edges.set(Anchor::Left, anchor.left);
    edges
}

fn level(layer: ShellLayer) -> Layer {
    match layer {
        ShellLayer::Background => Layer::Background,
        ShellLayer::Bottom => Layer::Bottom,
        ShellLayer::Top => Layer::Top,
        ShellLayer::Overlay => Layer::Overlay,
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, u64> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(window) = state.0.window(*key) else {
            return;
        };
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => window.configure.set(Some(Configure {
                serial,
                size: (width, height),
            })),
            zwlr_layer_surface_v1::Event::Closed => {
                window.closed.set(true);
                state.0.closes.set(true);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSurface, u64> for State {
    fn event(
        state: &mut Self,
        _: &WlSurface,
        event: wl_surface::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(window) = state.0.window(*key) else {
            return;
        };
        match event {
            wl_surface::Event::Enter { output } => window.entered.borrow_mut().push(output),
            wl_surface::Event::Leave { output } => {
                window.entered.borrow_mut().retain(|on| *on != output);
            }
            wl_surface::Event::PreferredBufferScale { factor } => {
                let objects = window.objects.borrow();
                if objects.as_ref().is_some_and(|one| one.fractional.is_none()) {
                    window.rescale(factor.clamp(1, 64).unsigned_abs() * SCALE_STEPS);
                }
                return;
            }
            _ => return,
        }
        window.follow_outputs();
        state.0.moved.set(true);
    }
}

impl Dispatch<WpFractionalScaleV1, u64> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && let Some(window) = state.0.window(*key)
        {
            window.rescale(scale);
        }
    }
}

/// Names a popup that opens once the compositor has seen its parent.
///
/// A window that the compositor took away meanwhile is nobody's parent, and a
/// popup without one ends the connection with its first commit. The news of it
/// comes before the answer to this.
struct Opens(u64);

impl Dispatch<WlCallback, Opens> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        Opens(key): &Opens,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. })
            && let Some(window) = state.0.window(*key)
            && !window.is_taken()
        {
            window.commit();
        }
    }
}

impl Dispatch<WlCallback, u64> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. })
            && let Some(window) = state.0.window(*key)
        {
            window.waits.set(false);
        }
    }
}

impl Dispatch<WpViewport, ()> for State {
    fn event(
        _: &mut Self,
        _: &WpViewport,
        _: wp_viewport::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
