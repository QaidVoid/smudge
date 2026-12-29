//! What an app and the window manager change about a window.

use dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::window::{
    OutputId, ResizeEdge, ShellLayer, SurfaceRole, ToplevelKind, WindowCommand, WindowLevel,
};
use x11rb::NONE;
use x11rb::properties::WmHints;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xinput::ConnectionExt as _;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClipOrdering, ConfigureNotifyEvent, ConfigureWindowAux, ConnectionExt as _,
    InputFocus, PropMode, Rectangle, Timestamp, Window,
};
use x11rb::wrapper::ConnectionExt as _;

use super::Shell;
use super::window::{Shown, limits, pixels};
use crate::backend::desktop_position;
use crate::driver::{opening_size, opens_so};
use crate::icon::square;

/// How many states of a window are read, which any program can write.
const STATES: u32 = 64;

/// The longest side of an icon. A list of windows shows none that is larger, and all
/// its pixels go to the server in one request.
const ICON: u32 = 256;

/// The side of the icon that is there beside a larger one.
const SMALL_ICON: u32 = 48;

/// How many parts of a window can take clicks apart from each other.
const PARTS: usize = 1024;

/// What the window manager calls the changes of a state.
const REMOVE: u32 = 0;
const ADD: u32 = 1;

/// Who asks the window manager, which is an app and no pager.
const APP: u32 = 1;

/// What the window manager made of a window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Standing {
    pub(super) maximized: bool,
    pub(super) fullscreen: bool,
    pub(super) hidden: bool,
}

/// What the app asked of a window that the window manager has not done yet. A window
/// that hides before that still comes back that way.
#[derive(Clone, Copy, Default)]
pub(super) struct Asked {
    maximized: Option<bool>,
    fullscreen: Option<bool>,
}

/// What of a window has to be read again at the server.
#[derive(Clone, Copy, Default)]
pub(super) struct Doubts {
    pub(super) states: bool,
    pub(super) frame: bool,
    pub(super) corner: bool,
}

/// A button or a finger that is down.
#[derive(Clone, Copy)]
pub(super) struct Press {
    pub(super) window: Window,
    pub(super) device: u16,
    /// The number of the button, or 0 for a finger.
    pub(super) button: u32,
    /// Where it is on the desktop now.
    pub(super) at: (i32, i32),
}

impl Shell {
    /// Notes that the pointer which holds a button down is at the place `at` of the
    /// desktop.
    pub(super) fn move_press(&self, device: u16, at: (i32, i32)) {
        if let Some(press) = self.press.get().filter(|press| press.device == device) {
            self.press.set(Some(Press { at, ..press }));
        }
    }

    /// Lets go of the pointer, so that the window manager can take it.
    fn let_go(&self, press: Press) {
        self.press.set(None);
        let time: Timestamp = self.time.get();
        let _ = self.connection.xinput_xi_ungrab_device(time, press.device);
    }
}

impl Shown {
    /// Carries out `command`, and returns whether the window took it.
    pub(super) fn command(&self, command: &WindowCommand) -> bool {
        match command {
            WindowCommand::SetSize(size) if !size.width.is_finite() || !size.height.is_finite() => {
                return false;
            }
            WindowCommand::MoveTo(output)
                if self.shell.monitors.borrow().find(*output).is_none() =>
            {
                return false;
            }
            _ => {}
        }
        let before = self.layer();
        if before.is_some() && !fits_layer(command) {
            return false;
        }
        let is_known = opens_so(&mut self.attributes.borrow_mut(), command);
        match command {
            WindowCommand::SetVisible(visible) => self.visible.set(*visible),
            WindowCommand::SetLevel(level) => self.level.set(*level),
            WindowCommand::SetTaskbar(listed) => self.listed.set(*listed),
            WindowCommand::SetInputRegion(region) => {
                self.region.replace(region.clone());
            }
            _ => {}
        }
        let Some(window) = self.id() else {
            return is_known
                || matches!(
                    command,
                    WindowCommand::SetLevel(_)
                        | WindowCommand::SetTaskbar(_)
                        | WindowCommand::SetInputRegion(_)
                );
        };
        let shell = &*self.shell;
        let atoms = &shell.atoms;
        match command {
            WindowCommand::SetLayer(_) => {
                if let Some(before) = &before {
                    self.sit(window, before);
                }
            }
            WindowCommand::MoveTo(output) if before.is_some() => {
                self.on.set(Some(*output));
                self.outdated.set(true);
                self.arrange(window);
            }
            WindowCommand::Move => return self.drag(window, None),
            WindowCommand::Resize(edge) => return self.drag(window, Some(*edge)),
            WindowCommand::ShowMenu(at) => return self.show_menu(window, *at),
            WindowCommand::ToggleMaximize => {
                let maximized = self.attributes.borrow().maximized;
                let states = [
                    atoms._NET_WM_STATE_MAXIMIZED_VERT,
                    atoms._NET_WM_STATE_MAXIMIZED_HORZ,
                ];
                self.asked.set(Asked {
                    maximized: Some(maximized),
                    ..self.asked.get()
                });
                self.change_state(window, maximized, states);
            }
            WindowCommand::SetFullscreen(covers) => {
                self.asked.set(Asked {
                    fullscreen: Some(*covers),
                    ..self.asked.get()
                });
                self.cover(window, *covers);
            }
            WindowCommand::Minimize => {
                const ICONIC: u32 = 3;
                shell.ask_manager(window, atoms.WM_CHANGE_STATE, [ICONIC, 0, 0, 0, 0]);
            }
            WindowCommand::Focus => {
                let time = shell.time.get();
                if shell.has(atoms._NET_ACTIVE_WINDOW) {
                    let data = [APP, time, 0, 0, 0];
                    shell.ask_manager(window, atoms._NET_ACTIVE_WINDOW, data);
                } else {
                    let connection = &shell.connection;
                    let _ = connection.set_input_focus(InputFocus::PARENT, window, time);
                }
            }
            WindowCommand::RequestAttention => {
                if shell.has(atoms._NET_WM_STATE_DEMANDS_ATTENTION) {
                    let state = [atoms._NET_WM_STATE_DEMANDS_ATTENTION, NONE];
                    self.change_state(window, true, state);
                } else {
                    self.set_urgent(window, true);
                }
            }
            WindowCommand::SetSize(_) => {
                let size = pixels(opening_size(&self.attributes.borrow()), self.scale());
                self.resize_to(window, size);
            }
            WindowCommand::SetMinSize(_)
            | WindowCommand::SetMaxSize(_)
            | WindowCommand::SetResizable(_) => self.tell_limits(window, self.size()),
            WindowCommand::SetPosition(at) => {
                let monitors = shell.monitors.borrow();
                let there = monitors.place(Some(*at), None, LogicalSize::default());
                let there = there.map_or_else(
                    || {
                        let scale = self.scale();
                        PhysicalPosition::new((at.x * scale) as i32, (at.y * scale) as i32)
                    },
                    |place| place.physical(),
                );
                self.move_to(window, there);
            }
            WindowCommand::MoveTo(output) => self.change_monitor(window, *output),
            WindowCommand::SetLevel(level) => {
                let (above, below) = (atoms._NET_WM_STATE_ABOVE, atoms._NET_WM_STATE_BELOW);
                let is = |other| *level == other;
                self.change_state(window, is(WindowLevel::AlwaysOnTop), [above, NONE]);
                self.change_state(window, is(WindowLevel::AlwaysOnBottom), [below, NONE]);
            }
            WindowCommand::SetTaskbar(listed) => {
                let states = [
                    atoms._NET_WM_STATE_SKIP_TASKBAR,
                    atoms._NET_WM_STATE_SKIP_PAGER,
                ];
                self.change_state(window, !listed, states);
            }
            WindowCommand::SetInputRegion(_) => self.tell_region(window),
            WindowCommand::SetVisible(_) => {}
            _ => return false,
        }
        true
    }

    /// Asks the window manager for `states` of the window, or to end them. Before the
    /// window shows, a property says how it starts.
    fn change_state(&self, window: Window, has: bool, [first, second]: [Atom; 2]) {
        if !self.shows.get() {
            return self.tell_states(window);
        }
        let name = self.shell.atoms._NET_WM_STATE;
        let change = if has { ADD } else { REMOVE };
        let data = [change, first, second, APP, 0];
        self.shell.ask_manager(window, name, data);
    }

    fn cover(&self, window: Window, covers: bool) {
        let state = self.shell.atoms._NET_WM_STATE_FULLSCREEN;
        self.change_state(window, covers, [state, NONE]);
    }

    /// Returns the states that the app wants the window to start with.
    fn wanted_states(&self) -> Vec<Atom> {
        let atoms = &self.shell.atoms;
        let attributes = self.attributes.borrow();
        let modal = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
        let (level, unlisted) = (self.level.get(), !self.listed.get());
        if let SurfaceRole::Layer(layer) = &attributes.role {
            let mut states = vec![
                atoms._NET_WM_STATE_STICKY,
                atoms._NET_WM_STATE_SKIP_TASKBAR,
                atoms._NET_WM_STATE_SKIP_PAGER,
            ];
            states.extend((layer.layer == ShellLayer::Bottom).then_some(atoms._NET_WM_STATE_BELOW));
            return states;
        }
        let states = [
            (attributes.maximized, atoms._NET_WM_STATE_MAXIMIZED_VERT),
            (attributes.maximized, atoms._NET_WM_STATE_MAXIMIZED_HORZ),
            (attributes.fullscreen, atoms._NET_WM_STATE_FULLSCREEN),
            (attributes.role == modal, atoms._NET_WM_STATE_MODAL),
            (level == WindowLevel::AlwaysOnTop, atoms._NET_WM_STATE_ABOVE),
            (
                level == WindowLevel::AlwaysOnBottom,
                atoms._NET_WM_STATE_BELOW,
            ),
            (unlisted, atoms._NET_WM_STATE_SKIP_TASKBAR),
            (unlisted, atoms._NET_WM_STATE_SKIP_PAGER),
        ];
        let states = states.into_iter();
        states.filter_map(|(is, name)| is.then_some(name)).collect()
    }

    /// Tells the window manager how the window starts, which nobody manages yet.
    pub(super) fn tell_states(&self, window: Window) {
        let _ = self.shell.connection.change_property32(
            PropMode::REPLACE,
            window,
            self.shell.atoms._NET_WM_STATE,
            AtomEnum::ATOM,
            &self.wanted_states(),
        );
    }

    /// Asks once more for how the window starts, now that somebody manages it. Some
    /// window managers empty the property as they take a window.
    pub(super) fn repeat_states(&self, window: Window) {
        let attributes = self.attributes.borrow();
        self.asked.set(Asked {
            maximized: attributes.maximized.then_some(true),
            fullscreen: attributes.fullscreen.then_some(true),
        });
        drop(attributes);
        for states in self.wanted_states().chunks(2) {
            let second = states.get(1).copied().unwrap_or(NONE);
            self.change_state(window, true, [states[0], second]);
        }
    }

    /// Tells the window manager which window this one belongs to.
    pub(super) fn tell_parent(&self, window: Window) {
        if let Some(parent) = self.parent.upgrade().and_then(|parent| parent.id()) {
            let (name, kind) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
            let mode = PropMode::REPLACE;
            let connection = &self.shell.connection;
            let _ = connection.change_property32(mode, window, name, kind, &[parent]);
        }
    }

    /// Lets the window manager move the window with what is pressed in it, or drag its
    /// `edge`. Returns whether something is pressed.
    fn drag(&self, window: Window, edge: Option<ResizeEdge>) -> bool {
        let shell = &self.shell;
        let name = shell.atoms._NET_WM_MOVERESIZE;
        let press = shell.press.get().filter(|press| press.window == window);
        let Some(press) = press.filter(|_| shell.has(name)) else {
            return false;
        };
        let way = match edge {
            Some(ResizeEdge::NorthWest) => 0,
            Some(ResizeEdge::North) => 1,
            Some(ResizeEdge::NorthEast) => 2,
            Some(ResizeEdge::East) => 3,
            Some(ResizeEdge::SouthEast) => 4,
            Some(ResizeEdge::South) => 5,
            Some(ResizeEdge::SouthWest) => 6,
            Some(ResizeEdge::West) => 7,
            None => 8,
        };
        shell.let_go(press);
        let (x, y) = press.at;
        let place = [x, y].map(i32::cast_unsigned);
        let data = [place[0], place[1], way, press.button, APP];
        shell.ask_manager(window, name, data);
        true
    }

    /// Shows the menu of the window manager at the place `at` of the window.
    fn show_menu(&self, window: Window, at: Point) -> bool {
        let shell = &self.shell;
        let name = shell.atoms._GTK_SHOW_WINDOW_MENU;
        let press = shell.press.get().filter(|press| press.window == window);
        if !shell.has(name) {
            return false;
        }
        let device = press.map_or(0, |press| press.device);
        if let Some(press) = press {
            shell.let_go(press);
        }
        let (corner, scale) = (self.corner.get(), self.scale());
        let along = |start: i32, by: f32| start.saturating_add((by * scale) as i32);
        let place = [along(corner.0, at.x), along(corner.1, at.y)].map(i32::cast_unsigned);
        shell.ask_manager(window, name, [device.into(), place[0], place[1], 0, 0]);
        true
    }

    /// Asks for `size` physical pixels.
    fn resize_to(&self, window: Window, size: (u32, u32)) {
        if !self.attributes.borrow().resizable {
            self.tell_limits(window, size);
        }
        let size = ConfigureWindowAux::new().width(size.0).height(size.1);
        let _ = self.shell.connection.configure_window(window, &size);
    }

    /// Asks for the place `at` of the desktop for the frame of the window.
    fn move_to(&self, window: Window, at: PhysicalPosition<i32>) {
        let place = ConfigureWindowAux::new().x(at.x).y(at.y);
        let _ = self.shell.connection.configure_window(window, &place);
    }

    /// Moves the window to the middle of the monitor `output`.
    fn change_monitor(&self, window: Window, output: OutputId) {
        let monitors = self.shell.monitors.borrow();
        let Some((_, monitor)) = monitors.find(output) else {
            return;
        };
        let (width, height) = self.outer_size();
        let size = PhysicalSize::new(width, height).to_logical(self.scale().into());
        let place = monitor.middle(size).physical();
        // A window that covers a monitor stays there, so it lets go of the old one first.
        let covers = self.attributes.borrow().fullscreen;
        if covers {
            self.cover(window, false);
        }
        self.move_to(window, place);
        if covers {
            self.cover(window, true);
        }
    }

    /// Tells the window manager which sizes the window can have, while it has `size`
    /// physical pixels.
    pub(super) fn tell_limits(&self, window: Window, size: (u32, u32)) {
        let limits = limits(&self.attributes.borrow(), self.scale(), size);
        let _ = limits.set_normal_hints(&self.shell.connection, window);
    }

    /// Tells the server which parts of the window take clicks.
    pub(super) fn tell_region(&self, window: Window) {
        let shell = &self.shell;
        if !shell.shapes {
            return;
        }
        let connection = &shell.connection;
        let (set, input) = (shape::SO::SET, shape::SK::INPUT);
        let _ = match &*self.region.borrow() {
            None => connection.shape_mask(set, input, window, 0, 0, NONE),
            Some(parts) => {
                let parts = parts.iter().take(PARTS);
                let parts: Vec<_> = parts
                    .filter_map(|part| rectangle(*part, self.scale()))
                    .collect();
                let order = ClipOrdering::UNSORTED;
                connection.shape_rectangles(set, input, order, window, 0, 0, &parts)
            }
        };
    }

    /// Shows `image` for the window in the lists of windows, or none.
    pub(super) fn set_icon(&self, image: Option<&Image>) {
        let Some(window) = self.id() else {
            return;
        };
        let connection = &self.shell.connection;
        let name = self.shell.atoms._NET_WM_ICON;
        let Some(image) = image else {
            let _ = connection.delete_property(window, name);
            return;
        };
        let side = image.width().max(image.height()).min(ICON);
        let mut words = Vec::new();
        for side in [Some(side), (side > SMALL_ICON).then_some(SMALL_ICON)] {
            let Some(side) = side.filter(|side| *side > 0) else {
                continue;
            };
            words.extend([side, side]);
            words.extend(square(image, side).into_iter().map(straight));
        }
        let kind = AtomEnum::CARDINAL;
        let _ = connection.change_property32(PropMode::REPLACE, window, name, kind, &words);
    }

    /// Marks the window as one that wants the attention of the person, or ends that.
    fn set_urgent(&self, window: Window, urgent: bool) {
        self.urgent.set(urgent);
        let hints = WmHints {
            input: Some(self.accepts_keys()),
            urgent,
            ..WmHints::new()
        };
        let _ = hints.set(&self.shell.connection, window);
    }

    /// Notes that the person turned to the window.
    pub(super) fn heeded(&self) {
        if let Some(window) = self.id().filter(|_| self.urgent.get()) {
            self.set_urgent(window, false);
        }
    }

    /// Notes that somebody changed the property `name` of the window.
    pub(super) fn property_changed(&self, name: Atom) {
        let atoms = &self.shell.atoms;
        let mut doubts = self.doubts.get();
        if name == atoms._NET_WM_STATE {
            doubts.states = true;
        } else if name == atoms._NET_FRAME_EXTENTS {
            doubts.frame = true;
        }
        self.doubts.set(doubts);
    }

    /// Reads what somebody changed about the window, and fits it to the monitor that it
    /// is on now.
    pub(super) fn look_again(&self) {
        let Some(window) = self.id() else {
            return;
        };
        let doubts = self.doubts.take();
        if doubts.states {
            self.read_states(window);
        }
        let is_moved = doubts.corner && self.read_corner(window);
        if doubts.frame {
            self.read_frame(window);
        }
        if is_moved {
            self.follow_monitor(window);
        }
    }

    fn read_states(&self, window: Window) {
        let atoms = &self.shell.atoms;
        let connection = &self.shell.connection;
        let (name, kind) = (atoms._NET_WM_STATE, AtomEnum::ATOM);
        let sent = connection.get_property(false, window, name, kind, 0, STATES);
        let Some(states) = sent.ok().and_then(|sent| sent.reply().ok()) else {
            return;
        };
        let states: Vec<Atom> = states.value32().into_iter().flatten().collect();
        let has = |state: Atom| states.contains(&state);
        let now = Standing {
            maximized: has(atoms._NET_WM_STATE_MAXIMIZED_VERT)
                && has(atoms._NET_WM_STATE_MAXIMIZED_HORZ),
            fullscreen: has(atoms._NET_WM_STATE_FULLSCREEN),
            hidden: has(atoms._NET_WM_STATE_HIDDEN),
        };
        let mut asked = self.asked.get();
        asked.maximized.take_if(|wish| *wish == now.maximized);
        asked.fullscreen.take_if(|wish| *wish == now.fullscreen);
        self.asked.set(asked);
        let mut attributes = self.attributes.borrow_mut();
        attributes.maximized = asked.maximized.unwrap_or(now.maximized);
        attributes.fullscreen = asked.fullscreen.unwrap_or(now.fullscreen);
        let before = self.standing.replace(now);
        if before == now {
            return;
        }
        self.outdated.set(true);
        if before.fullscreen != now.fullscreen {
            let (name, kind) = (atoms._NET_WM_BYPASS_COMPOSITOR, AtomEnum::CARDINAL);
            let wish = [u32::from(now.fullscreen)];
            let _ = connection.change_property32(PropMode::REPLACE, window, name, kind, &wish);
        }
    }

    /// Reads where the window is, and returns whether it is in another place than
    /// before.
    fn read_corner(&self, window: Window) -> bool {
        let shell = &self.shell;
        let sent = shell
            .connection
            .translate_coordinates(window, shell.root, 0, 0);
        let Some(place) = sent.ok().and_then(|sent| sent.reply().ok()) else {
            return false;
        };
        self.set_corner((place.dst_x.into(), place.dst_y.into()))
    }

    fn read_frame(&self, window: Window) {
        let shell = &self.shell;
        let (name, kind) = (shell.atoms._NET_FRAME_EXTENTS, AtomEnum::CARDINAL);
        let sent = shell
            .connection
            .get_property(false, window, name, kind, 0, 4);
        let Some(frame) = sent.ok().and_then(|sent| sent.reply().ok()) else {
            return;
        };
        let mut edges = frame.value32().into_iter().flatten();
        let frame = [(); 4].map(|()| edges.next().unwrap_or(0).min(u16::MAX.into()));
        if self.frame.replace(frame) != frame {
            self.moved.set(true);
        }
    }

    /// Notes that the content of the window starts at `corner`, and returns whether
    /// that is another place.
    fn set_corner(&self, corner: (i32, i32)) -> bool {
        let is_moved = self.corner.replace(corner) != corner;
        self.moved.set(self.moved.get() || is_moved);
        is_moved
    }

    /// Takes the place and the size that the server says.
    ///
    /// The place counts from the frame that a window manager put around the window,
    /// unless the window manager itself sent the event.
    pub(super) fn place_from(&self, event: &ConfigureNotifyEvent) {
        let is_sent = event.response_type & 0x80 != 0;
        let mut doubts = self.doubts.get();
        if is_sent || !self.framed.get() {
            let place = (event.x.into(), event.y.into());
            doubts.corner |= place != self.corner.get();
        } else {
            doubts.corner = true;
        }
        self.doubts.set(doubts);
    }

    /// Returns the size of the window with its frame.
    fn outer_size(&self) -> (u32, u32) {
        let [left, right, top, bottom] = self.frame.get();
        let (width, height) = self.size();
        (
            width.saturating_add(left + right),
            height.saturating_add(top + bottom),
        )
    }

    /// Returns where the frame of the window is on the desktop, in logical pixels.
    pub(super) fn position(&self) -> Option<Point> {
        let [left, _, top, _] = self.frame.get().map(u32::cast_signed);
        let (x, y) = self.corner.get();
        let corner = PhysicalPosition::new(x.saturating_sub(left), y.saturating_sub(top));
        desktop_position(corner, self.scale())
    }

    /// Returns the monitor that shows most of the window.
    pub(super) fn output(&self) -> Option<OutputId> {
        let (corner, size) = (self.corner.get(), self.size());
        let corner = PhysicalPosition::new(corner.0, corner.1);
        let size = PhysicalSize::new(size.0, size.1);
        let monitors = self.shell.monitors.borrow();
        // A surface that slides behind the edge of its monitor stays on that one.
        let under = monitors.under(corner, size).filter(|_| !self.is_layer());
        // One that no monitor shows stays on the last one while that is there.
        let last = self.on.get().filter(|on| monitors.find(*on).is_some());
        self.on.set(under.or(last));
        self.on.get()
    }

    /// Takes the scale of the monitor that the window is on, and keeps its logical size.
    ///
    /// The window grows and shrinks towards its far corner, which can move most of it
    /// back to the monitor that it came from. So only a move or another monitor counts.
    pub(super) fn follow_monitor(&self, window: Window) {
        if self.popup.is_some() {
            return;
        }
        if self.is_layer() {
            return self.arrange(window);
        }
        let output = self.output();
        let (before, scale) = (self.scale(), self.shell.scale_on(output));
        if before == scale {
            return;
        }
        let (width, height) = self.size();
        self.scale.set(scale);
        self.outdated.set(true);
        self.moved.set(true);
        self.tell_region(window);
        let standing = self.standing.get();
        if standing.maximized || standing.fullscreen {
            self.tell_limits(window, (width, height));
            return;
        }
        let logical = |length: u32| length as f32 / before;
        let size = pixels(Size::new(logical(width), logical(height)), scale);
        self.tell_limits(window, size);
        let size = ConfigureWindowAux::new().width(size.0).height(size.1);
        let _ = self.shell.connection.configure_window(window, &size);
    }

    /// Notes how the window is, so that it comes back so after it was hidden.
    pub(super) fn remember(&self) {
        let standing = self.standing.get();
        if self.id().is_none() || self.is_layer() || standing.maximized || standing.fullscreen {
            return;
        }
        let (width, height) = self.size();
        let logical = |length: u32| length as f32 / self.scale();
        let mut attributes = self.attributes.borrow_mut();
        attributes.size = Size::new(logical(width), logical(height));
        attributes.position = self.position();
        attributes.output = None;
    }
}

/// Returns whether `command` does something to a surface of a desktop shell, which sits
/// where its layer says.
fn fits_layer(command: &WindowCommand) -> bool {
    matches!(
        command,
        WindowCommand::SetVisible(_)
            | WindowCommand::SetLayer(_)
            | WindowCommand::MoveTo(_)
            | WindowCommand::SetInputRegion(_)
            | WindowCommand::Focus
    )
}

/// Returns the pixels of the server that `part` of a window covers at `scale`, if there
/// are some.
pub(super) fn rectangle(part: Rect, scale: f32) -> Option<Rectangle> {
    let (left, top) = ((part.x0 * scale).floor(), (part.y0 * scale).floor());
    let (right, bottom) = ((part.x1 * scale).ceil(), (part.y1 * scale).ceil());
    let whole = |at: f32| at.clamp(i16::MIN.into(), i16::MAX.into()) as i32;
    let [left, top, right, bottom] = [left, top, right, bottom].map(whole);
    (right > left && bottom > top).then(|| Rectangle {
        x: left as i16,
        y: top as i16,
        width: (right - left) as u16,
        height: (bottom - top) as u16,
    })
}

/// Returns the pixel `premultiplied` with the colors that it has without its alpha.
fn straight(premultiplied: u32) -> u32 {
    let [alpha, colors @ ..] = premultiplied.to_be_bytes();
    let [red, green, blue] = colors.map(|color| {
        let whole = u16::from(color) * 255 + u16::from(alpha) / 2;
        whole
            .checked_div(alpha.into())
            .map_or(0, |color| color.min(255) as u8)
    });
    u32::from_be_bytes([alpha, red, green, blue])
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
