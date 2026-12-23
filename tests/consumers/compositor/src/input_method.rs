//! The input method, such as a program for Chinese or Japanese or a keyboard
//! on the screen. It types into the active field, which a client or the
//! compositor itself has.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;

use smithay::backend::renderer::utils::{RendererSurfaceState, with_renderer_surface_state};
use smithay::input::keyboard::{ModifiersState, xkb};
use smithay::reexports::rustix::fs::{MemfdFlags, memfd_create};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{
    ChangeCause, ContentHint, ContentPurpose, ZwpTextInputV3,
};
use smithay::reexports::wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_method_keyboard_grab_v2::{
    self, ZwpInputMethodKeyboardGrabV2,
};
use smithay::reexports::wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_method_manager_v2::{
    self, ZwpInputMethodManagerV2,
};
use smithay::reexports::wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_method_v2::{
    self, ZwpInputMethodV2,
};
use smithay::reexports::wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_popup_surface_v2::{
    self, ZwpInputPopupSurfaceV2,
};
use smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_keyboard::KeymapFormat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Serial};
use smithay::wayland::compositor::give_role;
use smudge::core::geometry::{Rect, Size};
use smudge::core::input::ImePurpose;
use smudge::core::window::PopupPlace;
use smudge::embed::{HostTextInput, InputMethodEdit, TextInputKey};

use crate::protocols::ClientState;
use crate::text_input::{Field, TextInputs, place_in};
use crate::{Compositor, Error, KEY_REPEAT};

/// The role of the surface with the suggestions.
const SUGGESTIONS: &str = "zwp_input_popup_surface_v2";

/// How many states of a field the compositor remembers. When there is another
/// one, it forgets the oldest, and an answer to that counts as too late.
const REMEMBERED: usize = 16;

/// The input method and the field that it types into.
pub struct InputMethod {
    /// The keymap for the keys that the input method takes.
    pub keymap: String,
    /// The keyboards of the program, and whether each has that keymap.
    pub keyboards: Vec<(ZwpVirtualKeyboardV1, Option<bool>)>,
    /// The object of the program that is the input method now.
    object: Option<ZwpInputMethodV2>,
    /// What the program gets the keys through, while it wants them.
    grab: Option<ZwpInputMethodKeyboardGrabV2>,
    /// The surfaces with suggestions, of which the newest shows.
    popups: Vec<(ZwpInputPopupSurfaceV2, WlSurface)>,
    /// The fields of the clients.
    pub clients: TextInputs,
    /// The field of the compositor itself. No client has the keyboard then.
    own: Option<HostTextInput>,
    /// How many times the program heard `done`, which it counts as well.
    dones: u32,
    /// The states of the active field, each with the number of the `done` that
    /// told it. It is empty while no field is active.
    told: Vec<(u32, State)>,
    /// What the program asked for since its last commit.
    edit: InputMethodEdit,
}

/// A state of a field that the program knows.
#[derive(Clone)]
enum State {
    Own(TextInputKey),
    /// The field of a client, after some commits of it.
    Client(ZwpTextInputV3, u32),
}

impl InputMethod {
    /// Offers the protocols to the clients. Only one that came through
    /// [`Compositor::connect_input_method`] may read and write what the user
    /// types elsewhere.
    pub fn new(display: &DisplayHandle) -> Result<InputMethod, Error> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        let keymap = xkb::Keymap::new_from_names(&context, "", "", "", "", None, flags);
        display.create_global::<Compositor, ZwpTextInputManagerV3, ()>(1, ());
        display.create_global::<Compositor, ZwpInputMethodManagerV2, ()>(1, ());
        display.create_global::<Compositor, ZwpVirtualKeyboardManagerV1, ()>(1, ());
        let keymap = keymap.ok_or("there is no keymap")?;
        Ok(InputMethod {
            keymap: keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1),
            keyboards: Vec::new(),
            object: None,
            grab: None,
            popups: Vec::new(),
            clients: TextInputs::default(),
            own: None,
            dones: 0,
            told: Vec::new(),
            edit: InputMethodEdit::default(),
        })
    }

    /// Follows the compositor's own field.
    pub fn follow(&mut self, field: Option<HostTextInput>) {
        let tells = |field: &Option<HostTextInput>| {
            let field = field.as_ref();
            field.is_some_and(|field| field.text.is_some())
        };
        let hides = tells(&self.own) && !tells(&field);
        self.own = field;
        self.tell(hides);
    }

    /// Follows the keyboard to another client.
    pub fn follow_client(&mut self, surface: Option<&WlSurface>) {
        if self.clients.set_focus(surface) {
            self.tell(false);
        }
    }

    /// Tells the program the state of the active field, which `starts` or goes
    /// on, or that there is none any more.
    pub fn tell(&mut self, starts: bool) {
        let Some(object) = &self.object else { return };
        let (state, field) = if let Some(own) = &self.own {
            (State::Own(own.key), Field::from(own))
        } else if let Some((client, commits, field)) = self.clients.active() {
            (State::Client(client.clone(), commits), field.clone())
        } else {
            if !self.told.is_empty() {
                self.told.clear();
                object.deactivate();
                object.done();
                self.dones = self.dones.wrapping_add(1);
            }
            return;
        };
        if starts || self.told.is_empty() {
            object.activate();
            self.told.clear();
            self.edit = InputMethodEdit::default();
        }
        if let Some((text, cursor, anchor)) = field.text {
            object.surrounding_text(text, cursor, anchor);
        }
        object.text_change_cause(field.cause.unwrap_or(ChangeCause::InputMethod));
        if let Some((hint, purpose)) = field.content {
            object.content_type(hint, purpose);
        }
        object.done();
        self.dones = self.dones.wrapping_add(1);
        if self.told.len() == REMEMBERED {
            self.told.remove(0);
        }
        self.told.push((self.dones, state));
    }

    /// What the program takes the keys through, if it does. A menu without a
    /// field keeps them.
    pub fn key_taker(&self, has_menu: bool) -> Option<ZwpInputMethodKeyboardGrabV2> {
        let takes = self.own.is_some() || !has_menu;
        self.grab.clone().filter(|_| takes)
    }

    /// Tells the program which modifiers are held.
    pub fn send_modifiers(&self, held: ModifiersState, serial: Serial) {
        if let Some(grab) = &self.grab {
            let held = held.serialized;
            let (down, latched, locked) = (held.depressed, held.latched, held.locked);
            grab.modifiers(serial.into(), down, latched, locked, held.layout_effective);
        }
    }
}

/// Describes a field of the compositor as clients describe theirs.
impl From<&HostTextInput> for Field {
    fn from(own: &HostTextInput) -> Field {
        let mut hint = ContentHint::None;
        if own.sensitive {
            hint |= ContentHint::SensitiveData;
        }
        if own.multiline {
            hint |= ContentHint::Multiline;
        }
        let purpose = match own.purpose {
            ImePurpose::Password => {
                hint |= ContentHint::HiddenText;
                ContentPurpose::Password
            }
            ImePurpose::Number => ContentPurpose::Number,
            ImePurpose::Email => ContentPurpose::Email,
            _ => ContentPurpose::Normal,
        };
        let text = own.text.as_ref();
        Field {
            text: text.map(|text| {
                let (cursor, anchor) = (text.cursor() as u32, text.anchor() as u32);
                (text.text().to_owned(), cursor, anchor)
            }),
            cause: Some(match own.by_input_method {
                true => ChangeCause::InputMethod,
                false => ChangeCause::Other,
            }),
            content: Some((hint, purpose)),
            caret: own.area,
        }
    }
}

impl Compositor {
    /// Types what the program sent into the field that it knew when it had
    /// counted `serial` of the `done`. What it sent for a field that is not
    /// active any more is dropped, and so is an answer to a state that the
    /// compositor does not remember.
    fn write(&mut self, serial: u32) {
        let method = &mut self.input_method;
        let edit = std::mem::take(&mut method.edit);
        let mut told = method.told.iter();
        match told.find(|(done, _)| *done == serial) {
            Some((_, State::Client(field, commits))) => {
                method.clients.write(field, *commits, edit);
            }
            Some((_, State::Own(key))) => {
                self.bars.app.compose(*key, edit);
                self.answer_requests();
            }
            None => {}
        }
    }

    /// Lets the program have the keys. The file with the keymap ends with a
    /// zero, and is a copy of its own that the program may map as it likes.
    fn lend_keyboard(&mut self, grab: ZwpInputMethodKeyboardGrabV2) -> std::io::Result<()> {
        let keymap = self.input_method.keymap.as_bytes();
        let mut file = File::from(memfd_create("keymap", MemfdFlags::CLOEXEC)?);
        file.write_all(keymap)?;
        file.write_all(&[0])?;
        let (rate, delay) = KEY_REPEAT;
        grab.repeat_info(rate, delay);
        grab.keymap(KeymapFormat::XkbV1, file.as_fd(), keymap.len() as u32 + 1);
        self.input_method.grab = Some(grab);
        if let Some(keyboard) = self.seat.get_keyboard() {
            let serial = SERIAL_COUNTER.next_serial();
            self.input_method
                .send_modifiers(keyboard.modifier_state(), serial);
        }
        Ok(())
    }

    /// Whether a surface shows the suggestions of the input method.
    pub fn is_suggestions(&self, surface: &WlSurface) -> bool {
        let mut popups = self.input_method.popups.iter();
        popups.any(|(_, shown)| shown == surface)
    }

    /// Finds the suggestions and their corner on the output, next to the caret
    /// of the active field. They get no pointer.
    pub fn suggestions(&self) -> Option<(WlSurface, Point<i32, Logical>)> {
        let method = &self.input_method;
        let view = |state: &mut RendererSurfaceState| state.surface_size();
        let popups = method.popups.iter().rev().map(|(_, surface)| surface);
        let (surface, size) = popups
            .filter(|surface| surface.is_alive())
            .find_map(|surface| Some((surface, with_renderer_surface_state(surface, view)??)))?;
        let (corner, caret) = if let Some(own) = &method.own {
            (self.menu.as_ref()?.place.to_f64(), own.area)
        } else {
            let parent = method.clients.surface()?;
            let mut windows = self.windows.iter().filter(|framed| framed.is_mapped);
            let corner = windows.find_map(|framed| framed.place_of(parent))?;
            (corner, method.clients.active()?.2.caret)
        };
        let (x, y) = (corner.x as f32, corner.y as f32);
        let whole = self.output_size();
        let room = Rect::new(-x, -y, whole.w as f32 - x, whole.h as f32 - y);
        let size = Size::new(size.w as f32, size.h as f32);
        let area = PopupPlace::new(caret).place(size, room);
        let place = Point::from((f64::from(x + area.x0), f64::from(y + area.y0)));
        Some((surface.clone(), place.to_i32_round()))
    }
}

/// Whether the compositor started this client as the input method.
pub fn is_trusted(client: &Client) -> bool {
    let state = client.get_data::<ClientState>();
    state.is_some_and(|state| state.is_input_method)
}

impl GlobalDispatch<ZwpInputMethodManagerV2, ()> for Compositor {
    fn bind(
        _: &mut Compositor,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwpInputMethodManagerV2>,
        (): &(),
        init: &mut DataInit<'_, Compositor>,
    ) {
        init.init(manager, ());
    }

    fn can_view(client: Client, (): &()) -> bool {
        is_trusted(&client)
    }
}

impl Dispatch<ZwpInputMethodManagerV2, ()> for Compositor {
    fn request(
        compositor: &mut Compositor,
        _: &Client,
        _: &ZwpInputMethodManagerV2,
        request: zwp_input_method_manager_v2::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Compositor>,
    ) {
        let zwp_input_method_manager_v2::Request::GetInputMethod { input_method, .. } = request
        else {
            return;
        };
        let object = init.init(input_method, ());
        if compositor.input_method.object.is_some() {
            object.unavailable();
            return;
        }
        let method = &mut compositor.input_method;
        method.object = Some(object);
        method.dones = 0;
        method.tell(true);
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for Compositor {
    fn request(
        compositor: &mut Compositor,
        _: &Client,
        object: &ZwpInputMethodV2,
        request: zwp_input_method_v2::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Compositor>,
    ) {
        use zwp_input_method_v2::Request;

        let method = &mut compositor.input_method;
        let is_current = method.object.as_ref() == Some(object);
        match request {
            Request::GetInputPopupSurface { id, surface } => {
                let popup = init.init(id, ());
                let is_taken = method.popups.iter().any(|(_, shown)| *shown == surface);
                if is_taken || give_role(&surface, SUGGESTIONS).is_err() {
                    object.post_error(0u32, "the surface has a role");
                } else if is_current {
                    method.popups.push((popup, surface));
                    compositor.screen.changed = true;
                }
            }
            Request::GrabKeyboard { keyboard } => {
                let grab = init.init(keyboard, ());
                if is_current && let Err(error) = compositor.lend_keyboard(grab) {
                    eprintln!("the input method gets no keymap: {error}");
                }
            }
            _ if !is_current => {}
            Request::CommitString { text } => method.edit.commit = text,
            Request::SetPreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                let cursor = place_in(&text, cursor_begin).zip(place_in(&text, cursor_end));
                (method.edit.preedit, method.edit.preedit_cursor) = (text, cursor);
            }
            Request::DeleteSurroundingText {
                before_length,
                after_length,
            } => {
                method.edit.delete_before = before_length as usize;
                method.edit.delete_after = after_length as usize;
            }
            Request::Commit { serial } => compositor.write(serial),
            _ => {}
        }
    }

    fn destroyed(compositor: &mut Compositor, _: ClientId, object: &ZwpInputMethodV2, (): &()) {
        let method = &mut compositor.input_method;
        if method.object.as_ref() != Some(object) {
            return;
        }
        method.object = None;
        let grab = method.grab.take();
        method.popups.clear();
        method.told.clear();
        method.clients.end_composition();
        if let Some(own) = &method.own {
            let nothing = InputMethodEdit::default();
            compositor.bars.app.compose(own.key, nothing);
        }
        compositor.screen.changed = true;
        if let Some(grab) = grab {
            compositor.end_loans(&grab);
        }
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, ()> for Compositor {
    fn request(
        _: &mut Compositor,
        _: &Client,
        _: &ZwpInputMethodKeyboardGrabV2,
        _: zwp_input_method_keyboard_grab_v2::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Compositor>,
    ) {
    }

    fn destroyed(
        compositor: &mut Compositor,
        _: ClientId,
        grab: &ZwpInputMethodKeyboardGrabV2,
        (): &(),
    ) {
        if compositor.input_method.grab.as_ref() == Some(grab) {
            compositor.input_method.grab = None;
        }
        compositor.end_loans(grab);
    }
}

impl Dispatch<ZwpInputPopupSurfaceV2, ()> for Compositor {
    fn request(
        _: &mut Compositor,
        _: &Client,
        _: &ZwpInputPopupSurfaceV2,
        _: zwp_input_popup_surface_v2::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Compositor>,
    ) {
    }

    fn destroyed(
        compositor: &mut Compositor,
        _: ClientId,
        popup: &ZwpInputPopupSurfaceV2,
        (): &(),
    ) {
        let popups = &mut compositor.input_method.popups;
        popups.retain(|(shown, _)| shown != popup);
        compositor.screen.changed = true;
    }
}
