//! The drags that begin in the app, which other apps can take.
//!
//! The compositor tells of such a drag over the windows of the app too, with an offer
//! as for any other drag. A type that only this drag has marks it, so its content is
//! never read back.

use std::fmt::Write as _;
#[cfg(target_os = "linux")]
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use smudge_core::app::DragOut;
use smudge_core::diagnostics::warn;
use smudge_core::drag::{DragAction, DragPayload};
#[cfg(target_os = "linux")]
use smudge_core::geometry::PixelRect;
use smudge_core::geometry::Point;
use smudge_core::window::SurfaceId;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device;
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_pointer::{self, ButtonState};
#[cfg(target_os = "linux")]
use wayland_client::protocol::wl_shm::Format;
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};

use super::{Client, OfferTypes, State, URI_LIST_MIME, WaylandDataDevice, fresh_tag};
use crate::clipboard::{TEXT_MIMES, serve};
use crate::drag_out::{DragIcon, DragNews};
#[cfg(target_os = "linux")]
use crate::shm::OutgoingBuffer;

/// The number of the primary button.
const PRIMARY: u32 = 0x110;

/// The versions of the compositor whose surfaces have a scale and count damage in
/// pixels.
const COMPOSITOR: std::ops::RangeInclusive<u32> = 4..=4;

/// The version of the manager that tells which action a drop had.
const ACTIONS: u32 = 3;

/// The longest name of a type, which has to fit into a message with room to spare.
const LONGEST_TYPE: usize = 1024;

/// Bytes with the name of their type.
type Typed = (String, Arc<[u8]>);

/// The buttons of the pointer of a seat, as far as a drag needs them.
#[derive(Default)]
pub(super) struct Press {
    /// The surface under the pointer.
    over: Option<WlSurface>,
    /// How many buttons are down.
    buttons: u32,
    /// The serial of the primary button, if it went down before all others and is
    /// still down.
    serial: Option<u32>,
}

impl Press {
    /// Follows the pointer.
    pub(super) fn follow(&mut self, event: &wl_pointer::Event) {
        match event {
            wl_pointer::Event::Enter { surface, .. } => {
                *self = Press {
                    over: Some(surface.clone()),
                    ..Press::default()
                };
            }
            wl_pointer::Event::Leave { .. } => *self = Press::default(),
            wl_pointer::Event::Button {
                serial,
                button,
                state: WEnum::Value(ButtonState::Pressed),
                ..
            } => {
                if self.buttons == 0 && *button == PRIMARY {
                    self.serial = Some(*serial);
                }
                self.buttons += 1;
            }
            wl_pointer::Event::Button { button, .. } => {
                self.buttons = self.buttons.saturating_sub(1);
                if *button == PRIMARY || self.buttons == 0 {
                    self.serial = None;
                }
            }
            _ => {}
        }
    }

    /// Returns the serial with which the pointer holds a surface that `is_origin`. The
    /// compositor lets no drag begin with two buttons down.
    fn holds(&self, is_origin: impl Fn(&WlSurface) -> bool) -> Option<u32> {
        let serial = self.serial.filter(|_| self.buttons == 1)?;
        self.over.as_ref().is_some_and(is_origin).then_some(serial)
    }
}

/// What a source of a drag has for the apps that take it.
pub(super) struct Cargo {
    types: Vec<Typed>,
    /// The type by which the app knows its own drag.
    tag: String,
}

/// The picture beside the pointer.
struct Icon {
    surface: WlSurface,
    /// What it shows, once it was drawn.
    buffer: Option<WlBuffer>,
}

impl Drop for Icon {
    #[allow(
        clippy::disallowed_methods,
        reason = "nobody else gets the surface or its pointer"
    )]
    fn drop(&mut self) {
        self.surface.destroy();
        if let Some(buffer) = &self.buffer {
            buffer.destroy();
        }
    }
}

/// The drag of the app that the compositor runs. Its source stays until the last event
/// it gets.
pub(super) struct Outgoing {
    /// The seat whose pointer drags.
    seat: u32,
    source: WlDataSource,
    icon: Icon,
    /// What the app under the pointer would do with it.
    action: Option<DragAction>,
    /// Whether the compositor gave no sign yet that it runs the drag.
    is_asked: bool,
    /// The offer that tells of it over the app, with the surface and the place there.
    over: Option<(WlDataOffer, Option<SurfaceId>, Point)>,
}

impl Outgoing {
    /// Tells where it is over the app.
    fn place(&self) -> DragNews {
        let over = self.over.as_ref();
        DragNews::Over(over.and_then(|(_, surface, at)| Some(((*surface)?, *at))))
    }
}

impl WaylandDataDevice {
    /// Returns whether the compositor can run a drag that begins in the app. The memory
    /// of the picture beside the pointer is there on Linux alone.
    pub(crate) fn drags_out(&self) -> bool {
        let client = self.0.borrow();
        let has_actions = |manager: &_| Proxy::version(manager) >= ACTIONS;
        cfg!(target_os = "linux")
            && client.state.manager.as_ref().is_some_and(has_actions)
            && client.globals.contents().with_list(|all| {
                let draws = |one: &wayland_client::globals::Global| {
                    one.interface == WlCompositor::interface().name
                        && one.version >= *COMPOSITOR.start()
                };
                all.iter().any(draws)
            })
    }

    /// Lets the compositor run `out`, which began on the surface that `is_origin`, and
    /// returns whether it was asked to. It is not without a press that is still held.
    pub(crate) fn start_drag(&self, out: &DragOut, is_origin: impl Fn(&WlSurface) -> bool) -> bool {
        let mut client = self.0.borrow_mut();
        match client.start_drag(out, is_origin) {
            Ok(()) => true,
            Err(why) => {
                if !client.state.excused.contains(&why) {
                    client.state.excused.push(why);
                    warn(&format!("a drag stays in the app, because {why}"));
                }
                false
            }
        }
    }

    /// Shows `icon` beside the pointer until the drag ends.
    pub(crate) fn show_drag(&self, icon: &DragIcon) {
        let mut client = self.0.borrow_mut();
        let queue = client.queue.handle();
        if client.state.show(icon, &queue).is_none() {
            warn("the preview of a drag could not be shown");
        }
        let _ = client.connection.flush();
    }

    /// Ends the drag, unless it is over.
    pub(crate) fn end_drag(&self) {
        let mut client = self.0.borrow_mut();
        client.state.end_drag();
        let _ = client.connection.flush();
    }

    /// Takes what the last [`poll`](Self::poll) heard of the drag.
    pub(crate) fn drag_news(&self) -> Vec<DragNews> {
        std::mem::take(&mut self.0.borrow_mut().state.news)
    }
}

impl Client {
    /// Does what [`WaylandDataDevice::start_drag`] does, or tells why it cannot.
    fn start_drag(
        &mut self,
        out: &DragOut,
        is_origin: impl Fn(&WlSurface) -> bool,
    ) -> Result<(), &'static str> {
        let actions = [
            (DragAction::Copy, DndAction::Copy),
            (DragAction::Move, DndAction::Move),
        ];
        let actions = actions
            .into_iter()
            .filter(|(one, _)| out.actions.contains(*one));
        let actions = actions.fold(DndAction::empty(), |all, (_, one)| all | one);
        if actions.is_empty() {
            return Err("the window system has no links");
        }
        self.dispatch();
        let queue = self.queue.handle();
        let state = &mut self.state;
        let seat = state.holding(is_origin);
        let (name, serial) = seat.ok_or("no press of a button holds it")?;
        let types = types_of(&out.payload);
        if types.is_empty() {
            return Err("it has nothing that another app could take");
        }
        let draws = "the compositor lacks a part that draws";
        if state.makers.is_none() {
            let compositor = self.globals.bind(&queue, COMPOSITOR, ());
            let shm = self.globals.bind(&queue, 1..=1, ());
            state.makers = Some((compositor.map_err(|_| draws)?, shm.map_err(|_| draws)?));
        }
        let (Some((compositor, _)), Some(manager)) = (&state.makers, &state.manager) else {
            return Err(draws);
        };
        let cargo = Cargo {
            types,
            tag: fresh_tag(),
        };
        let names: Vec<_> = cargo.types.iter().map(|(name, _)| name.clone()).collect();
        let tag = cargo.tag.clone();
        let source = manager.create_data_source(&queue, cargo);
        for name in names {
            source.offer(name);
        }
        source.offer(tag);
        source.set_actions(actions);
        let icon = Icon {
            surface: compositor.create_surface(&queue, ()),
            buffer: None,
        };
        let seat = state.seats.get_mut(&name).expect("the seat holds a press");
        let origin = seat.press.over.as_ref().expect("the press holds a surface");
        seat.device
            .start_drag(Some(&source), origin, Some(&icon.surface), serial);
        state.outgoing = Some(Outgoing {
            seat: name,
            source,
            icon,
            action: None,
            is_asked: true,
            over: None,
        });
        let _ = self.connection.flush();
        Ok(())
    }
}

impl State {
    /// Returns the seat whose pointer holds a surface that `is_origin`, and the serial
    /// of the press. The seat of what the app handles comes first.
    fn holding(&self, is_origin: impl Fn(&WlSurface) -> bool) -> Option<(u32, u32)> {
        let acting = self.acting.and_then(|name| self.seats.get_key_value(&name));
        let mut each = acting.into_iter().chain(&self.seats);
        each.find_map(|(name, seat)| Some((*name, seat.press.holds(&is_origin)?)))
    }

    /// Shows nothing where no drag leaves the app.
    #[cfg(not(target_os = "linux"))]
    fn show(&mut self, _: &DragIcon, _: &QueueHandle<Self>) -> Option<()> {
        None
    }

    /// Gives the surface beside the pointer a picture, and returns whether there is
    /// memory for it.
    #[cfg(target_os = "linux")]
    fn show(&mut self, icon: &DragIcon, queue: &QueueHandle<Self>) -> Option<()> {
        let (Some(outgoing), Some((_, shm))) = (&mut self.outgoing, &self.makers) else {
            return Some(());
        };
        let (width, height) = icon.size;
        let mut memory = OutgoingBuffer::new(width, height).ok()?;
        let whole = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        memory.write(&icon.pixels, &[whole]).ok()?;
        let (width, height) = (width as i32, height as i32);
        let pool = shm.create_pool(memory.as_fd(), memory.size(), queue, ());
        let format = Format::Argb8888;
        let buffer = pool.create_buffer(0, width, height, width * 4, format, queue, ());
        pool.destroy();
        let surface = &outgoing.icon.surface;
        surface.set_buffer_scale(icon.scale as i32);
        surface.attach(Some(&buffer), icon.at.0, icon.at.1);
        surface.damage_buffer(0, 0, width, height);
        surface.commit();
        outgoing.icon.buffer = Some(buffer);
        Some(())
    }

    /// Ends the drag of the app, unless it is over.
    pub(super) fn end_drag(&mut self) {
        if let Some(outgoing) = self.outgoing.take() {
            outgoing.source.destroy();
            if let Some((offer, _, _)) = outgoing.over {
                offer.destroy();
            }
        }
    }

    /// Ends the drag of the app that the compositor refused or lost.
    pub(super) fn lose_drag(&mut self) {
        if self.outgoing.is_some() {
            self.end_drag();
            self.news.push(DragNews::Ended(None));
        }
    }

    /// Returns whether the drag of the app is that of the seat `name`.
    pub(super) fn drags_from(&self, name: u32) -> bool {
        self.outgoing.as_ref().is_some_and(|out| out.seat == name)
    }

    /// Finds from an `event` of the pointer of the seat `name` whether the compositor
    /// runs the drag that the app asked for. The pointer hears of the release only when
    /// it does not.
    pub(super) fn check_drag(&mut self, name: u32, event: &wl_pointer::Event) {
        let Some(outgoing) = self.outgoing.as_mut().filter(|out| out.seat == name) else {
            return;
        };
        match event {
            wl_pointer::Event::Button {
                button: PRIMARY,
                state: WEnum::Value(ButtonState::Released),
                ..
            } if outgoing.is_asked => self.lose_drag(),
            wl_pointer::Event::Enter { .. } | wl_pointer::Event::Leave { .. } => {
                outgoing.is_asked = false;
            }
            _ => {}
        }
    }

    /// Takes an `event` of the seat `name` that tells of the app's own drag, and hands
    /// back any other one.
    pub(super) fn carry(
        &mut self,
        name: u32,
        event: wl_data_device::Event,
        target: &mut impl FnMut(&WlSurface) -> (Option<SurfaceId>, bool),
    ) -> Option<wl_data_device::Event> {
        use wl_data_device::Event;
        let Some(outgoing) = self.outgoing.as_mut().filter(|out| out.seat == name) else {
            return Some(event);
        };
        let point = |x: f64, y: f64| Point {
            x: x as f32,
            y: y as f32,
        };
        match event {
            Event::Enter {
                serial,
                ref surface,
                x,
                y,
                id: Some(ref offer),
            } if outgoing.marks(offer) => {
                let tag = offer.data::<OfferTypes>().and_then(OfferTypes::tag);
                offer.accept(serial, tag);
                offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
                let (surface, _) = target(surface);
                outgoing.is_asked = false;
                outgoing.over = Some((offer.clone(), surface, point(x, y)));
                self.news.push(outgoing.place());
            }
            Event::Motion { x, y, .. } if let Some((_, _, at)) = &mut outgoing.over => {
                *at = point(x, y);
                self.news.push(outgoing.place());
            }
            Event::Leave if let Some((offer, _, _)) = outgoing.over.take() => {
                offer.destroy();
                self.news.push(DragNews::Over(None));
            }
            Event::Drop if let Some((offer, surface, at)) = outgoing.over.take() => {
                self.news.push(match surface {
                    Some(surface) => DragNews::Dropped(surface, at),
                    None => DragNews::Ended(None),
                });
                if outgoing.action.is_some() {
                    offer.finish();
                }
                offer.destroy();
                self.outgoing = None;
            }
            other => return Some(other),
        }
        None
    }

    /// Lets the drag of the app be over no surface while it is over `surface`, which
    /// hides.
    pub(super) fn forget_drag(&mut self, surface: SurfaceId) {
        if let Some((_, over, _)) = self.outgoing.as_mut().and_then(|out| out.over.as_mut()) {
            over.take_if(|over| *over == surface);
        }
    }
}

impl Outgoing {
    /// Returns whether `offer` is that of this drag.
    fn marks(&self, offer: &WlDataOffer) -> bool {
        let own = self.source.data::<Cargo>().map(|cargo| &cargo.tag);
        let tag = offer.data::<OfferTypes>().and_then(OfferTypes::tag);
        tag.is_some() && tag.as_ref() == own
    }
}

impl Dispatch<WlDataSource, Cargo> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        cargo: &Cargo,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let outgoing = state.outgoing.as_mut();
        let outgoing = outgoing.filter(|outgoing| outgoing.source == *source);
        let action = match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let mut each = cargo.types.iter();
                if let Some((_, bytes)) = each.find(|(name, _)| *name == mime_type) {
                    serve(Arc::clone(bytes), fd);
                }
                return;
            }
            wl_data_source::Event::Action { dnd_action } => {
                if let Some(outgoing) = outgoing {
                    outgoing.is_asked = false;
                    outgoing.action = match dnd_action {
                        WEnum::Value(DndAction::Copy) => Some(DragAction::Copy),
                        WEnum::Value(DndAction::Move) => Some(DragAction::Move),
                        _ => None,
                    };
                }
                return;
            }
            wl_data_source::Event::DndFinished => outgoing.as_ref().and_then(|out| out.action),
            wl_data_source::Event::Cancelled => None,
            _ => return,
        };
        if outgoing.is_some() {
            state.end_drag();
            state.news.push(DragNews::Ended(action));
        } else {
            source.destroy();
        }
    }
}

delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore WlBuffer);

/// Returns what other apps get of `payload`, under the names of its types.
fn types_of(payload: &DragPayload) -> Vec<Typed> {
    let texts = |text: &str| {
        let bytes: Arc<[u8]> = text.as_bytes().into();
        let each = TEXT_MIMES.iter();
        each.map(move |name| (String::from(*name), Arc::clone(&bytes)))
            .collect::<Vec<_>>()
    };
    let list = |uris: &[String]| {
        let lines: String = uris.iter().map(|uri| format!("{uri}\r\n")).collect();
        (String::from(URI_LIST_MIME), Arc::from(lines.into_bytes()))
    };
    match payload {
        DragPayload::Text(text) => texts(text),
        DragPayload::Uris(uris) => {
            let is_whole = |uri: &&String| !uri.is_empty() && !uri.contains(['\r', '\n']);
            let uris: Vec<_> = uris.iter().filter(is_whole).cloned().collect();
            if uris.is_empty() {
                return Vec::new();
            }
            let mut types = vec![list(&uris)];
            types.extend(texts(&uris.join("\n")));
            types
        }
        DragPayload::Files(paths) => {
            let paths = paths.iter().filter(|path| path.is_absolute());
            let uris: Vec<_> = paths.map(PathBuf::as_path).map(file_uri).collect();
            if uris.is_empty() {
                return Vec::new();
            }
            vec![list(&uris)]
        }
        DragPayload::Custom(name, bytes) => {
            let fits = (1..=LONGEST_TYPE).contains(&name.len()) && !name.contains('\0');
            let typed = || (name.clone(), Arc::from(bytes.as_slice()));
            fits.then(typed).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

/// Returns the URI of the file at `path`, whose bytes need not be UTF-8.
fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(byte.into());
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

#[cfg(test)]
#[path = "drag_out_tests.rs"]
mod tests;
