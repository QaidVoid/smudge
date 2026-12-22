//! The keyboard, which either a client or a title bar has.

use smithay::backend::input::KeyState;
use smithay::input::keyboard::{KeyboardTarget, Keycode, Keysym, ModifiersState, keysyms};
use smithay::utils::SERIAL_COUNTER;
use smudge::commands::SurfaceId;
use smudge::core::input::{InputEvent, KeyEvent, Modifiers};
use smudge::embed::key_from_keysym;

use crate::Compositor;

impl Compositor {
    /// Presses or releases a key. The logo key with F10 moves the keyboard to
    /// the title bar of the active window, and Escape gives it back. A key
    /// that is released reaches whoever heard it go down.
    pub fn key(&mut self, code: Keycode, state: KeyState, time: u32) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let pressed = state == KeyState::Pressed;
        let (is_taken, new_modifiers) =
            keyboard.input_intercept(self, code, state, |this, modifiers, key| {
                this.take_key(code, modifiers, key.modified_sym(), pressed)
            });
        let serial = SERIAL_COUNTER.next_serial();
        if !is_taken {
            keyboard.input_forward(self, code, state, serial, time, new_modifiers);
        } else if new_modifiers && let Some(client) = keyboard.current_focus() {
            let modifiers = keyboard.modifier_state();
            let seat = self.seat.clone();
            KeyboardTarget::modifiers(&client, &seat, self, modifiers, serial);
        }
    }

    /// Lets the compositor and its title bars have a key, and returns whether they
    /// did.
    fn take_key(&mut self, code: Keycode, held: &ModifiersState, sym: Keysym, down: bool) -> bool {
        if !down {
            let mut taken = self.taken_keys.iter();
            let Some(index) = taken.position(|(key, _)| *key == code) else {
                return false;
            };
            if let (_, Some(bar)) = self.taken_keys.remove(index) {
                self.key_to_bar(bar, held, sym, false);
            }
            return true;
        }
        if held.logo && sym.raw() == keysyms::KEY_F10 {
            self.taken_keys.push((code, None));
            self.give_keys(self.active().map(|framed| framed.bar.id()));
        } else if let Some(bar) = self.keys_to_bar {
            if sym.raw() == keysyms::KEY_Escape {
                self.taken_keys.push((code, None));
                self.give_keys(None);
            } else {
                self.taken_keys.push((code, Some(bar)));
                self.key_to_bar(bar, held, sym, true);
            }
        } else {
            return false;
        }
        true
    }

    fn key_to_bar(&mut self, bar: SurfaceId, held: &ModifiersState, sym: Keysym, pressed: bool) {
        if let Some(event) = key_event(held, sym, pressed) {
            self.tell(bar, InputEvent::Key(event));
        }
    }

    /// Lets a title bar have the keyboard, or the active client again. Only
    /// one of them has it, because a client repeats a held key by itself until
    /// it hears of the release or loses the keyboard.
    pub fn give_keys(&mut self, bar: Option<SurfaceId>) {
        self.keys_to_bar = bar;
        self.bars.app.set_focus(bar);
        let active = self.active().filter(|_| bar.is_none());
        let client = active.map(|framed| framed.toplevel.wl_surface().clone());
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
