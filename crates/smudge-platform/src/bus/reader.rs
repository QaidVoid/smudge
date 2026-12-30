//! The windows that assistive technology reads.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use accesskit::{ActivationHandler, DeactivationHandler, TreeUpdate};
use accesskit_atspi_common::{
    Adapter as Tree, AdapterCallback, AppContext, CacheEvent, Event, FullNodeId, InterfaceSet,
    PlatformNode, WindowBounds,
};

use super::atspi::{self, Windows};
use super::connection::Connection;
use super::wire::{CALL, Head, Message, Out};
use crate::a11y_delivery::ReaderLink;

const A11Y: &str = "org.a11y.Bus";
const STATUS: &str = "org.a11y.Status";
const PLACE: &str = "/org/a11y/bus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

pub(crate) enum Wish {
    Add(usize, ReaderLink, Arc<Mutex<State>>),
    Remove(usize),
    Register(PlatformNode, InterfaceSet),
    Unregister(usize, FullNodeId, InterfaceSet),
    Tell(usize, Event),
    Added(PlatformNode),
}

fn post(wish: Wish) {
    super::post(super::Wish::Reader(wish));
}

fn app() -> &'static Arc<RwLock<AppContext>> {
    static APP: OnceLock<Arc<RwLock<AppContext>>> = OnceLock::new();
    APP.get_or_init(|| {
        let program = std::env::current_exe().ok();
        let name = program.as_ref().and_then(|path| path.file_name());
        AppContext::new(name.map(|name| name.to_string_lossy().into_owned()))
    })
}

struct Callback;

impl AdapterCallback for Callback {
    fn register_interfaces(&self, tree: &Tree, id: FullNodeId, more: InterfaceSet) {
        post(Wish::Register(tree.platform_node(id), more));
    }

    fn unregister_interfaces(&self, tree: &Tree, id: FullNodeId, less: InterfaceSet) {
        post(Wish::Unregister(tree.id(), id, less));
    }

    fn emit_event(&self, tree: &Tree, event: Event) {
        post(match event {
            Event::Cache(CacheEvent::Added(id)) => Wish::Added(tree.platform_node(id)),
            event => Wish::Tell(tree.id(), event),
        });
    }
}

/// What a window is to assistive technology.
#[derive(Default)]
pub(crate) struct State {
    focused: bool,
    bounds: WindowBounds,
    /// Whether somebody wants the tree.
    wanted: bool,
    tree: Option<Tree>,
}

/// One window on the bus of assistive technology.
pub(crate) struct Adapter {
    id: usize,
    link: ReaderLink,
    state: Arc<Mutex<State>>,
}

impl Adapter {
    pub(crate) fn new(link: ReaderLink) -> Adapter {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let state = Arc::default();
        post(Wish::Add(id, link.clone(), Arc::clone(&state)));
        Adapter { id, link, state }
    }

    fn with(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
    }

    pub(crate) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        let link = &self.link;
        self.with(|state| match &mut state.tree {
            Some(tree) => tree.update(update()),
            None if state.wanted => {
                state.tree = Some(Tree::with_id(
                    self.id,
                    app(),
                    Callback,
                    update(),
                    state.focused,
                    state.bounds,
                    link.clone(),
                ));
            }
            None => {}
        });
    }

    pub(crate) fn update_window_focus_state(&mut self, focused: bool) {
        self.with(|state| {
            state.focused = focused;
            if let Some(tree) = &mut state.tree {
                tree.update_window_focus_state(focused);
            }
        });
    }

    #[cfg(feature = "x11")]
    pub(crate) fn set_root_window_bounds(&mut self, inner: accesskit::Rect) {
        self.with(|state| {
            state.bounds = WindowBounds::new(inner, inner);
            if let Some(tree) = &mut state.tree {
                tree.set_root_window_bounds(state.bounds);
            }
        });
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        post(Wish::Remove(self.id));
    }
}

/// The part of the thread that serves the windows.
#[derive(Default)]
pub(super) struct Readers {
    bus: Option<(Connection, Windows)>,
    all: Vec<(usize, ReaderLink, Arc<Mutex<State>>)>,
    follows: bool,
}

impl Readers {
    pub(super) fn bus(&self) -> Option<&Connection> {
        self.bus.as_ref().map(|(bus, _)| bus)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub(super) fn flush(&mut self) {
        if self.bus.as_mut().is_some_and(|(bus, _)| !bus.flush()) {
            self.turn(None);
        }
    }

    pub(super) fn hear(&mut self) {
        let Some((bus, windows)) = &mut self.bus else {
            return;
        };
        let open = bus.receive();
        if !bus.each(|bus, message| windows.hear(bus, message)) || !open {
            self.turn(None);
        }
    }

    /// Does what the app wants, and returns whether the desktop has to be asked whether
    /// accessibility is on.
    pub(super) fn grant(&mut self, wish: Wish) -> bool {
        match (wish, &mut self.bus) {
            (Wish::Add(id, mut link, state), bus) => {
                if bus.is_some() {
                    activate(&mut link, &state);
                }
                self.all.push((id, link, state));
                return !std::mem::replace(&mut self.follows, true);
            }
            (Wish::Remove(id), _) => self.all.retain(|(own, ..)| *own != id),
            (Wish::Register(node, more), Some((_, windows))) => windows.register(node, more),
            (Wish::Unregister(tree, id, less), Some((_, windows))) => {
                windows.unregister(tree, id, less);
            }
            (Wish::Tell(tree, Event::Cache(CacheEvent::Removed(id))), Some((bus, _))) => {
                Windows::tell_removed(bus, tree, id);
            }
            (Wish::Tell(tree, event), Some((bus, _))) => atspi::tell(bus, tree, event),
            (Wish::Added(node), Some((bus, _))) => Windows::tell_added(bus, &node),
            (_, None) => {}
        }
        false
    }

    /// Forgets that the desktop was asked, because the session bus is gone.
    pub(super) fn lose(&mut self) {
        self.follows = false;
        self.turn(None);
    }

    /// Goes to the bus at `address`, or leaves the one that is there.
    pub(super) fn turn(&mut self, address: Option<&str>) {
        if address.is_some() && self.bus.is_some() {
            return;
        }
        self.bus = address.and_then(Connection::open).map(|mut bus| {
            let windows = Windows::new(&mut bus, app());
            (bus, windows)
        });
        for (_, link, state) in &mut self.all {
            if self.bus.is_some() {
                activate(link, state);
            } else {
                let mut own = state.lock().unwrap_or_else(PoisonError::into_inner);
                let tree = own.tree.take();
                let wanted = std::mem::take(&mut own.wanted);
                drop(own);
                drop(tree);
                if wanted {
                    link.deactivate_accessibility();
                }
            }
        }
    }
}

fn activate(link: &mut ReaderLink, state: &Mutex<State>) {
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    if !std::mem::replace(&mut state.wanted, true) {
        link.request_initial_tree();
    }
}

/// Asks whether the desktop has accessibility on, and follows that.
pub(super) fn ask_enabled(bus: &mut Connection) -> u32 {
    bus.follow(&format!(
        "type='signal',sender='{A11Y}',path='{PLACE}',interface='{PROPERTIES}',\
         member='PropertiesChanged',arg0='{STATUS}'"
    ));
    let mut body = Out::default();
    body.str(STATUS);
    body.str("IsEnabled");
    call(bus, PROPERTIES, "Get", "ss", &body)
}

pub(super) fn ask_address(bus: &mut Connection) -> u32 {
    call(bus, A11Y, "GetAddress", "", &Out::default())
}

fn call(bus: &mut Connection, interface: &str, member: &str, signature: &str, body: &Out) -> u32 {
    let head = Head {
        kind: CALL,
        path: PLACE,
        interface,
        member,
        to: A11Y,
        signature,
        ..Head::default()
    };
    bus.send(head, body)
}

/// Reads whether accessibility is on from a signal, if it says so.
pub(super) fn enabled(signal: &Message<'_>) -> Option<bool> {
    let mut body = signal.body();
    if body.str()? != STATUS {
        return None;
    }
    let end = body.array(8)?;
    while body.is_before(end) {
        body.align(8);
        let (name, kind) = (body.str()?, body.signature()?);
        if name == "IsEnabled" && kind == "b" {
            return Some(body.u32()? == 1);
        }
        body.skip(kind)?;
    }
    None
}
