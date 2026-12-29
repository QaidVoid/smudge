//! The keyboard, which either a client or the window menu has.

use std::collections::HashSet;

use smithay::backend::input::KeyState;
use smithay::input::keyboard::{KeyboardTarget, Keycode, Keysym, ModifiersState, keysyms};
use smithay::reexports::wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2;
use smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::SERIAL_COUNTER;
use smudge::commands::SurfaceId;
use smudge::core::input::{InputEvent, KeyEvent, Modifiers};
use smudge::embed::key_from_keysym;

use crate::Compositor;
use crate::title_bars::HEIGHT;

/// A key that somebody takes for held. There is one for each code, whether the
/// user or the input method presses it.
///
/// Whoever hears a key go down hears it come up once, whatever happens in
/// between, because a client repeats a key until then.
pub struct HeldKey {
    code: Keycode,
    /// Whether the user holds it.
    is_down: bool,
    /// Who heard it go down and not come up, and as what.
    heard: Option<(Listener, Stroke)>,
    /// The keyboard of the input method that it went down on, if any.
    typed_by: Option<ZwpVirtualKeyboardV1>,
    /// What the input method heard it through, until the key came up and back.
    lent: Option<ZwpInputMethodKeyboardGrabV2>,
}

/// A press that the input method got first.
pub struct LentKey {
    code: Keycode,
    /// The time of the press, which the input method hands back with it.
    time: u32,
    stroke: Stroke,
    /// Who had the keyboard then, and gets the key if that is still so.
    listener: Listener,
}

/// How many presses the compositor remembers for the input method. When there
/// is another one, it forgets the oldest.
const LENT: usize = 64;

/// What a key stands for with the modifiers that are held.
type Stroke = (ModifiersState, Keysym);

/// Who has the keyboard, or got a key.
#[derive(Clone, PartialEq)]
enum Listener {
    /// The compositor, which acted on the key.
    Compositor,
    Menu(SurfaceId),
    /// The client with the keyboard. The seat tells another one that gets the
    /// keyboard which of these keys are down.
    Client(Option<WlSurface>),
}

impl Compositor {
    /// Presses or releases a key. The logo key with F10 opens the menu of the
    /// active window, with F2 the field for its name and with F3 the launcher.
    /// Each has the keyboard until Escape or a choice closes it. Escape also ends
    /// a drag without a drop.
    ///
    /// An input method that wants the keys gets each one first and hands back
    /// what it has no use for. A key that is pressed twice comes up in between.
    pub fn key(&mut self, code: Keycode, state: KeyState, time: u32) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let pressed = state == KeyState::Pressed;
        let is_down = |key: &HeldKey| key.code == code && key.is_down;
        if pressed && self.held_keys.iter().any(is_down) {
            self.key(code, KeyState::Released, time);
        }
        let (stroke, new_modifiers) =
            keyboard.input_intercept(self, code, state, |_, held, key| {
                (*held, key.modified_sym())
            });
        let had = keyboard.current_focus();
        let forwards = if pressed {
            self.strokes.clear();
            self.press_key(code, stroke, time)
        } else {
            self.release_key(code, time)
        };
        if forwards {
            self.forward(code, state, time, new_modifiers);
        }
        if new_modifiers {
            let serial = SERIAL_COUNTER.next_serial();
            self.input_method.send_modifiers(stroke.0, serial);
            if let Some(client) = had.filter(|_| !forwards) {
                let seat = self.seat.clone();
                KeyboardTarget::modifiers(&client, &seat, self, stroke.0, serial);
            }
        }
    }

    /// Finds who gets a key that the user pressed, and returns whether that is
    /// the client with the keyboard.
    fn press_key(&mut self, code: Keycode, stroke: Stroke, time: u32) -> bool {
        let (held, sym) = stroke;
        let key = self.held_key(code);
        (key.is_down, key.lent) = (true, None);
        if self.drag.is_some() && sym.raw() == keysyms::KEY_Escape {
            self.hear(code, Listener::Compositor, stroke, time);
            self.cancel_drag();
            return false;
        }
        let opens = [keysyms::KEY_F2, keysyms::KEY_F3, keysyms::KEY_F10];
        if held.logo && opens.contains(&sym.raw()) {
            self.hear(code, Listener::Compositor, stroke, time);
            let active = self.active().map(|framed| framed.bar.id());
            match (sym.raw(), active) {
                (keysyms::KEY_F3, _) => self.open_launcher(),
                (keysyms::KEY_F2, Some(active)) => self.open_rename(active),
                (_, Some(active)) => self.open_menu(active, (0, HEIGHT)),
                (_, None) => {}
            }
            return false;
        }
        let listener = self.listener();
        if let Some(grab) = self.input_method.key_taker(self.menu.is_some()) {
            send_key(&grab, code, KeyState::Pressed, time);
            self.held_key(code).lent = Some(grab);
            if self.lent_keys.len() == LENT {
                self.lent_keys.remove(0);
            }
            self.lent_keys.push(LentKey {
                code,
                time,
                stroke,
                listener,
            });
            return false;
        }
        self.hear(code, listener, stroke, time)
    }

    /// Releases a key of the user, and returns whether the client with the
    /// keyboard has to hear of that. The input method hears of it first if it
    /// heard of the press.
    fn release_key(&mut self, code: Keycode, time: u32) -> bool {
        let key = self.held_key(code);
        if !std::mem::take(&mut key.is_down) {
            return false;
        }
        if let Some(grab) = &key.lent {
            send_key(grab, code, KeyState::Released, time);
            return false;
        }
        self.unhear(code)
    }

    /// Finds what is known of a key, and forgets the keys that nobody holds.
    fn held_key(&mut self, code: Keycode) -> &mut HeldKey {
        self.held_keys
            .retain(|key| key.is_down || key.heard.is_some() || key.lent.is_some());
        let mut keys = self.held_keys.iter();
        let index = keys.position(|key| key.code == code);
        let index = index.unwrap_or_else(|| {
            self.held_keys.push(HeldKey {
                code,
                is_down: false,
                heard: None,
                typed_by: None,
                lent: None,
            });
            self.held_keys.len() - 1
        });
        &mut self.held_keys[index]
    }

    /// The keys that the client with the keyboard takes for held.
    pub fn keys_heard(&self) -> HashSet<Keycode> {
        let keys = self.held_keys.iter();
        keys.filter(|key| matches!(key.heard, Some((Listener::Client(_), _))))
            .map(|key| key.code)
            .collect()
    }

    /// Returns who has the keyboard.
    fn listener(&self) -> Listener {
        if let Some(menu) = &self.menu {
            return Listener::Menu(menu.drawn.id());
        }
        let keyboard = self.seat.get_keyboard();
        Listener::Client(keyboard.and_then(|keyboard| keyboard.current_focus()))
    }

    /// Lets `listener` hear a key go down, after it came up for whoever heard
    /// it before. Returns whether that is left to do, because a client gets
    /// it. Escape closes the menu.
    fn hear(&mut self, code: Keycode, listener: Listener, stroke: Stroke, time: u32) -> bool {
        if self.unhear(code) {
            self.forward(code, KeyState::Released, time, false);
        }
        let closes = matches!(listener, Listener::Menu(_)) && stroke.1.raw() == keysyms::KEY_Escape;
        let listener = match closes {
            true => Listener::Compositor,
            false => listener,
        };
        self.held_key(code).heard = Some((listener.clone(), stroke));
        match listener {
            Listener::Menu(menu) => self.key_to_menu(menu, stroke, true),
            Listener::Compositor if closes => self.close_menu(),
            Listener::Compositor => {}
            Listener::Client(_) => return true,
        }
        false
    }

    /// Lets whoever heard a key go down hear it come up. Returns whether that
    /// is left to do, because a client heard it.
    fn unhear(&mut self, code: Keycode) -> bool {
        let key = self.held_key(code);
        key.typed_by = None;
        match key.heard.take() {
            Some((Listener::Menu(menu), stroke)) => {
                self.key_to_menu(menu, stroke, false);
                false
            }
            Some((Listener::Client(_), _)) => true,
            Some((Listener::Compositor, _)) | None => false,
        }
    }

    /// Sends a key to the client with the keyboard.
    fn forward(&mut self, code: Keycode, state: KeyState, time: u32, new_modifiers: bool) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        let client = keyboard.current_focus();
        self.strokes.extend(client.map(|client| (serial, client)));
        keyboard.input_forward(self, code, state, serial, time, new_modifiers);
    }

    /// Takes a key from a keyboard of the input method, which hands back one
    /// of the user or types one by itself, and gives it to who has the
    /// keyboard. One that comes back after the keyboard went elsewhere is
    /// dropped, and a menu gets only the keys of the user.
    pub fn typed_key(
        &mut self,
        keyboard: &ZwpVirtualKeyboardV1,
        code: Keycode,
        pressed: bool,
        time: u32,
    ) {
        if !pressed {
            let key = self.held_key(code);
            key.lent.take_if(|_| !key.is_down);
            if key.typed_by.as_ref() == Some(keyboard) && self.unhear(code) {
                self.forward(code, KeyState::Released, time, false);
            }
            return;
        }
        let listener = self.listener();
        let stroke = match self.returned(code, time) {
            Some(lent) if lent.listener == listener => lent.stroke,
            None if matches!(listener, Listener::Client(Some(_))) => Default::default(),
            _ => return,
        };
        self.strokes.clear();
        if self.hear(code, listener, stroke, time) {
            self.forward(code, KeyState::Pressed, time, false);
        }
        self.held_key(code).typed_by = Some(keyboard.clone());
    }

    /// Finds the press that comes back, by its time or else the last one of
    /// the key. The input method had its use for the earlier ones.
    fn returned(&mut self, code: Keycode, time: u32) -> Option<LentKey> {
        let mut keys = self.lent_keys.iter();
        let index = keys
            .rposition(|key| key.code == code && key.time == time)
            .or_else(|| self.lent_keys.iter().rposition(|key| key.code == code))?;
        let found = self.lent_keys.remove(index);
        let mut at = 0;
        self.lent_keys.retain(|key| {
            at += 1;
            key.code != code || at > index
        });
        Some(found)
    }

    /// Releases the keys that are down on a keyboard of the input method which
    /// is gone.
    pub fn release_typed(&mut self, keyboard: &ZwpVirtualKeyboardV1) {
        self.release_keys(|key| key.typed_by.as_ref() == Some(keyboard));
    }

    /// Takes the keys back that the input method heard through `grab`, which
    /// ended, and releases those that came up in between.
    pub fn end_loans(&mut self, grab: &ZwpInputMethodKeyboardGrabV2) {
        self.release_keys(|key| {
            let was_lent = key.lent.take_if(|lent| lent == grab).is_some();
            was_lent && !key.is_down
        });
    }

    fn release_keys(&mut self, is_up: impl FnMut(&mut HeldKey) -> bool) {
        let mut is_up = is_up;
        let keys = self.held_keys.iter_mut();
        let codes: Vec<_> = keys
            .filter_map(|key| is_up(key).then_some(key.code))
            .collect();
        for code in codes {
            if self.unhear(code) {
                self.forward(code, KeyState::Released, 0, false);
            }
        }
    }

    fn key_to_menu(&mut self, menu: SurfaceId, (held, sym): Stroke, pressed: bool) {
        if let Some(event) = key_event(&held, sym, pressed) {
            self.tell(menu, InputEvent::Key(event));
        }
    }

    /// Gives the keyboard to the menu, or without one to the active client.
    /// Only one of them has it, because a client repeats a held key by itself
    /// until it hears of the release or loses the keyboard. For the app the
    /// title bar of the active client has the focus, so that it shows as the
    /// active one. A layer surface that has the keyboard comes before the
    /// windows. A popup of the active client has the keyboard before its
    /// window, and one of another client closes. One of a layer surface has it
    /// too, whether or not that surface wants keys itself. The seat does not say
    /// when it takes the keyboard from everyone.
    pub fn give_keys(&mut self) {
        let menu = self.menu.as_ref().map(|menu| menu.drawn.id());
        let bar = self.active().map(|framed| framed.bar.id());
        self.bars.app.set_focus(menu.or(bar));
        let active = self.active().filter(|_| menu.is_none());
        let mut client = active.map(|framed| framed.toplevel.wl_surface().clone());
        if let Some(layer) = self.layer_with_keys().filter(|_| menu.is_none()) {
            client = Some(layer);
        }
        if let Some(grab) = &self.popup_grab {
            let root = self.grab_root();
            let is_of_bar = root.as_ref().is_some_and(|root| {
                let keys = self.layer_with_keys();
                let is_free = menu.is_none() && keys.is_none_or(|layer| layer == *root);
                is_free && self.layers.place(root).is_some()
            });
            if grab.has_ended() || !is_of_bar && root != client {
                self.end_popup_grab();
            } else {
                client = grab.current_grab();
            }
        }
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, client, SERIAL_COUNTER.next_serial());
            if keyboard.current_focus().is_none() {
                self.input_method.follow_client(None);
            }
        }
    }
}

/// Sends the input method a key.
fn send_key(grab: &ZwpInputMethodKeyboardGrabV2, code: Keycode, state: KeyState, time: u32) {
    let serial = SERIAL_COUNTER.next_serial();
    grab.key(serial.into(), time, code.raw() - 8, state.into());
}

/// Turns a key of the compositor's keyboard into one for the app.
pub fn key_event(modifiers: &ModifiersState, sym: Keysym, pressed: bool) -> Option<KeyEvent> {
    let character = sym.key_char().map(String::from);
    let key = key_from_keysym(sym.raw(), character.as_deref())?;
    let types = |typed: &String| !typed.contains(char::is_control);
    Some(KeyEvent {
        key,
        pressed,
        repeat: false,
        modifiers: Modifiers {
            shift: modifiers.shift,
            control: modifiers.ctrl,
            alt: modifiers.alt,
            meta: modifiers.logo,
        },
        text: character.filter(|typed| pressed && !modifiers.ctrl && types(typed)),
    })
}
