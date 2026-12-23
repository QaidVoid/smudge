//! The keyboard, which either a client or the window menu has.

use smithay::backend::input::KeyState;
use smithay::input::keyboard::{KeyboardTarget, Keycode, Keysym, ModifiersState, keysyms};
use smithay::utils::SERIAL_COUNTER;
use smudge::commands::SurfaceId;
use smudge::core::input::{InputEvent, KeyEvent, Modifiers};
use smudge::embed::key_from_keysym;

use crate::Compositor;
use crate::title_bars::HEIGHT;

impl Compositor {
    /// Presses or releases a key. The logo key with F10 opens the menu of the
    /// active window, which has the keyboard until Escape or a choice closes
    /// it. A key that is released reaches whoever heard it go down.
    pub fn key(&mut self, code: Keycode, state: KeyState, time: u32) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let pressed = state == KeyState::Pressed;
        if pressed {
            self.strokes.clear();
        }
        let (is_taken, new_modifiers) =
            keyboard.input_intercept(self, code, state, |this, modifiers, key| {
                this.take_key(code, modifiers, key.modified_sym(), pressed)
            });
        let serial = SERIAL_COUNTER.next_serial();
        if !is_taken {
            let focus = keyboard.current_focus();
            self.strokes.extend(focus.map(|client| (serial, client)));
            keyboard.input_forward(self, code, state, serial, time, new_modifiers);
        } else if new_modifiers && let Some(client) = keyboard.current_focus() {
            let modifiers = keyboard.modifier_state();
            let seat = self.seat.clone();
            KeyboardTarget::modifiers(&client, &seat, self, modifiers, serial);
        }
    }

    /// Lets the compositor and its menu have a key, and returns whether they
    /// did.
    fn take_key(&mut self, code: Keycode, held: &ModifiersState, sym: Keysym, down: bool) -> bool {
        if !down {
            let mut taken = self.taken_keys.iter();
            let Some(index) = taken.position(|(key, _)| *key == code) else {
                return false;
            };
            if let (_, Some(menu)) = self.taken_keys.remove(index) {
                self.key_to_menu(menu, held, sym, false);
            }
            return true;
        }
        let menu = self.menu.as_ref().map(|menu| menu.drawn.id());
        if held.logo && sym.raw() == keysyms::KEY_F10 {
            self.taken_keys.push((code, None));
            if let Some(active) = self.active().map(|framed| framed.bar.id()) {
                self.open_menu(active, (0, HEIGHT));
            }
        } else if let Some(menu) = menu {
            if sym.raw() == keysyms::KEY_Escape {
                self.taken_keys.push((code, None));
                self.close_menu();
            } else {
                self.taken_keys.push((code, Some(menu)));
                self.key_to_menu(menu, held, sym, true);
            }
        } else {
            return false;
        }
        true
    }

    fn key_to_menu(&mut self, menu: SurfaceId, held: &ModifiersState, sym: Keysym, pressed: bool) {
        if let Some(event) = key_event(held, sym, pressed) {
            self.tell(menu, InputEvent::Key(event));
        }
    }

    /// Gives the keyboard to the menu, or without one to the active client.
    /// Only one of them has it, because a client repeats a held key by itself
    /// until it hears of the release or loses the keyboard. For the app the
    /// title bar of the active client has the focus, so that it shows as the
    /// active one. A popup of the active client has the keyboard before its
    /// window, and one of another client closes.
    pub fn give_keys(&mut self) {
        let menu = self.menu.as_ref().map(|menu| menu.drawn.id());
        let bar = self.active().map(|framed| framed.bar.id());
        self.bars.app.set_focus(menu.or(bar));
        let active = self.active().filter(|_| menu.is_none());
        let mut client = active.map(|framed| framed.toplevel.wl_surface().clone());
        if let Some(grab) = &self.popup_grab {
            let root = grab.keyboard_grab_start_data().focus.as_ref();
            if grab.has_ended() || root != client.as_ref() {
                self.end_popup_grab();
            } else {
                client = grab.current_grab();
            }
        }
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, client, SERIAL_COUNTER.next_serial());
        }
    }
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
