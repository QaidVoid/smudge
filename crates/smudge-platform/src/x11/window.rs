//! One window and what the server says about it.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use smudge_core::clipboard::Clipboard;
use smudge_core::geometry::{PixelRect, Rect, Size};
use smudge_core::image::Image;
use smudge_core::window::{
    Capability, Cursor, OutputId, ShellLayer, SurfaceId, SurfaceRole, ToplevelKind,
    WindowAttributes, WindowLevel,
};
use web_time::Instant;
use x11rb::connection::Connection as _;
use x11rb::errors::ReplyOrIdError;
use x11rb::properties::{WmHints, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::present::{self, ConnectionExt as _};
use x11rb::protocol::sync::{self, ConnectionExt as _, Counter};
use x11rb::protocol::xinput::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, Colormap, ColormapAlloc,
    ConfigureNotifyEvent, ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, Gcontext,
    Gravity, PropMode, Window, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

use super::control::{Asked, Doubts, Standing};
#[cfg(feature = "gpu")]
use super::lent::LentWindow;
use super::look::Look;
use super::pace::Pace;
use super::popup::{Popup, Put};
use super::present::{Picture, X11Presenter};
#[cfg(feature = "a11y")]
use super::reader::Read;
use super::selection::X11Clipboard;
use super::{Shell, ime, input};
use crate::backend::monitors::Place;
use crate::backend::{BackendEvent, SurfaceInfo, SurfaceRequest};
use crate::color_scheme::Watch;
use crate::driver::opening_size;
use crate::driver::usable;
use crate::error::PlatformError;
#[cfg(feature = "gpu")]
use crate::gpu::{GpuPath, Target};
use crate::handle::PortalWindow;
use crate::present::Presenter;
#[cfg(not(feature = "gpu"))]
use crate::raw_handle::NumberedWindow;
use crate::renderer::RendererChoice;

/// The longest side of a window. The protocol counts places with 16 bits.
const LONGEST: f32 = 32767.0;

/// How many lost parts of a window are shown again one by one.
const PARTS: usize = 32;

/// What the server has for a window that is there.
pub(super) struct Objects {
    pub(super) window: Window,
    pub(super) gc: Gcontext,
    colormap: Option<Colormap>,
    /// Counts the sizes that the window has shown a frame of.
    counter: Option<Counter>,
    /// The window for the graphics driver and for dialog libraries.
    #[cfg(feature = "gpu")]
    lent: Arc<LentWindow>,
    /// The window for dialog libraries.
    #[cfg(not(feature = "gpu"))]
    lent: Option<Arc<NumberedWindow>>,
}

impl PortalWindow for Shown {
    fn portal_name(&self) -> Option<String> {
        if self.popup.is_some() {
            return self.parent.upgrade()?.portal_name();
        }
        Some(format!("x11:{:x}", self.id()?))
    }
}

/// A window as the run loop, its presenter and the server's events share it.
pub(crate) struct Shown {
    pub(super) shell: Rc<Shell>,
    pub(super) look: Look,
    /// Missing while the window is hidden.
    pub(super) objects: RefCell<Option<Objects>>,
    /// The last frame.
    pub(super) picture: RefCell<Option<Picture>>,
    /// What the window opens with the next time.
    pub(super) attributes: RefCell<WindowAttributes>,
    /// What of it no attribute names.
    pub(super) level: Cell<WindowLevel>,
    pub(super) listed: Cell<bool>,
    pub(super) region: RefCell<Option<Vec<Rect>>>,
    icon: RefCell<Option<Image>>,
    /// The window that it belongs to, if it is a dialog or a popup.
    pub(super) parent: Weak<Shown>,
    /// What it is beside its parent, if it is a popup.
    pub(super) popup: Option<Popup>,
    /// Where it was put last, if it is a surface of a desktop shell.
    pub(super) seated: Cell<Option<Put>>,
    /// Whether such a surface goes and comes back, because it has another layer.
    pub(super) reopens: Cell<bool>,
    /// Whether the window has been on the screen.
    pub(super) seen: Cell<bool>,
    /// Whether the window manager was asked to show it.
    pub(super) shows: Cell<bool>,
    /// Whether the app wants it to show.
    pub(super) visible: Cell<bool>,
    /// The size in physical pixels.
    size: Cell<(u32, u32)>,
    /// The number of physical pixels per logical pixel.
    pub(super) scale: Cell<f32>,
    /// Where the content starts on the desktop, in physical pixels.
    pub(super) corner: Cell<(i32, i32)>,
    /// How far the frame of the window manager reaches past the content, at the left,
    /// the right, the top and the bottom.
    pub(super) frame: Cell<[u32; 4]>,
    /// Whether the window manager put the window into one of its own.
    pub(super) framed: Cell<bool>,
    /// The monitor that it was on last.
    pub(super) on: Cell<Option<OutputId>>,
    pub(super) standing: Cell<Standing>,
    pub(super) asked: Cell<Asked>,
    pub(super) doubts: Cell<Doubts>,
    /// Whether it carries the mark of a window that wants attention.
    pub(super) urgent: Cell<bool>,
    /// Whether the size, the scale or the standing is another one than the app knows.
    pub(super) outdated: Cell<bool>,
    /// The same for the position.
    pub(super) moved: Cell<bool>,
    /// The scale that the app knows.
    told_scale: Cell<f32>,
    /// Whether the user or the server took the window away.
    closed: Cell<bool>,
    /// Whether a frame is asked for.
    redraw: Cell<bool>,
    /// When the next frame can start.
    pace: Pace,
    /// Whether the window manager took the window off the screen, as it does with one
    /// that is minimized.
    unmapped: Cell<bool>,
    /// Whether other windows cover this one whole.
    covered: Cell<bool>,
    /// The parts whose pixels the server lost.
    exposed: RefCell<Vec<PixelRect>>,
    /// Whether that needs a new frame, because the graphics card has the last one.
    #[cfg(feature = "gpu")]
    lost: Cell<bool>,
    /// The cursor over the window, whether it shows, and whether the server knows.
    cursor: Cell<Cursor>,
    cursor_visible: Cell<bool>,
    cursor_known: Cell<bool>,
    /// Where the caret of the text field is that takes composed text.
    field: Cell<Option<Rect>>,
    /// What the window manager wants to hear once the window has its next size, and
    /// then once it has shown a frame of that size.
    resize: Cell<Resize>,
    #[cfg(feature = "a11y")]
    pub(super) read: RefCell<Read>,
}

/// How far a window is with the size that the window manager waits for.
#[derive(Clone, Copy, Default)]
enum Resize {
    /// Nobody waits.
    #[default]
    Idle,
    /// The size comes next.
    Announced(i64),
    /// A frame of the size comes next.
    Due(i64),
}

/// What happened to a window since the run loop last looked.
pub(super) enum News {
    /// The user or the server closed it.
    Closed,
    /// The app hid it.
    Hides,
    /// The app shows it again.
    Shows,
    /// Something about it is another way now.
    Changed(BackendEvent),
}

impl Shown {
    /// Creates the window at the server, where nobody sees it before
    /// [`show`](Self::show).
    pub(super) fn open(&self) -> Result<(), ReplyOrIdError> {
        let shell = &self.shell;
        let connection = &shell.connection;
        let atoms = &shell.atoms;
        let attributes = self.attributes.borrow();
        let logical = opening_size(&attributes);
        let parent = self.parent.upgrade();
        let popup = self.popup.as_ref().zip(parent);
        let layer = self.layer();
        if layer.is_some() {
            self.on.set(self.first_monitor());
        }
        let seated = layer.as_ref().map(|layer| self.seat(layer));
        self.seated.set(seated);
        let is_popup = popup.is_some();
        let put = popup.map(|(popup, parent)| popup.put(&parent));
        let put = put.or(seated);
        let monitors = shell.monitors.borrow();
        let place = monitors.place(
            attributes.position,
            attributes.output,
            LogicalSize::new(logical.width.into(), logical.height.into()),
        );
        let place = match put {
            Some(put) => Some(PhysicalPosition::from(put.corner)),
            None => place.map(Place::physical),
        };
        let there = place.and_then(|place| monitors.under(place, PhysicalSize::new(1, 1)));
        let there = if seated.is_some() {
            self.on.get()
        } else {
            there
        };
        drop(monitors);
        let (scale, size) = match put {
            Some(put) => (put.scale, put.size),
            None => {
                let scale = shell.scale_on(there);
                (scale, pixels(logical, scale))
            }
        };
        let corner = place.map_or((0, 0), |place| (place.x, place.y));
        let within = |at: i32| at.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        let window = connection.generate_id()?;
        let mut look = CreateWindowAux::new()
            .bit_gravity(Gravity::NORTH_WEST)
            .border_pixel(0)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::STRUCTURE_NOTIFY
                    | EventMask::VISIBILITY_CHANGE
                    | EventMask::PROPERTY_CHANGE,
            );
        if is_popup {
            look = look.save_under(1);
        }
        let is_overlay = layer
            .as_ref()
            .is_some_and(|layer| layer.layer == ShellLayer::Overlay);
        if is_popup || is_overlay {
            look = look.override_redirect(1);
        }
        let own_colors = self.look.visual != shell.visual;
        let colormap = own_colors.then(|| connection.generate_id()).transpose()?;
        if let Some(colormap) = colormap {
            let visual = self.look.visual;
            connection.create_colormap(ColormapAlloc::NONE, colormap, shell.root, visual)?;
            look = look.colormap(colormap);
        }
        connection.create_window(
            self.look.depth,
            window,
            shell.root,
            within(corner.0),
            within(corner.1),
            size.0 as u16,
            size.1 as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            self.look.visual,
            &look,
        )?;
        let gc = connection.generate_id()?;
        let quiet = CreateGCAux::new().graphics_exposures(0);
        connection.create_gc(gc, window, &quiet)?;
        let mut protocols = vec![atoms.WM_DELETE_WINDOW, atoms._NET_WM_PING];
        let mut counter = None;
        if shell.counts {
            let own = connection.generate_id()?;
            connection.sync_create_counter(own, sync::Int64::default())?;
            let property = atoms._NET_WM_SYNC_REQUEST_COUNTER;
            let kind = AtomEnum::CARDINAL;
            connection.change_property32(PropMode::REPLACE, window, property, kind, &[own])?;
            protocols.push(atoms._NET_WM_SYNC_REQUEST);
            counter = Some(own);
        }
        let set = |property: u32, kind: u32, values: &[u32]| {
            connection.change_property32(PropMode::REPLACE, window, property, kind, values)
        };
        set(atoms.WM_PROTOCOLS, AtomEnum::ATOM.into(), &protocols)?;
        let kind = match &attributes.role {
            SurfaceRole::Layer(layer) => self.layer_type(layer),
            SurfaceRole::Toplevel(ToplevelKind::Dialog { .. }) => atoms._NET_WM_WINDOW_TYPE_DIALOG,
            SurfaceRole::Toplevel(ToplevelKind::Utility) => atoms._NET_WM_WINDOW_TYPE_UTILITY,
            SurfaceRole::Popup(place) if place.grab => atoms._NET_WM_WINDOW_TYPE_POPUP_MENU,
            SurfaceRole::Popup(_) => atoms._NET_WM_WINDOW_TYPE_TOOLTIP,
            _ => atoms._NET_WM_WINDOW_TYPE_NORMAL,
        };
        set(atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM.into(), &[kind])?;
        if let Some(machine) = &shell.machine {
            let text = AtomEnum::STRING;
            let name = AtomEnum::WM_CLIENT_MACHINE;
            connection.change_property8(PropMode::REPLACE, window, name, text, machine)?;
            let own = [std::process::id()];
            set(atoms._NET_WM_PID, AtomEnum::CARDINAL.into(), &own)?;
        }
        self.tell_class(window);
        self.tell_keyboard(window);
        let mut sizes = limits(&attributes, scale, size);
        sizes.position =
            place.map(|place| (WmSizeHintsSpecification::UserSpecified, place.x, place.y));
        sizes.set_normal_hints(connection, window)?;
        if !attributes.decorations || layer.is_some() {
            const DECORATIONS: u32 = 1 << 1;
            let name = atoms._MOTIF_WM_HINTS;
            set(name, name, &[DECORATIONS, 0, 0, 0, 0])?;
        }
        if shell.time.get() != x11rb::CURRENT_TIME {
            let time = [shell.time.get()];
            set(atoms._NET_WM_USER_TIME, AtomEnum::CARDINAL.into(), &time)?;
        }
        connection.xinput_xi_select_events(window, &[input::wanted()])?;
        if shell.paces {
            let id = connection.generate_id()?;
            let mask = present::EventMask::COMPLETE_NOTIFY;
            connection.present_select_input(id, window, mask)?;
        }
        shell.take_drags(window);
        self.objects.replace(Some(Objects {
            window,
            gc,
            colormap,
            counter,
            #[cfg(feature = "gpu")]
            lent: Arc::new(LentWindow::new(window, &shell.driver)),
            #[cfg(not(feature = "gpu"))]
            lent: NumberedWindow::new(window, shell.screen).map(Arc::new),
        }));
        self.name(&attributes.title);
        drop(attributes);
        self.scale.set(scale);
        self.told_scale.set(scale);
        self.size.set(size);
        self.corner.set(corner);
        self.on.set(there);
        self.tell_states(window);
        self.tell_parent(window);
        if let Some(put) = put {
            self.tell_shape(window, put);
        }
        if let (Some(layer), Some(put)) = (&layer, seated) {
            self.tell_strut(window, layer, put);
            self.tell_everywhere(window);
        }
        if self.region.borrow().is_some() {
            self.tell_region(window);
        }
        if let Some(icon) = &*self.icon.borrow() {
            self.set_icon(Some(icon));
        }
        for dialog in shell.dialogs_of(self) {
            if let Some(window) = dialog.id() {
                dialog.tell_parent(window);
            }
        }
        Ok(())
    }

    /// Asks for the window on the screen.
    pub(super) fn show(self: &Rc<Self>) {
        if let Some(window) = self.id() {
            if let Some(popup) = &self.popup {
                self.shows.set(true);
                let _ = self.shell.connection.map_window(window);
                if popup.is_menu() {
                    self.shell.add_menu(self);
                }
                return;
            }
            self.shows.set(true);
            self.shell.end_start(window);
            let _ = self.shell.connection.map_window(window);
            self.repeat_states(window);
        }
    }

    /// Takes the window away, with all that the server has for it.
    pub(super) fn hide(&self) {
        self.drop_picture();
        if let Some(objects) = self.objects.take() {
            drop(objects.lent);
            self.shell.forget(objects.window);
            if self.popup.is_some() {
                self.shell.follow_menus();
            }
            let connection = &self.shell.connection;
            let _ = connection.free_gc(objects.gc);
            let _ = connection.destroy_window(objects.window);
            if let Some(colormap) = objects.colormap {
                let _ = connection.free_colormap(colormap);
            }
            if let Some(counter) = objects.counter {
                let _ = connection.sync_destroy_counter(counter);
            }
        }
        for flag in [
            &self.outdated,
            &self.moved,
            &self.framed,
            &self.shows,
            &self.urgent,
            &self.closed,
            &self.redraw,
            &self.unmapped,
            &self.covered,
            &self.seen,
            #[cfg(feature = "gpu")]
            &self.lost,
            &self.cursor_known,
        ] {
            flag.set(false);
        }
        self.pace.reset();
        self.cursor.set(Cursor::Default);
        self.cursor_visible.set(true);
        self.exposed.take();
        self.resize.take();
        self.asked.take();
        self.doubts.take();
        self.frame.take();
        self.standing.take();
    }

    /// Returns what the server calls the window, while it is there.
    pub(super) fn id(&self) -> Option<Window> {
        self.objects.borrow().as_ref().map(|objects| objects.window)
    }

    /// Returns what lends the handles of the window, while it is there.
    #[cfg(feature = "gpu")]
    pub(crate) fn handles(&self) -> Option<Arc<LentWindow>> {
        let objects = self.objects.borrow();
        objects.as_ref().map(|objects| Arc::clone(&objects.lent))
    }

    /// Returns what lends the handles of the window, while it is there.
    #[cfg(not(feature = "gpu"))]
    fn handles(&self) -> Option<Arc<NumberedWindow>> {
        let objects = self.objects.borrow();
        objects.as_ref()?.lent.clone()
    }

    /// Returns the window for the graphics driver, once the server knows it.
    #[cfg(feature = "gpu")]
    pub(crate) fn for_driver(&self) -> Option<Arc<LentWindow>> {
        self.shell.connection.sync().ok()?;
        self.handles()
    }

    /// Returns whether what is behind the window shows through it.
    #[cfg(feature = "gpu")]
    pub(crate) fn is_see_through(&self) -> bool {
        Some(&self.look) == self.shell.translucent.as_ref()
    }

    /// Returns whether the server lost pixels since the last time that only a new frame
    /// brings back.
    #[cfg(feature = "gpu")]
    pub(crate) fn take_lost(&self) -> bool {
        self.lost.take()
    }

    /// Notes that a frame is on its way to the server, which tells when to draw the next
    /// one.
    #[cfg(feature = "gpu")]
    pub(crate) fn presented(&self) {
        self.await_next_frame();
        self.answer_resize();
    }

    /// Returns whether the server calls the window `id`.
    pub(super) fn is(&self, id: Window) -> bool {
        self.id() == Some(id)
    }

    /// Returns the size in physical pixels.
    pub(super) fn size(&self) -> (u32, u32) {
        self.size.get()
    }

    /// Returns the number of physical pixels per logical pixel.
    pub(super) fn scale(&self) -> f32 {
        self.scale.get()
    }

    /// Gives the window its cursor as the pointer comes over it the first time.
    pub(super) fn entered(&self) {
        if !self.cursor_known.replace(true) {
            self.change_cursor();
        }
    }

    /// Returns the point under the caret of the field that takes composed text, in
    /// physical pixels.
    pub(super) fn field_spot(&self) -> Option<(i16, i16)> {
        let field = self.field.get()?;
        Some(ime::spot(field, self.scale.get()))
    }

    /// Shows the cursor that the app wants, once the pointer has been over the window.
    pub(super) fn change_cursor(&self) {
        let Some(window) = self.id().filter(|_| self.cursor_known.get()) else {
            return;
        };
        let shell = &self.shell;
        let shows = self.cursor_visible.get() && shell.keeps_pointer() != Some(window);
        if let Some(cursor) = shell.cursor(shows.then_some(self.cursor.get())) {
            let look = ChangeWindowAttributesAux::new().cursor(cursor);
            let _ = shell.connection.change_window_attributes(window, &look);
        }
    }

    /// Describes the window as it is now. Its first frame waits until `hold`.
    pub(super) fn info(&self, hold: Option<Instant>) -> SurfaceInfo {
        let (size, scale) = usable(self.size.get(), self.scale.get());
        let mut info = SurfaceInfo::new(size, scale);
        info.ime_off_for_passwords = true;
        info.first_frame_hold = hold;
        info.output = self.output();
        info.geometry.position = self.position();
        info.geometry.maximized = self.standing.get().maximized;
        info.geometry.fullscreen = self.standing.get().fullscreen;
        info.geometry.resizable = self.attributes.borrow().resizable;
        info
    }

    /// Returns what the app has not heard of, one thing at a time.
    pub(super) fn news(&self) -> Option<News> {
        if self.closed.take() {
            return Some(News::Closed);
        }
        self.look_again();
        let shows = self.objects.borrow().is_some();
        if shows != self.visible.get() || shows && self.reopens.get() {
            return Some(if shows { News::Hides } else { News::Shows });
        }
        if !self.outdated.take() {
            let moved = self.moved.take();
            return moved.then(|| News::Changed(BackendEvent::Moved(self.position())));
        }
        let (size, scale) = usable(self.size.get(), self.scale.get());
        let maximized = self.standing.get().maximized;
        Some(News::Changed(if self.told_scale.replace(scale) == scale {
            BackendEvent::Configured {
                size,
                scale,
                maximized,
            }
        } else {
            self.moved.set(false);
            BackendEvent::Rescaled {
                size,
                scale,
                maximized,
                position: self.position(),
            }
        }))
    }

    /// Notes that the user or the server closed the window.
    pub(super) fn close(&self) {
        self.closed.set(true);
    }

    /// Takes the place and the size that the server says.
    pub(super) fn configured(&self, event: &ConfigureNotifyEvent) {
        let size = (event.width.into(), event.height.into());
        if self.size.replace(size) != size {
            self.outdated.set(true);
        }
        self.place_from(event);
        if let Resize::Announced(value) = self.resize.get() {
            self.resize.set(Resize::Due(value));
        }
    }

    /// Notes whether the window is on the screen.
    pub(super) fn set_mapped(&self, mapped: bool) {
        self.unmapped.set(!mapped);
    }

    /// Notes whether other windows cover this one whole.
    pub(super) fn set_covered(&self, covered: bool) {
        self.seen.set(true);
        self.covered.set(covered);
    }

    /// Notes that the server lost the part `rect`.
    pub(super) fn expose(&self, rect: PixelRect) {
        let mut exposed = self.exposed.borrow_mut();
        if let Some(last) = exposed.last_mut()
            && exposed_enough(last, rect)
        {
            *last = last.union(rect);
        } else if exposed.len() < PARTS {
            exposed.push(rect);
        } else {
            let all = exposed.drain(..).fold(rect, PixelRect::union);
            exposed.push(all);
        }
    }

    /// Shows again what the server lost.
    pub(super) fn repair_exposed(&self) {
        let mut exposed = std::mem::take(&mut *self.exposed.borrow_mut());
        #[cfg(feature = "gpu")]
        if !exposed.is_empty() && self.picture.borrow().is_none() {
            self.lost.set(true);
            self.redraw.set(true);
        }
        for rect in exposed.drain(..) {
            self.repair(rect);
        }
        self.exposed.replace(exposed);
    }

    /// Answers what the window manager asks of the window through `event`.
    pub(super) fn hear(&self, event: &ClientMessageEvent) {
        let atoms = &self.shell.atoms;
        let data = event.data.as_data32();
        if event.type_ != atoms.WM_PROTOCOLS || event.format != 32 {
            return;
        }
        if data[0] == atoms.WM_DELETE_WINDOW {
            self.close();
        } else if data[0] == atoms._NET_WM_SYNC_REQUEST {
            let value = u64::from(data[3]) << 32 | u64::from(data[2]);
            self.resize.set(Resize::Announced(value as i64));
        } else if data[0] == atoms._NET_WM_PING {
            let root = self.shell.root;
            let answer = ClientMessageEvent {
                window: root,
                ..*event
            };
            let mask = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
            let _ = self.shell.connection.send_event(false, root, mask, answer);
        }
    }

    /// Tells the window manager that the window shows a frame of its new size.
    pub(super) fn answer_resize(&self) {
        let Resize::Due(value) = self.resize.get() else {
            return;
        };
        self.resize.set(Resize::Idle);
        let objects = self.objects.borrow();
        if let Some(counter) = objects.as_ref().and_then(|objects| objects.counter) {
            let value = sync::Int64 {
                hi: (value >> 32) as i32,
                lo: value as u32,
            };
            let _ = self.shell.connection.sync_set_counter(counter, value);
        }
    }

    /// Answers the window manager for a window that draws no frame now, so that it
    /// waits for none.
    pub(super) fn answer_without_frame(&self) {
        if !self.redraw.get() || self.is_unseen() {
            self.answer_resize();
        }
    }

    /// Asks the server to tell when to draw again.
    pub(super) fn await_next_frame(&self) {
        let now = Instant::now();
        self.pace.rhythm.follow(self.refresh_rate(), now);
        if let Some(window) = self.id().filter(|_| self.shell.paces)
            && let Some(refresh) = self.pace.ask(now)
        {
            let connection = &self.shell.connection;
            let _ = connection.present_notify_msc(window, 0, refresh, 1, 0);
        }
    }

    /// Returns how often the monitor of the window shows a new picture, in thousandths
    /// of a hertz.
    fn refresh_rate(&self) -> Option<u32> {
        let monitors = self.shell.monitors.borrow();
        let (_, monitor) = monitors.find(self.on.get()?)?;
        monitor.refresh_rate
    }

    /// Notes that the server says that the monitor is at `refresh`.
    pub(super) fn ticked(&self, refresh: u64) {
        self.pace.hear(refresh, Instant::now());
    }

    /// Returns whether nobody can see the window.
    fn is_unseen(&self) -> bool {
        self.unmapped.get() || self.covered.get() || self.standing.get().hidden
    }

    /// Returns whether no other frame can be drawn at `now`, because the last one shows
    /// too short a time, the server still reads it or nobody sees the window.
    fn is_blocked(&self, now: Instant) -> bool {
        self.pace.is_early(now) || self.is_unseen() || self.is_read()
    }

    /// Returns whether a frame is asked for and can be drawn at `now`.
    fn draws(&self, now: Instant) -> bool {
        self.redraw.get() && !self.is_blocked(now)
    }

    /// Returns whether to draw a frame at `now`, which answers the wish for one.
    pub(super) fn take_redraw(&self, now: Instant) -> bool {
        let draws = self.draws(now) && self.redraw.take();
        if draws {
            self.pace.rhythm.begin(now);
        }
        draws
    }

    /// Returns when to draw the frame that is asked for, if only time holds it back.
    pub(super) fn next_frame(&self) -> Option<Instant> {
        let waits = self.redraw.get() && !self.is_unseen();
        self.read_until().or(self.pace.due()).filter(|_| waits)
    }

    /// Goes on without shared memory if a frame is asked for at `now` and the server
    /// has not read the last one for too long. It can have dropped the request.
    pub(super) fn wait_no_longer(&self, now: Instant) {
        if self.redraw.get() && self.read_until().is_some_and(|until| now >= until) {
            self.stop_sharing();
        }
    }

    /// Returns whether the run loop has something to do for the window at once.
    pub(super) fn is_busy(&self) -> bool {
        let shows = self.objects.borrow().is_some();
        let turns = shows != self.visible.get() || shows && self.reopens.get();
        self.draws(Instant::now())
            || turns
            || self.closed.get()
            || self.outdated.get()
            || self.moved.get()
    }

    /// Tells the window manager what the settings of a person can find the window by.
    pub(super) fn tell_class(&self, window: Window) {
        let attributes = self.attributes.borrow();
        let namespace = match &attributes.role {
            SurfaceRole::Layer(layer) if !layer.namespace.is_empty() => Some(&layer.namespace),
            _ => None,
        };
        let class = attributes.app_id.as_ref().or(namespace);
        if let (Some(name), Some(class)) = (namespace.or(class), class) {
            let [name, class] = [name, class].map(|name| name.replace('\0', ""));
            let class = format!("{name}\0{class}\0");
            let (property, text) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
            let (mode, class) = (PropMode::REPLACE, class.as_bytes());
            let connection = &self.shell.connection;
            let _ = connection.change_property8(mode, window, property, text, class);
        }
    }

    /// Tells the window manager whether to give the keyboard to the window.
    pub(super) fn tell_keyboard(&self, window: Window) {
        let hints = WmHints {
            input: Some(self.accepts_keys()),
            ..WmHints::new()
        };
        let _ = hints.set(&self.shell.connection, window);
    }

    /// Shows `title` in the frame and in the lists of windows.
    fn name(&self, title: &str) {
        let Some(window) = self.id() else {
            return;
        };
        let title = title.replace('\0', "");
        let shell = &self.shell;
        let text = shell.atoms.UTF8_STRING;
        for name in [shell.atoms._NET_WM_NAME, AtomEnum::WM_NAME.into()] {
            let title = title.as_bytes();
            let mode = PropMode::REPLACE;
            let _ = shell
                .connection
                .change_property8(mode, window, name, text, title);
        }
    }
}

/// Returns whether `last` and `rect` together are no more pixels than the two.
fn exposed_enough(last: &PixelRect, rect: PixelRect) -> bool {
    last.union(rect).area() <= last.area() + rect.area()
}

/// Returns `size` in whole physical pixels, as the protocol takes it.
pub(super) fn pixels(size: Size, scale: f32) -> (u32, u32) {
    let along = |length: f32| (length * scale).round().clamp(1.0, LONGEST) as u32;
    (along(size.width), along(size.height))
}

/// Returns what the window manager hears of the sizes that a window can have, which
/// has `size` physical pixels now.
pub(super) fn limits(attributes: &WindowAttributes, scale: f32, size: (u32, u32)) -> WmSizeHints {
    let whole = |(width, height): (u32, u32)| (width as i32, height as i32);
    let is_layer = matches!(attributes.role, SurfaceRole::Layer(_));
    let (least, most) = if attributes.resizable && !is_layer {
        let limit = |size: Option<Size>| size.map(|size| pixels(size, scale));
        (limit(attributes.min_size), limit(attributes.max_size))
    } else {
        (Some(size), Some(size))
    };
    let (width, height) = whole(size);
    WmSizeHints {
        size: Some((WmSizeHintsSpecification::ProgramSpecified, width, height)),
        min_size: least.map(whole),
        max_size: most.map(|most| {
            let least = least.unwrap_or_default();
            whole((most.0.max(least.0), most.1.max(least.1)))
        }),
        ..WmSizeHints::new()
    }
}

/// The backend's side of a window.
pub(crate) struct X11Window(pub(super) Rc<Shown>);

impl Drop for X11Window {
    fn drop(&mut self) {
        self.0.hide();
    }
}

impl X11Window {
    /// Creates a window with `attributes`, which nobody sees until it opens. A dialog
    /// belongs to `parent`, and so does a `popup`.
    pub(super) fn new(
        shell: &Rc<Shell>,
        attributes: &WindowAttributes,
        parent: Option<&Rc<Shown>>,
        popup: Option<Popup>,
    ) -> X11Window {
        let dialog = matches!(
            attributes.role,
            SurfaceRole::Toplevel(ToplevelKind::Dialog { .. })
        );
        let parent = parent.filter(|_| dialog || popup.is_some());
        let is_part = popup.is_some() || matches!(attributes.role, SurfaceRole::Layer(_));
        let clear = shell
            .translucent
            .filter(|_| shell.composited.get() && (attributes.transparent || is_part));
        let shown = Rc::new(Shown {
            shell: Rc::clone(shell),
            look: clear.unwrap_or(shell.look),
            objects: RefCell::default(),
            picture: RefCell::default(),
            attributes: RefCell::new(attributes.clone()),
            level: Cell::default(),
            listed: Cell::new(true),
            region: RefCell::default(),
            icon: RefCell::new(attributes.icon.clone()),
            parent: parent.map(Rc::downgrade).unwrap_or_default(),
            popup,
            seated: Cell::default(),
            reopens: Cell::default(),
            seen: Cell::default(),
            shows: Cell::default(),
            visible: Cell::new(attributes.visible),
            size: Cell::default(),
            scale: Cell::new(1.0),
            corner: Cell::default(),
            frame: Cell::default(),
            framed: Cell::default(),
            on: Cell::default(),
            standing: Cell::default(),
            asked: Cell::default(),
            doubts: Cell::default(),
            urgent: Cell::default(),
            outdated: Cell::default(),
            moved: Cell::default(),
            told_scale: Cell::new(1.0),
            closed: Cell::default(),
            redraw: Cell::default(),
            pace: Pace::default(),
            unmapped: Cell::default(),
            covered: Cell::default(),
            exposed: RefCell::default(),
            #[cfg(feature = "gpu")]
            lost: Cell::default(),
            cursor: Cell::default(),
            cursor_visible: Cell::new(true),
            cursor_known: Cell::default(),
            field: Cell::default(),
            resize: Cell::default(),
            #[cfg(feature = "a11y")]
            read: RefCell::default(),
        });
        let mut windows = shell.windows.borrow_mut();
        windows.retain(|window| window.strong_count() > 0);
        windows.push(Rc::downgrade(&shown));
        X11Window(shown)
    }

    /// Carries out `request`, and returns whether the window took it.
    pub(crate) fn request(&mut self, request: SurfaceRequest<'_>) -> bool {
        let shown = &self.0;
        match request {
            SurfaceRequest::Show => shown.show(),
            SurfaceRequest::Title(title) => {
                shown.name(title);
                title.clone_into(&mut shown.attributes.borrow_mut().title);
            }
            SurfaceRequest::Icon(icon) => {
                shown.set_icon(icon);
                shown.icon.replace(icon.cloned());
            }
            SurfaceRequest::Command(command) => return shown.command(&command),
            SurfaceRequest::Cursor(cursor) => {
                shown.cursor.set(cursor);
                shown.change_cursor();
            }
            SurfaceRequest::CursorVisible(visible) => {
                shown.cursor_visible.set(visible);
                shown.change_cursor();
            }
            SurfaceRequest::PointerLock(locked) => {
                let Some(window) = shown.id() else {
                    return false;
                };
                shown.shell.lock_pointer(window, locked);
            }
            SurfaceRequest::ImeArea(area) => shown.field.set(Some(area)),
            SurfaceRequest::ImeAllowed(false) => {
                shown.field.set(None);
                if let Some(window) = shown.id() {
                    shown.shell.end_composition(window);
                }
            }
            SurfaceRequest::ImeAllowed(true) | SurfaceRequest::ImePurpose(_) => {}
            _ => return false,
        }
        true
    }

    /// Returns what the windows of this backend can do.
    pub(crate) fn capabilities(&self) -> Vec<Capability> {
        self.0.shell.capabilities()
    }

    /// Returns whether the window is maximized.
    pub(crate) fn maximized(&self) -> bool {
        self.0.standing.get().maximized
    }

    /// Returns whether the window covers a whole monitor.
    pub(crate) fn fullscreen(&self) -> bool {
        self.0.standing.get().fullscreen
    }

    /// Returns whether the window has the input focus.
    pub(crate) fn focused(&self) -> bool {
        let keyboard = self.0.shell.keyboard.borrow();
        keyboard.over.is_some_and(|window| self.0.is(window))
    }

    /// Returns whether the next frame waits for the server.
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
            let target = Target::X11(Rc::clone(&self.0));
            let size = (size.0.max(1), size.1.max(1));
            if let Some(gpu) = GpuPath::new(target, size, explicit)? {
                self.0.drop_picture();
                return Ok(Presenter::Gpu(Box::new(gpu)));
            }
        }
        #[cfg(not(feature = "gpu"))]
        let _ = gpu;
        let presenter = X11Presenter::new(&self.0, size, show_damage)?;
        Ok(Presenter::X11(Box::new(presenter)))
    }

    /// Lends the handles of the window to the code of `surface` while it is there.
    pub(crate) fn lend_handles(&self, surface: SurfaceId) {
        let named: Rc<dyn PortalWindow> = Rc::<Shown>::clone(&self.0);
        crate::handle::names(surface, Rc::downgrade(&named));
        if let Some(handles) = self.0.handles() {
            let handles = Arc::downgrade(&handles);
            crate::handle::opened(surface, handles);
        }
    }

    /// Lets `watch` run for as long as the app does.
    pub(crate) fn keep(&self, watch: Watch) {
        self.0.shell.watches.borrow_mut().push(watch);
    }

    /// Opens the clipboard of the server.
    pub(crate) fn clipboard(&self) -> Box<dyn Clipboard> {
        Box::new(X11Clipboard::new(&self.0.shell))
    }
}
