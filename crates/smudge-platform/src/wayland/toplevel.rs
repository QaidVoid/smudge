//! The ordinary windows of an app, such as the settings of a desktop shell.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use smudge_core::diagnostics::warn;
use smudge_core::geometry::Size;
use smudge_core::window::{
    Capability, ResizeEdge, SurfaceRole, TiledEdges, ToplevelKind, WindowAttributes, WindowCommand,
    WindowState,
};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, Mode, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exported_v2::{self, ZxdgExportedV2};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{
    self, ResizeEdge as Edge, WmCapabilities, XdgToplevel,
};

use super::window::{Role, Shown};
use super::{Shell, State};

/// The most bytes of a text for the compositor. The connection ends with a message
/// of more than 4096.
const LONGEST: usize = 1024;

/// What an ordinary window is.
pub(super) struct Toplevel {
    title: RefCell<String>,
    app_id: Option<String>,
    /// The least and the most that a person can make of the window.
    least: Cell<Option<Size>>,
    most: Cell<Option<Size>>,
    /// Whether the window wants a frame, which the compositor is asked to draw.
    decorated: bool,
    /// Whether the compositor leaves the frame to the app.
    bare: Cell<bool>,
    resizable: Cell<bool>,
    /// Whether it starts maximized or over a whole screen the next time it shows.
    maximized: Cell<bool>,
    fullscreen: Cell<bool>,
    /// What a dialog belongs to.
    parent: Weak<Shown>,
    /// The size in logical pixels that the window chooses, which is the last one
    /// that it had by itself.
    own: Cell<(u32, u32)>,
    /// Whether the window opens and has no size of the compositor yet.
    opens: Cell<bool>,
    /// What the compositor says with its next `configure`.
    told: Cell<Told>,
    /// What it said with the last one.
    now: Cell<Told>,
    /// The commands that the window has, once the compositor said so.
    offered: Cell<Option<Offered>>,
    /// The name of the window for other programs, once the compositor told it.
    pub(super) name: RefCell<Option<String>>,
}

/// How the compositor wants a window to be.
#[derive(Clone, Copy, Default)]
struct Told {
    /// The size in logical pixels, with zero where the window decides.
    size: (u32, u32),
    maximized: bool,
    fullscreen: bool,
    tiled: TiledEdges,
    /// The edges that a person cannot drag now.
    fixed: TiledEdges,
    /// Whether nobody sees the window.
    suspended: bool,
    /// Whether it looks like the one that a person uses.
    active: bool,
}

/// The window commands that the compositor has, as far as it said so.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Offered {
    maximize: bool,
    minimize: bool,
    fullscreen: bool,
    menu: bool,
}

impl Default for Offered {
    /// Nothing is known to be missing where a compositor says nothing.
    fn default() -> Offered {
        Offered {
            maximize: true,
            minimize: true,
            fullscreen: true,
            menu: true,
        }
    }
}

impl Offered {
    /// Returns the commands that one of two windows has.
    fn or(self, other: Offered) -> Offered {
        Offered {
            maximize: self.maximize || other.maximize,
            minimize: self.minimize || other.minimize,
            fullscreen: self.fullscreen || other.fullscreen,
            menu: self.menu || other.menu,
        }
    }

    /// Returns the names of the commands.
    pub(super) fn capabilities(self) -> impl Iterator<Item = Capability> {
        let each = [
            (self.maximize, Capability::Maximize),
            (self.minimize, Capability::Minimize),
            (self.fullscreen, Capability::Fullscreen),
            (self.menu, Capability::WindowMenu),
        ];
        each.into_iter()
            .filter_map(|(has, name)| has.then_some(name))
    }
}

impl Toplevel {
    /// Describes a window with `attributes`, which belongs to `parent` if it is a
    /// dialog.
    pub(super) fn new(attributes: &WindowAttributes, parent: Option<&Rc<Shown>>) -> Toplevel {
        let (least, most) = (attributes.min_size, attributes.max_size);
        let own = within(attributes.size, least, most);
        let kind = &attributes.role;
        let dialog = matches!(kind, SurfaceRole::Toplevel(ToplevelKind::Dialog { .. }));
        let parent = parent.filter(|_| dialog);
        Toplevel {
            title: RefCell::new(attributes.title.clone()),
            app_id: attributes.app_id.clone(),
            least: Cell::new(least),
            most: Cell::new(most),
            decorated: attributes.decorations,
            bare: Cell::default(),
            resizable: Cell::new(attributes.resizable),
            maximized: Cell::new(attributes.maximized),
            fullscreen: Cell::new(attributes.fullscreen),
            parent: parent.map(Rc::downgrade).unwrap_or_default(),
            own: Cell::new(own),
            opens: Cell::default(),
            told: Cell::default(),
            now: Cell::default(),
            offered: Cell::default(),
            name: RefCell::default(),
        }
    }

    /// Makes `surface` an ordinary window that covers `output` if it starts so. The
    /// compositor hears all of it before the window shows.
    pub(super) fn show(
        &self,
        shell: &Shell,
        surface: &WlSurface,
        output: Option<&WlOutput>,
        key: u64,
    ) -> Option<Role> {
        let queue = &shell.queue;
        let object = shell.popups.as_ref()?.get_xdg_surface(surface, queue, key);
        let toplevel = object.get_toplevel(queue, key);
        toplevel.set_title(short(&self.title.borrow()));
        if let Some(app_id) = &self.app_id {
            toplevel.set_app_id(short(app_id));
        }
        self.opens.set(true);
        self.limit(&toplevel);
        if let Some(parent) = self.parent() {
            parent.with_role(|role| {
                if let Role::Toplevel {
                    toplevel: parent, ..
                } = role
                {
                    toplevel.set_parent(Some(parent));
                }
            });
        }
        if self.maximized.get() {
            toplevel.set_maximized();
        }
        if self.fullscreen.get() {
            toplevel.set_fullscreen(output);
        }
        self.bare.set(shell.decorations.is_none());
        let decoration = shell.decorations.as_ref().map(|all| {
            let decoration = all.get_toplevel_decoration(&toplevel, queue, key);
            decoration.set_mode(if self.decorated {
                Mode::ServerSide
            } else {
                Mode::ClientSide
            });
            decoration
        });
        self.name.take();
        let exported = shell.exporter.as_ref();
        let exported = exported.map(|all| all.export_toplevel(surface, queue, key));
        shell.use_start_token(surface);
        Some(Role::Toplevel {
            object,
            toplevel,
            decoration,
            exported,
        })
    }

    /// Returns whether the app draws the frame, which the compositor leaves to it.
    pub(super) fn is_framed(&self) -> bool {
        self.decorated && self.bare.get()
    }

    /// Returns whether a person may resize the window.
    pub(super) fn is_resizable(&self) -> bool {
        self.resizable.get()
    }

    /// Returns the ordinary window that a dialog belongs to, also when one of its
    /// popups opened it.
    pub(super) fn parent(&self) -> Option<Rc<Shown>> {
        let mut parent = self.parent.upgrade()?;
        while let Some(popup) = &parent.popup {
            let below = popup.parent()?;
            parent = below;
        }
        Some(parent)
    }

    /// Shows `title` in the window whose protocol object is `toplevel`, or the next
    /// time that it shows if there is none.
    pub(super) fn rename(&self, toplevel: Option<&XdgToplevel>, title: &str) {
        if *self.title.borrow() != title {
            if let Some(toplevel) = toplevel {
                toplevel.set_title(short(title));
            }
            self.title.replace(title.to_owned());
        }
    }

    /// Follows what the app changed in `attributes` before the compositor answered
    /// the window whose protocol object is `toplevel`. The first frame makes the
    /// limits count.
    pub(super) fn follow(&self, toplevel: &XdgToplevel, attributes: &WindowAttributes) {
        let (least, most) = (attributes.min_size, attributes.max_size);
        let own = within(attributes.size, least, most);
        let changed = [
            self.own.replace(own) != own,
            self.least.replace(least) != least,
            self.most.replace(most) != most,
            self.resizable.replace(attributes.resizable) != attributes.resizable,
        ];
        if changed.contains(&true) {
            self.limit(toplevel);
        }
        let maximized = attributes.maximized;
        if self.maximized.replace(maximized) != maximized {
            maximize(toplevel, maximized);
        }
        let fullscreen = attributes.fullscreen;
        if self.fullscreen.replace(fullscreen) != fullscreen {
            cover(toplevel, fullscreen);
        }
    }

    /// Tells the compositor how small and how large a person can make the window
    /// whose protocol object is `toplevel`. The next commit makes it count. A window
    /// that opens starts with a size between its limits.
    ///
    /// The protocol ends the connection of an app whose most is less than its least,
    /// also in between the two requests, so the old most goes first.
    fn limit(&self, toplevel: &XdgToplevel) {
        if self.opens.get() {
            let (width, height) = self.own.get();
            let own = Size::new(width as f32, height as f32);
            self.own.set(within(own, self.least.get(), self.most.get()));
        }
        let limits = if self.resizable.get() {
            limits(self.least.get(), self.most.get())
        } else {
            let (width, height) = self.own.get();
            [(width as i32, height as i32); 2]
        };
        let [least, most] = limits;
        toplevel.set_max_size(0, 0);
        toplevel.set_min_size(least.0, least.1);
        toplevel.set_max_size(most.0, most.1);
    }

    /// Lets the window choose `size` for itself, and returns whether it has that
    /// size at once. One that the compositor fits somewhere takes it when it is on
    /// its own again. Nothing changes for what is no size.
    pub(super) fn choose(&self, toplevel: &XdgToplevel, size: Size) -> Option<(u32, u32)> {
        if !self.keep(&WindowCommand::SetSize(size)) {
            return None;
        }
        if self.opens.get() || !self.resizable.get() {
            self.limit(toplevel);
        }
        let now = self.now.get();
        let is_fitted = now.maximized || now.fullscreen || now.tiled != TiledEdges::default();
        (!is_fitted).then(|| self.own.get())
    }

    /// Notes how a hidden window shows next after `command`, and returns whether the
    /// command is about that.
    pub(super) fn keep_hidden(&self, command: &WindowCommand) -> bool {
        if let WindowCommand::ToggleMaximize = command {
            self.maximized.set(!self.maximized.get());
            return true;
        }
        self.keep(command)
    }

    /// Notes for the next time that the window shows how `command` wants it to be,
    /// and returns whether it is about that.
    fn keep(&self, command: &WindowCommand) -> bool {
        match *command {
            WindowCommand::SetSize(size) if size.width.is_finite() && size.height.is_finite() => {
                let own = (whole(size.width) as u32, whole(size.height) as u32);
                self.own.set(own);
            }
            WindowCommand::SetMinSize(size) => self.least.set(size),
            WindowCommand::SetMaxSize(size) => self.most.set(size),
            WindowCommand::SetResizable(resizable) => self.resizable.set(resizable),
            WindowCommand::SetFullscreen(fullscreen) => self.fullscreen.set(fullscreen),
            _ => return false,
        }
        true
    }

    /// Carries out `command` in the window whose protocol object is `toplevel`, and
    /// returns whether the compositor heard of it. It takes a move, a resize and the
    /// menu only for something that a person presses, and that never counts for a
    /// window behind the lock of the session.
    pub(super) fn obey(
        &self,
        toplevel: &XdgToplevel,
        command: WindowCommand,
        shell: &Shell,
    ) -> bool {
        let pressed = || {
            let press = shell.press().filter(|_| !shell.is_locked());
            let press = press.filter(|press| shell.seats.borrow().has(&press.seat));
            if press.is_none() {
                warn(
                    "a window moves, resizes and shows its menu only while something is pressed \
                     and the session is not locked",
                );
            }
            press
        };
        self.keep(&command);
        let now = self.now.get();
        match command {
            WindowCommand::Move => {
                let Some(press) = pressed() else {
                    return false;
                };
                toplevel._move(&press.seat, press.serial);
            }
            WindowCommand::Resize(edge) if !is_fixed(edge, now.fixed) => {
                let Some(press) = pressed() else {
                    return false;
                };
                toplevel.resize(&press.seat, press.serial, dragged(edge));
            }
            WindowCommand::ShowMenu(at) => {
                let Some(press) = pressed() else {
                    return false;
                };
                let (x, y) = (at.x.round() as i32, at.y.round() as i32);
                toplevel.show_window_menu(&press.seat, press.serial, x, y);
            }
            WindowCommand::ToggleMaximize => {
                let maximized = !self.maximized.get();
                self.maximized.set(maximized);
                maximize(toplevel, maximized);
            }
            WindowCommand::Minimize => toplevel.set_minimized(),
            WindowCommand::MoveTo(output) if now.fullscreen => {
                let outputs = shell.outputs.borrow();
                let Some(output) = outputs.handle(output) else {
                    return false;
                };
                toplevel.set_fullscreen(Some(output));
            }
            WindowCommand::SetFullscreen(fullscreen) => cover(toplevel, fullscreen),
            WindowCommand::SetMinSize(_)
            | WindowCommand::SetMaxSize(_)
            | WindowCommand::SetResizable(_) => self.limit(toplevel),
            _ => return false,
        }
        true
    }

    /// Returns `state` with what the window is now. The size of a maximized one is
    /// the one that it goes back to.
    pub(super) fn state(&self, state: WindowState) -> WindowState {
        let (width, height) = self.own.get();
        let size = if self.is_maximized() {
            Size::new(width as f32, height as f32)
        } else {
            state.size
        };
        state
            .with_size(size)
            .with_maximized(self.is_maximized())
            .with_fullscreen(self.is_fullscreen())
            .with_tiled(self.tiled())
            .with_active(self.is_active())
            .with_resizable(self.resizable.get())
    }

    /// Takes what the compositor said, and returns the size in logical pixels that
    /// follows from it for a window that has the size `shown`, or none yet. The size
    /// that a window has by itself counts again after it was maximized, covered its
    /// screen or touched another window.
    pub(super) fn settle(&self, shown: (u32, u32)) -> (u32, u32) {
        let told = self.told.get();
        self.now.set(told);
        self.opens.set(false);
        self.maximized.set(told.maximized);
        self.fullscreen.set(told.fullscreen);
        let is_tiled = told.tiled != TiledEdges::default();
        let own = if is_tiled && shown.0 > 0 {
            shown
        } else {
            self.own.get()
        };
        let or = |given: u32, own: u32| if given == 0 { own } else { given };
        let size = (or(told.size.0, own.0), or(told.size.1, own.1));
        if !told.maximized && !told.fullscreen && !is_tiled {
            self.own.set(size);
        }
        size
    }

    /// Returns whether the window is maximized.
    pub(super) fn is_maximized(&self) -> bool {
        self.now.get().maximized
    }

    /// Returns whether the window covers its screen.
    pub(super) fn is_fullscreen(&self) -> bool {
        self.now.get().fullscreen
    }

    /// Returns the edges that touch another window or the edge of the screen.
    pub(super) fn tiled(&self) -> TiledEdges {
        self.now.get().tiled
    }

    /// Returns whether the compositor says that a person uses the window.
    pub(super) fn is_active(&self) -> bool {
        self.now.get().active
    }

    /// Returns whether the compositor says that nobody sees the window.
    pub(super) fn is_suspended(&self) -> bool {
        self.now.get().suspended
    }

    /// Returns whether the window opens over a whole screen.
    pub(super) fn starts_fullscreen(&self) -> bool {
        self.fullscreen.get()
    }
}

/// Asks the compositor to maximize the window or not to.
fn maximize(toplevel: &XdgToplevel, maximized: bool) {
    if maximized {
        toplevel.set_maximized();
    } else {
        toplevel.unset_maximized();
    }
}

/// Asks for the window of `toplevel` to cover the screen that the compositor
/// chooses, or no longer.
fn cover(toplevel: &XdgToplevel, fullscreen: bool) {
    if fullscreen {
        toplevel.set_fullscreen(None);
    } else {
        toplevel.unset_fullscreen();
    }
}

/// Returns `text` as the compositor takes it. The protocol ends a text at its first
/// zero byte.
fn short(text: &str) -> String {
    text[..text.floor_char_boundary(LONGEST)].replace('\0', "")
}

/// Returns `length` as the compositor takes one for a window that has a pixel at
/// least.
fn whole(length: f32) -> i32 {
    (length.round() as i32).clamp(1, i16::MAX.into())
}

/// Returns the limits `least` and `most` as the protocol takes them, with zero for
/// none. The most is never less than the least.
fn limits(least: Option<Size>, most: Option<Size>) -> [(i32, i32); 2] {
    let pixels = |size: Size| (whole(size.width), whole(size.height));
    let least = least.map_or((0, 0), pixels);
    let most = most.map(pixels);
    let most = most.map_or((0, 0), |most| (most.0.max(least.0), most.1.max(least.1)));
    [least, most]
}

/// Returns the size in logical pixels that a window starts with, which is `size`
/// between `least` and `most`.
fn within(size: Size, least: Option<Size>, most: Option<Size>) -> (u32, u32) {
    let [least, most] = limits(least, most);
    let along = |own: f32, least: i32, most: i32| {
        let own = whole(own).max(least);
        let own = if most == 0 { own } else { own.min(most) };
        own.unsigned_abs()
    };
    (
        along(size.width, least.0, most.0),
        along(size.height, least.1, most.1),
    )
}

/// Returns whether the `list` of the compositor has `value`.
fn has(list: &[u8], value: impl Into<u32>) -> bool {
    let (each, _) = list.as_chunks();
    each.contains(&value.into().to_ne_bytes())
}

/// Returns whether a drag of `edge` would move one of the `fixed` ones.
fn is_fixed(edge: ResizeEdge, fixed: TiledEdges) -> bool {
    use ResizeEdge::*;
    fixed.top && matches!(edge, North | NorthEast | NorthWest)
        || fixed.right && matches!(edge, East | NorthEast | SouthEast)
        || fixed.bottom && matches!(edge, South | SouthEast | SouthWest)
        || fixed.left && matches!(edge, West | NorthWest | SouthWest)
}

/// Returns what the protocol calls `edge`.
fn dragged(edge: ResizeEdge) -> Edge {
    match edge {
        ResizeEdge::North => Edge::Top,
        ResizeEdge::NorthEast => Edge::TopRight,
        ResizeEdge::East => Edge::Right,
        ResizeEdge::SouthEast => Edge::BottomRight,
        ResizeEdge::South => Edge::Bottom,
        ResizeEdge::SouthWest => Edge::BottomLeft,
        ResizeEdge::West => Edge::Left,
        ResizeEdge::NorthWest => Edge::TopLeft,
    }
}

impl Shell {
    /// Notes the commands that the windows of the app have. A window that cannot do one
    /// of them, such as a dialog of a fixed size, takes it from no other window.
    fn offer(&self) {
        let windows = self.windows.borrow();
        let open = windows.iter().filter_map(|(_, window)| window.upgrade());
        let each = open.filter_map(|window| window.toplevel.as_ref()?.offered.get());
        if let Some(offered) = each.reduce(Offered::or)
            && self.offered.replace(offered) != offered
        {
            self.offers.set(true);
        }
    }
}

impl Dispatch<XdgToplevel, u64> for State {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(window) = state.0.window(*key) else {
            return;
        };
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                use xdg_toplevel::State as Is;
                let is = |state: Is| has(&states, state);
                if let Some(toplevel) = &window.toplevel {
                    toplevel.told.set(Told {
                        size: (width.max(0) as u32, height.max(0) as u32),
                        maximized: is(Is::Maximized),
                        fullscreen: is(Is::Fullscreen),
                        tiled: TiledEdges {
                            top: is(Is::TiledTop),
                            right: is(Is::TiledRight),
                            bottom: is(Is::TiledBottom),
                            left: is(Is::TiledLeft),
                        },
                        fixed: TiledEdges {
                            top: is(Is::ConstrainedTop),
                            right: is(Is::ConstrainedRight),
                            bottom: is(Is::ConstrainedBottom),
                            left: is(Is::ConstrainedLeft),
                        },
                        suspended: is(Is::Suspended),
                        active: is(Is::Activated),
                    });
                }
            }
            xdg_toplevel::Event::WmCapabilities { capabilities } => {
                let offered = Offered {
                    maximize: has(&capabilities, WmCapabilities::Maximize),
                    minimize: has(&capabilities, WmCapabilities::Minimize),
                    fullscreen: has(&capabilities, WmCapabilities::Fullscreen),
                    menu: has(&capabilities, WmCapabilities::WindowMenu),
                };
                if let Some(toplevel) = &window.toplevel {
                    toplevel.offered.set(Some(offered));
                }
                state.0.offer();
            }
            xdg_toplevel::Event::Close => {
                window.closed.set(true);
                state.0.closes.set(true);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, u64> for State {
    fn event(
        state: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event
            && let Some(window) = state.0.window(*key)
            && let Some(toplevel) = &window.toplevel
        {
            let is_ours = mode == WEnum::Value(Mode::ClientSide);
            toplevel.bare.set(is_ours);
        }
    }
}

impl Dispatch<ZxdgExportedV2, u64> for State {
    fn event(
        state: &mut Self,
        _: &ZxdgExportedV2,
        event: zxdg_exported_v2::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_exported_v2::Event::Handle { handle } = event
            && let Some(window) = state.0.window(*key)
            && let Some(toplevel) = &window.toplevel
        {
            toplevel.name.replace(Some(handle));
        }
    }
}

#[cfg(test)]
#[path = "toplevel_tests.rs"]
mod tests;
