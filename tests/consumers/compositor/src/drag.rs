//! Drags from one program into another, which the app that draws the panel and
//! the launcher takes part in like any program.
//!
//! The toolkit carries a drag between the clients. It knows nothing of the
//! surfaces of the app, so this hands the drag over between the two.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::thread;

use smithay::backend::allocator::Fourcc;
use smithay::backend::input::ButtonState;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::input::Seat;
use smithay::input::pointer::GrabStartData;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken};
use smithay::reexports::rustix::fs::{OFlags, fcntl_setfl};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::DndAction;
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Transform};
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, ServerDndGrabHandler, SourceMetadata, start_dnd, with_source_metadata,
};
use smudge::commands::SurfaceId;
use smudge::core::drag::DragAction;
use smudge::core::dropped_file::DroppedFile;
use smudge::core::geometry::Point as AppPoint;
use smudge::core::input::InputEvent;
use smudge::embed::{HostDrag, HostDragIcon, dropped_files};

use crate::pointer::{Hold, Target};
use crate::{Compositor, Error, LEFT_BUTTON};

/// The type that a program offers files under.
const FILES: &str = "text/uri-list";

/// The most bytes of a list of files that the compositor reads.
const LONGEST: usize = 1024 * 1024;

/// A drag that goes along with the pointer.
pub struct Dragging {
    from: Origin,
    icon: Icon,
    /// Where the picture starts from the pointer.
    pub offset: Point<i32, Logical>,
    /// The buttons that the toolkit takes for held until the drop.
    buttons: Vec<u32>,
    /// The surface of the app that the drag is over.
    on: Option<SurfaceId>,
    /// The files, once the client was asked for them and has answered.
    files: Files,
}

/// Where a drag comes from.
enum Origin {
    /// A client, which leaves the source out when the drag is for itself.
    Client(Option<WlDataSource>),
    /// A surface of the app.
    App,
}

/// The picture beside the pointer.
enum Icon {
    None,
    Client(WlSurface),
    App(MemoryRenderBuffer),
}

/// What is known of the files that a client drags.
enum Files {
    /// Nobody asked for them.
    Unasked,
    Asked,
    Known(Vec<DroppedFile>),
}

/// The files that a client is asked for.
pub struct Incoming {
    source: RegistrationToken,
    /// Where they fell while the client had not answered yet.
    dropped: Option<(SurfaceId, AppPoint)>,
}

/// What the clients get of a drag from the app. A client asks for it after the
/// drop.
pub struct Outgoing {
    drag: HostDrag,
    /// What the client does with it.
    action: Option<DragAction>,
}

impl Dragging {
    fn new(from: Origin, icon: Icon, buttons: Vec<u32>) -> Dragging {
        Dragging {
            from,
            icon,
            offset: Point::default(),
            buttons,
            on: None,
            files: Files::Unasked,
        }
    }

    /// Whether a surface of a client is the picture.
    pub fn is_icon(&self, surface: &WlSurface) -> bool {
        matches!(&self.icon, Icon::Client(icon) if icon == surface)
    }

    /// The surface of a client that is the picture, and where it starts.
    pub fn client_icon(&self) -> Option<(&WlSurface, Point<i32, Logical>)> {
        match &self.icon {
            Icon::Client(surface) if surface.is_alive() => Some((surface, self.offset)),
            _ => None,
        }
    }

    /// What shows the picture of the app with the pointer at a place on the
    /// output.
    ///
    /// # Errors
    ///
    /// Returns an error when the renderer cannot take the picture.
    pub fn app_icon(
        &self,
        pointer: Point<f64, Logical>,
        scale: f64,
        renderer: &mut PixmanRenderer,
    ) -> Result<Option<MemoryRenderBufferRenderElement<PixmanRenderer>>, Error> {
        let Icon::App(picture) = &self.icon else {
            return Ok(None);
        };
        let corner = (pointer + self.offset.to_f64()).to_physical(scale);
        let kind = Kind::Cursor;
        let element = MemoryRenderBufferRenderElement::from_buffer(
            renderer, corner, picture, None, None, None, kind,
        )?;
        Ok(Some(element))
    }

    /// The source of the files, if a client drags any.
    fn files_from(&self) -> Option<&WlDataSource> {
        let Origin::Client(Some(source)) = &self.from else {
            return None;
        };
        let has_files = |data: &SourceMetadata| data.mime_types.iter().any(|kind| kind == FILES);
        let offers = with_source_metadata(source, has_files).unwrap_or_default();
        (offers && source.is_alive()).then_some(source)
    }
}

impl Compositor {
    /// Lets a drag that began on a surface of the app go along with the pointer.
    /// The press ends for that surface.
    pub fn start_app_drag(&mut self, surface: SurfaceId, drag: HostDrag) {
        if !matches!(self.hold, Some(Hold::Drawn(held, _)) if held == surface) {
            self.bars.app.end_drag(None);
            return;
        }
        let mut actions = DndAction::empty();
        for (action, name) in [
            (DragAction::Copy, DndAction::Copy),
            (DragAction::Move, DndAction::Move),
        ] {
            if drag.actions.contains(action) {
                actions |= name;
            }
        }
        let metadata = SourceMetadata {
            mime_types: drag.types().into_iter().map(|(name, _)| name).collect(),
            dnd_action: actions,
        };
        let from_press = GrabStartData {
            focus: None,
            button: LEFT_BUTTON,
            location: self.pointer,
        };
        let serial = SERIAL_COUNTER.next_serial();
        let (display, seat) = (self.display.clone(), self.seat.clone());
        start_dnd(
            &display,
            &seat,
            self,
            serial,
            Some(from_press),
            None,
            metadata,
        );
        self.outgoing = Some(Outgoing { drag, action: None });
        self.drag = Some(Dragging::new(Origin::App, Icon::None, vec![LEFT_BUTTON]));
        self.hold = Some(Hold::Drag);
        self.tell(surface, InputEvent::pointer_left());
        self.drag_moved();
    }

    /// Shows the picture of a drag of the app beside the pointer.
    pub fn show_app_icon(&mut self, icon: &HostDragIcon) {
        let Some(drag) = &mut self.drag else { return };
        let size = (icon.width as i32, icon.height as i32);
        let scale = icon.scale as i32;
        let (format, upright) = (Fourcc::Argb8888, Transform::Normal);
        let picture =
            MemoryRenderBuffer::from_slice(&icon.pixels, format, size, scale, upright, None);
        drag.icon = Icon::App(picture);
        drag.offset = (icon.offset.x as i32, icon.offset.y as i32).into();
        self.screen.changed = true;
    }

    /// Tells whatever is below the pointer that the drag is there, and what it
    /// left that it is gone.
    pub fn drag_moved(&mut self) {
        self.over = self.under(self.pointer);
        self.screen.changed = true;
        let place = match &self.over {
            Some(Target::Client(_, surface, place)) => Some((surface.clone(), *place)),
            _ => None,
        };
        self.move_on_client(place);
        let drawn = self.over.as_ref().and_then(Target::drawn);
        let at = drawn.map(|surface| (surface, self.place_on(surface)));
        match &self.drag {
            Some(drag) if matches!(drag.from, Origin::App) => self.bars.app.drag_over(at),
            Some(_) => self.files_over(at),
            None => {}
        }
        self.answer_requests();
    }

    /// Tells the surfaces of the app where the files of a client are. The first
    /// one that they are over is the reason to ask the client for them.
    fn files_over(&mut self, at: Option<(SurfaceId, AppPoint)>) {
        let Some(drag) = &mut self.drag else { return };
        let Some(source) = drag.files_from().cloned() else {
            return;
        };
        let on = at.map(|(surface, _)| surface);
        let left = std::mem::replace(&mut drag.on, on).filter(|left| Some(*left) != on);
        let asks = on.is_some() && matches!(drag.files, Files::Unasked);
        if asks {
            drag.files = Files::Asked;
        }
        let files = match &drag.files {
            Files::Known(files) => files.clone(),
            Files::Unasked | Files::Asked => Vec::new(),
        };
        if let Some(left) = left {
            let app = &mut self.bars.app;
            app.handle_event(left, InputEvent::FileHoverCancelled);
        }
        if asks && let Err(error) = self.ask_for_files(&source) {
            eprintln!("the files of a drag are not known: {error}");
        }
        if let Some((surface, position)) = at {
            let event = InputEvent::FileHovered { files, position };
            self.bars.app.handle_event(surface, event);
        }
    }

    /// Asks a client for the files that it drags, and reads its answer whenever
    /// some of it arrives.
    fn ask_for_files(&mut self, source: &WlDataSource) -> Result<(), Error> {
        self.forget_incoming();
        let (mut answer, end) = std::io::pipe()?;
        fcntl_setfl(&answer, OFlags::NONBLOCK)?;
        source.send(FILES.to_owned(), end.as_fd());
        let watched = answer.try_clone()?;
        let watched = Generic::new(watched, Interest::READ, Mode::Level);
        let mut list = Vec::new();
        let source = self
            .events
            .insert_source(watched, move |_, _, compositor| {
                let mut part = [0; 4096];
                loop {
                    match answer.read(&mut part) {
                        Ok(read) if read > 0 && list.len() < LONGEST => {
                            list.extend_from_slice(&part[..read]);
                        }
                        Ok(_) => break,
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            return Ok(PostAction::Continue);
                        }
                        Err(error) if error.kind() == ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
                compositor.files_arrived(dropped_files(&list));
                Ok(PostAction::Remove)
            })?;
        self.incoming = Some(Incoming {
            source,
            dropped: None,
        });
        Ok(())
    }

    /// Hands the files to the surface where they fell, or keeps them for the
    /// drag that still goes on.
    fn files_arrived(&mut self, files: Vec<DroppedFile>) {
        let dropped = self.incoming.take().and_then(|incoming| incoming.dropped);
        if let Some((surface, position)) = dropped {
            self.tell(surface, InputEvent::FileDropped { files, position });
        } else if let Some(drag) = &mut self.drag {
            drag.files = Files::Known(files);
            self.drag_moved();
        }
    }

    /// Stops waiting for the files of an earlier drag.
    fn forget_incoming(&mut self) {
        if let Some(incoming) = self.incoming.take() {
            self.events.remove(incoming.source);
        }
    }

    /// Drops what is dragged where the pointer is, after the last button came
    /// up.
    pub fn drop_drag(&mut self) {
        let drawn = self.over.as_ref().and_then(Target::drawn);
        let at = drawn.map(|surface| (surface, self.place_on(surface)));
        let Some(drag) = self.drag.take() else { return };
        if let Some((surface, position)) = at {
            match (drag.from, drag.files) {
                (Origin::App, _) => {
                    self.outgoing = None;
                    self.bars.app.drop_drag(surface, position);
                }
                (Origin::Client(_), Files::Known(files)) => {
                    let event = InputEvent::FileDropped { files, position };
                    self.bars.app.handle_event(surface, event);
                }
                (Origin::Client(_), Files::Asked) => {
                    let app = &mut self.bars.app;
                    app.handle_event(surface, InputEvent::FileHoverCancelled);
                    if let Some(incoming) = &mut self.incoming {
                        incoming.dropped = Some((surface, position));
                    }
                }
                (Origin::Client(_), Files::Unasked) => {}
            }
        }
        if self
            .incoming
            .as_ref()
            .is_some_and(|incoming| incoming.dropped.is_none())
        {
            self.forget_incoming();
        }
        for button in drag.buttons {
            self.button_on_client(button, ButtonState::Released);
        }
        self.screen.changed = true;
        self.answer_requests();
    }

    /// Ends a drag without a drop, as Escape does and the loss of the mouse.
    pub fn cancel_drag(&mut self) {
        if self.drag.is_none() {
            return;
        }
        self.move_on_client(None);
        self.forget_drag();
        let serial = SERIAL_COUNTER.next_serial();
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.unset_grab(self, serial, self.pointer_time);
        }
        self.answer_requests();
    }

    /// Lets go of a drag that is over, and tells the app. The buttons that are
    /// still down belong to nothing.
    fn forget_drag(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        if let Some(surface) = drag.on {
            let app = &mut self.bars.app;
            app.handle_event(surface, InputEvent::FileHoverCancelled);
            self.forget_incoming();
        }
        if matches!(drag.from, Origin::App) {
            self.outgoing = None;
            self.bars.app.end_drag(None);
        }
        self.hold = Some(Hold::Nothing);
        self.screen.changed = true;
    }
}

/// The drags of the clients. The toolkit checks that one answers the press of
/// its client.
impl ClientDndGrabHandler for Compositor {
    fn started(&mut self, source: Option<WlDataSource>, icon: Option<WlSurface>, _: Seat<Self>) {
        if let Some(icon) = &icon {
            self.output.enter(icon);
        }
        let icon = icon.map_or(Icon::None, Icon::Client);
        let buttons = self.buttons.clone();
        self.drag = Some(Dragging::new(Origin::Client(source), icon, buttons));
        self.hold = Some(Hold::Drag);
        self.screen.changed = true;
    }

    /// The toolkit also ends a drag whose client is gone.
    fn dropped(&mut self, _: Option<WlSurface>, _: bool, _: Seat<Self>) {
        self.forget_drag();
    }
}

/// The drags of the app, as the clients answer them.
impl ServerDndGrabHandler for Compositor {
    fn action(&mut self, action: DndAction, _: Seat<Self>) {
        if let Some(outgoing) = &mut self.outgoing {
            outgoing.action = match action {
                DndAction::Copy => Some(DragAction::Copy),
                DndAction::Move => Some(DragAction::Move),
                _ => None,
            };
        }
    }

    /// Nobody took the drop.
    fn cancelled(&mut self, _: Seat<Self>) {
        if self.outgoing.take().is_some() {
            self.bars.app.end_drag(None);
        }
    }

    /// Writes from a thread, because the client reads whenever it likes.
    fn send(&mut self, kind: String, to: OwnedFd, _: Seat<Self>) {
        let types = self.outgoing.as_ref().map(|outgoing| outgoing.drag.types());
        let mut types = types.unwrap_or_default().into_iter();
        let Some((_, bytes)) = types.find(|(name, _)| *name == kind) else {
            return;
        };
        let write = move || File::from(to).write_all(&bytes);
        if let Err(error) = thread::Builder::new().spawn(write) {
            eprintln!("a drop was not sent: {error}");
        }
    }

    /// The client has everything.
    fn finished(&mut self, _: Seat<Self>) {
        if let Some(outgoing) = self.outgoing.take() {
            self.bars.app.end_drag(outgoing.action);
        }
    }
}
