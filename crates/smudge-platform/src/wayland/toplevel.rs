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
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, Mode, ZxdgToplevelDecorationV1,
};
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
    /// The least and the most that the window takes, with zero for no limit.
    limits: [(i32, i32); 2],
    /// Whether the compositor is asked to draw the frame.
    decorated: bool,
    resizable: bool,
    /// Whether it starts maximized or over a whole screen.
    maximized: bool,
    fullscreen: bool,
    /// What a dialog belongs to.
    parent: Weak<Shown>,
    /// The size in logical pixels that the window chooses, which is the last one
    /// that it had by itself.
    own: Cell<(u32, u32)>,
    /// What the compositor says with its next `configure`.
    told: Cell<Told>,
    /// What it said with the last one.
    now: Cell<Told>,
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
}

/// The window commands that the compositor has, as far as it said so.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Offered {
    maximize: bool,
    minimize: bool,
    menu: bool,
}

impl Default for Offered {
    /// Nothing is known to be missing where a compositor says nothing.
    fn default() -> Offered {
        Offered {
            maximize: true,
            minimize: true,
            menu: true,
        }
    }
}

impl Offered {
    /// Returns the names of the commands.
    pub(super) fn capabilities(self) -> impl Iterator<Item = Capability> {
        let each = [
            (self.maximize, Capability::Maximize),
            (self.minimize, Capability::Minimize),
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
        let (own, limits) = sizes(attributes);
        let kind = &attributes.role;
        let dialog = matches!(kind, SurfaceRole::Toplevel(ToplevelKind::Dialog { .. }));
        let parent = parent.filter(|_| dialog);
        Toplevel {
            title: RefCell::new(attributes.title.clone()),
            app_id: attributes.app_id.clone(),
            limits,
            decorated: attributes.decorations,
            resizable: attributes.resizable,
            maximized: attributes.maximized,
            fullscreen: attributes.fullscreen,
            parent: parent.map(Rc::downgrade).unwrap_or_default(),
            own: Cell::new(own),
            told: Cell::default(),
            now: Cell::default(),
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
        let [(least_width, least_height), (most_width, most_height)] = self.limits;
        toplevel.set_min_size(least_width, least_height);
        toplevel.set_max_size(most_width, most_height);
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
        if self.maximized {
            toplevel.set_maximized();
        }
        if self.fullscreen {
            toplevel.set_fullscreen(output);
        }
        let decoration = shell.decorations.as_ref().map(|all| {
            let decoration = all.get_toplevel_decoration(&toplevel, queue, ());
            decoration.set_mode(if self.decorated {
                Mode::ServerSide
            } else {
                Mode::ClientSide
            });
            decoration
        });
        shell.use_start_token(surface);
        Some(Role::Toplevel {
            object,
            toplevel,
            decoration,
        })
    }

    /// Returns the ordinary window that a dialog belongs to, also when one of its
    /// popups opened it.
    fn parent(&self) -> Option<Rc<Shown>> {
        let mut parent = self.parent.upgrade()?;
        while let Some(popup) = &parent.popup {
            let below = popup.parent()?;
            parent = below;
        }
        Some(parent)
    }

    /// Shows `title` in the window, whose protocol object is `toplevel`.
    pub(super) fn rename(&self, toplevel: &XdgToplevel, title: &str) {
        if *self.title.borrow() != title {
            toplevel.set_title(short(title));
            self.title.replace(title.to_owned());
        }
    }

    /// Carries out `command` in the window whose protocol object is `toplevel`, and
    /// returns whether the compositor heard of it. It takes a move, a resize and the
    /// menu only for something that a person presses.
    pub(super) fn obey(
        &self,
        toplevel: &XdgToplevel,
        command: WindowCommand,
        shell: &Shell,
    ) -> bool {
        let pressed = || {
            let press = shell.press();
            let press = press.filter(|press| shell.seats.borrow().has(&press.seat));
            if press.is_none() {
                warn("a window moves, resizes and shows its menu only while something is pressed");
            }
            press
        };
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
            WindowCommand::ToggleMaximize if now.maximized => toplevel.unset_maximized(),
            WindowCommand::ToggleMaximize => toplevel.set_maximized(),
            WindowCommand::Minimize => toplevel.set_minimized(),
            WindowCommand::MoveTo(output) if now.fullscreen => {
                let outputs = shell.outputs.borrow();
                let Some(output) = outputs.handle(output) else {
                    return false;
                };
                toplevel.set_fullscreen(Some(output));
            }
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
            .with_resizable(self.resizable)
    }

    /// Takes what the compositor said, and returns the size in logical pixels that
    /// follows from it. The size that a window has by itself counts again after it
    /// was maximized or covered its screen.
    pub(super) fn settle(&self) -> (u32, u32) {
        let told = self.told.get();
        self.now.set(told);
        let own = self.own.get();
        let or = |given: u32, own: u32| if given == 0 { own } else { given };
        let size = (or(told.size.0, own.0), or(told.size.1, own.1));
        if !told.maximized && !told.fullscreen {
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

    /// Returns whether the compositor says that nobody sees the window.
    pub(super) fn is_suspended(&self) -> bool {
        self.now.get().suspended
    }

    /// Returns whether the window opens over a whole screen.
    pub(super) fn starts_fullscreen(&self) -> bool {
        self.fullscreen
    }
}

/// Returns `text` as the compositor takes it. The protocol ends a text at its first
/// zero byte.
fn short(text: &str) -> String {
    text[..text.floor_char_boundary(LONGEST)].replace('\0', "")
}

/// Returns the size in logical pixels that a window with `attributes` starts with,
/// and the least and the most that it takes, with zero for no limit. The protocol
/// ends the connection of an app whose limits contradict each other.
fn sizes(attributes: &WindowAttributes) -> ((u32, u32), [(i32, i32); 2]) {
    let along = |own: f32, least: Option<f32>, most: Option<f32>| {
        let whole = |length: f32| (length.round() as i32).clamp(1, i16::MAX.into());
        let least = least.map_or(0, whole);
        let most = most.map_or(0, |most| whole(most).max(least));
        let own = whole(own).max(least);
        let own = if most == 0 { own } else { own.min(most) };
        let limits = if attributes.resizable {
            (least, most)
        } else {
            (own, own)
        };
        (own.unsigned_abs(), limits)
    };
    let (least, most) = (attributes.min_size, attributes.max_size);
    let width = |size: Size| size.width;
    let height = |size: Size| size.height;
    let size = attributes.size;
    let (wide, widths) = along(size.width, least.map(width), most.map(width));
    let (high, heights) = along(size.height, least.map(height), most.map(height));
    ((wide, high), [(widths.0, heights.0), (widths.1, heights.1)])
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
                    });
                }
            }
            xdg_toplevel::Event::WmCapabilities { capabilities } => {
                let offered = Offered {
                    maximize: has(&capabilities, WmCapabilities::Maximize),
                    minimize: has(&capabilities, WmCapabilities::Minimize),
                    menu: has(&capabilities, WmCapabilities::WindowMenu),
                };
                if state.0.offered.replace(offered) != offered {
                    state.0.offers.set(true);
                }
            }
            xdg_toplevel::Event::Close => {
                window.closed.set(true);
                state.0.closes.set(true);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        _: zxdg_toplevel_decoration_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
#[path = "toplevel_tests.rs"]
mod tests;
