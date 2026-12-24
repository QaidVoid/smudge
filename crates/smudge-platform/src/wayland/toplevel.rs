//! The ordinary windows of an app, such as the settings of a desktop shell.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use smudge_core::geometry::Size;
use smudge_core::window::{SurfaceRole, ToplevelKind, WindowAttributes, WindowState};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, Mode, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};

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

/// Returns whether the list `states` of the compositor has `state`.
fn has(states: &[u8], state: xdg_toplevel::State) -> bool {
    let (each, _) = states.as_chunks();
    each.contains(&u32::from(state).to_ne_bytes())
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
                if let Some(toplevel) = &window.toplevel {
                    toplevel.told.set(Told {
                        size: (width.max(0) as u32, height.max(0) as u32),
                        maximized: has(&states, xdg_toplevel::State::Maximized),
                        fullscreen: has(&states, xdg_toplevel::State::Fullscreen),
                    });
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
