//! The window manager, and what it can do for the windows.

use smudge_core::window::Capability;
use x11rb::NONE;
use x11rb::protocol::shape;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask,
    PropMode, Window,
};
use x11rb::wrapper::ConnectionExt as _;

use super::Shell;
use crate::backend::is_first_start;

/// How many abilities of a window manager are read. A list is a property that any
/// program can write.
const ABILITIES: u32 = 4096;

/// What names the token that the app was started with.
const TOKEN: &str = "DESKTOP_STARTUP_ID";

/// The longest token that is used, in bytes.
const LONGEST_TOKEN: usize = 1024;

/// The window manager of the session.
#[derive(Default)]
pub(super) struct Manager {
    /// Whether there is one that says what it can do.
    runs: bool,
    /// What it can do, sorted.
    abilities: Vec<Atom>,
}

impl Shell {
    /// Asks which window manager runs and what it can do.
    pub(super) fn ask_for_manager(&self) {
        self.manager.replace(self.manager().unwrap_or_default());
    }

    fn manager(&self) -> Option<Manager> {
        let atoms = &self.atoms;
        let ask = |window: Window, name: Atom, kind: AtomEnum, length: u32| {
            let sent = self
                .connection
                .get_property(false, window, name, kind, 0, length);
            sent.ok()
        };
        let check = atoms._NET_SUPPORTING_WM_CHECK;
        let named = ask(self.root, check, AtomEnum::WINDOW, 1)?;
        let listed = ask(self.root, atoms._NET_SUPPORTED, AtomEnum::ATOM, ABILITIES)?;
        let named = named.reply().ok()?.value32()?.next()?;
        let listed = listed.reply().ok()?;
        // The properties of a manager that ended stay, but its window is gone.
        let itself = ask(named, check, AtomEnum::WINDOW, 1)?.reply().ok()?;
        if itself.value32()?.next()? != named {
            return None;
        }
        let mut abilities: Vec<Atom> = listed.value32()?.collect();
        abilities.sort_unstable();
        Some(Manager {
            runs: true,
            abilities,
        })
    }

    /// Asks whether a program puts the windows together, so that one can show through
    /// another, and to hear when that ends.
    pub(super) fn ask_for_compositor(&self) {
        let owner = self.connection.get_selection_owner(self.compositing);
        let owner = owner.ok().and_then(|owner| owner.reply().ok());
        let owner = owner.map_or(NONE, |owner| owner.owner);
        self.composited.set(owner != NONE);
        self.compositor.set(owner);
        if owner != NONE {
            let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
            let _ = self.connection.change_window_attributes(owner, &hears);
        }
    }

    /// Returns whether the window manager knows `ability`.
    pub(super) fn has(&self, ability: Atom) -> bool {
        let manager = self.manager.borrow();
        manager.abilities.binary_search(&ability).is_ok()
    }

    /// Returns what the windows can do here.
    pub(super) fn capabilities(&self) -> Vec<Capability> {
        let atoms = &self.atoms;
        let runs = self.manager.borrow().runs;
        let each = [
            (Capability::SeveralWindows, true),
            (Capability::Toplevel, true),
            (Capability::DialogParent, runs),
            (
                Capability::Maximize,
                self.has(atoms._NET_WM_STATE_MAXIMIZED_VERT),
            ),
            (Capability::Minimize, runs),
            (
                Capability::Fullscreen,
                self.has(atoms._NET_WM_STATE_FULLSCREEN),
            ),
            (
                Capability::WindowMenu,
                self.has(atoms._GTK_SHOW_WINDOW_MENU),
            ),
            (Capability::OutputPlacement, true),
            (Capability::Position, true),
            (Capability::Level, self.has(atoms._NET_WM_STATE_ABOVE)),
            (
                Capability::TaskbarExclusion,
                self.has(atoms._NET_WM_STATE_SKIP_TASKBAR),
            ),
            (Capability::Hide, true),
            (Capability::InputRegion, self.shapes),
            (Capability::DragOut, true),
            (Capability::DragLink, true),
            (Capability::Popup, true),
            (Capability::LayerShell, true),
            (Capability::InputMethod, self.has_input_method()),
            (
                Capability::Transparency,
                self.composited.get() && self.translucent.is_some(),
            ),
        ];
        let each = each.into_iter();
        each.filter_map(|(name, has)| has.then_some(name)).collect()
    }

    /// Tells the desktop that the start of the app is over with `window`, and lets the
    /// window come to the front with the token of the start, unless another one had it.
    pub(super) fn end_start(&self, window: Window) {
        if !is_first_start() {
            return;
        }
        let Ok(token) = std::env::var(TOKEN) else {
            return;
        };
        if token.is_empty() || token.len() > LONGEST_TOKEN {
            return;
        }
        let atoms = &self.atoms;
        let connection = &self.connection;
        let (name, kind) = (atoms._NET_STARTUP_ID, atoms.UTF8_STRING);
        let mode = PropMode::REPLACE;
        let _ = connection.change_property8(mode, window, name, kind, token.as_bytes());
        let quoted = token.replace('\\', "\\\\").replace('"', "\\\"");
        let message = format!("remove: ID=\"{quoted}\"\0");
        let mut kind = atoms._NET_STARTUP_INFO_BEGIN;
        for part in message.as_bytes().chunks(20) {
            let mut data = [0; 20];
            data[..part.len()].copy_from_slice(part);
            let event = ClientMessageEvent::new(8, window, kind, data);
            let mask = EventMask::PROPERTY_CHANGE;
            let _ = connection.send_event(false, self.root, mask, event);
            kind = atoms._NET_STARTUP_INFO;
        }
    }

    /// Asks the window manager for something about `window`.
    pub(super) fn ask_manager(&self, window: Window, message: Atom, data: [u32; 5]) {
        let event = ClientMessageEvent::new(32, window, message, data);
        let mask = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
        let _ = self.connection.send_event(false, self.root, mask, event);
    }
}

/// Returns whether the server can let clicks through a window, going by the
/// version of its extension for shapes in `reply`.
pub(super) fn shapes_input(reply: &shape::QueryVersionReply) -> bool {
    (reply.major_version, reply.minor_version) >= (1, 1)
}
