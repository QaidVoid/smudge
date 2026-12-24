//! The keyboard of each seat.

use std::cell::OnceCell;
use std::os::fd::OwnedFd;
use std::time::Duration;

use kbvm::Keysym;
use smudge_core::diagnostics::warn;
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers};
use wayland_client::protocol::wl_keyboard::{self, KeyState, KeymapFormat, WlKeyboard};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use web_time::Instant;

use super::State;
use super::pointer::{Press, Seats};
use crate::keymap::{BrokenKeymap, Compose, Held, Keymap, plain, press};

/// The keyboard of a seat.
pub(super) struct Keyboard {
    handle: WlKeyboard,
    /// The seat that it belongs to.
    seat: WlSeat,
    /// The keymap that nobody has needed yet, with its size, or why there is none.
    sent: Option<Result<(OwnedFd, u32), BrokenKeymap>>,
    /// Missing until a window gets the keyboard, and while the keymap is broken.
    keymap: Option<Keymap>,
    /// The keys that make a character together, once a window got the keyboard.
    compose: OnceCell<Option<Compose>>,
    held: Held,
    /// The window that has the keyboard.
    pub(super) over: Option<u64>,
    /// The keys that went down in that window.
    pressed: Vec<Pressed>,
    /// How a key repeats, if keys do.
    rate: Option<Rate>,
    repeats: Option<Repeat>,
}

/// A key that is down.
struct Pressed {
    code: u32,
    keysym: Keysym,
    /// Whether the keymap changed since.
    outdated: bool,
    /// What the compositor knows it by.
    press: Press,
}

#[derive(Clone, Copy)]
struct Rate {
    delay: Duration,
    gap: Duration,
}

impl Default for Rate {
    /// What a compositor that says nothing gets.
    fn default() -> Rate {
        Rate {
            delay: Duration::from_millis(200),
            gap: Duration::from_millis(40),
        }
    }
}

/// The next repeat of the key that is held.
struct Repeat {
    code: u32,
    due: Instant,
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        if self.handle.version() >= wl_keyboard::REQ_RELEASE_SINCE {
            self.handle.release();
        }
    }
}

impl Keyboard {
    /// Follows the keyboard `handle` of `seat`, which no window has yet.
    pub(super) fn new(handle: WlKeyboard, seat: &WlSeat) -> Keyboard {
        Keyboard {
            handle,
            seat: seat.clone(),
            sent: None,
            keymap: None,
            compose: OnceCell::new(),
            held: Held::default(),
            over: None,
            pressed: Vec::new(),
            rate: Some(Rate::default()),
            repeats: None,
        }
    }

    /// Reads the keymap that came last, unless that happened already.
    fn read_keymap(&mut self) {
        let Some(sent) = self.sent.take() else {
            return;
        };
        match sent.and_then(|(file, size)| Keymap::read(file, size)) {
            Ok(keymap) => self.keymap = Some(keymap),
            Err(reason) => {
                return warn(&format!(
                    "the keyboard types nothing, because its keymap is broken: {reason}"
                ));
            }
        }
        self.compose.get_or_init(|| {
            let compose = Compose::from_environment();
            if compose.is_none() {
                warn("dead keys type nothing, because no compose file could be read");
            }
            compose
        });
    }

    /// Takes the keymap that the compositor `sent`. A key that is down stays the
    /// same key for the app until it goes up.
    fn change_keymap(&mut self, sent: Result<(OwnedFd, u32), BrokenKeymap>) {
        self.repeats = None;
        self.keymap = None;
        self.held = Held::default();
        for pressed in &mut self.pressed {
            pressed.outdated = true;
        }
        self.sent = Some(sent);
        if self.over.is_some() {
            self.read_keymap();
        }
    }

    /// Returns the event of the key numbered `code`, if it is one, with its press if
    /// that is known. The compositor sent it with `serial`.
    fn key(
        &mut self,
        code: u32,
        pressed: bool,
        serial: u32,
    ) -> Option<(InputEvent, Option<Press>)> {
        let before = self.pressed.iter().position(|one| one.code == code);
        let before = before.map(|at| self.pressed.swap_remove(at));
        let keymap = self.keymap.as_ref();
        let new = pressed.then(|| Press::new(&self.seat, serial));
        let known = new.or_else(|| before.as_ref().map(|one| one.press.clone()));
        let outdated = before.filter(|one| one.outdated && !pressed);
        let keysym = match outdated {
            Some(one) => one.keysym,
            None => keymap?.keysym(code, &self.held),
        };
        let typed = if let Some(new) = known.clone().filter(|_| pressed) {
            self.pressed.push(Pressed {
                code,
                keysym,
                outdated: false,
                press: new,
            });
            if let Some(rate) = self.rate
                && keymap?.repeats(code)
            {
                let due = Instant::now() + rate.delay;
                self.repeats = Some(Repeat { code, due });
            }
            press(keysym, self.compose.get_mut().and_then(Option::as_mut))
        } else {
            self.repeats.take_if(|repeat| repeat.code == code);
            plain(keysym)
        };
        Some((self.event(typed, pressed, false), known))
    }

    fn event(&self, (key, text): (Key, Option<String>), pressed: bool, repeat: bool) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key,
            pressed,
            repeat,
            modifiers: self.held.modifiers(),
            text,
        })
    }

    /// Returns the repeat that is due at `now`, if one is, with the press of the key.
    /// Repeats that were missed do not come later.
    fn repeat(&mut self, now: Instant) -> Option<(InputEvent, Press)> {
        let rate = self.rate?;
        let repeat = self.repeats.as_mut().filter(|repeat| repeat.due <= now)?;
        repeat.due += rate.gap;
        if repeat.due <= now {
            repeat.due = now + rate.gap;
        }
        let keysym = self.keymap.as_ref()?.keysym(repeat.code, &self.held);
        let held = self.pressed.iter().find(|one| one.code == repeat.code)?;
        Some((self.event(plain(keysym), true, true), held.press.clone()))
    }
}

impl Seats {
    fn keyboards(&mut self) -> impl Iterator<Item = &mut Keyboard> {
        let each = self.seats.iter_mut();
        each.filter_map(|seat| seat.keyboard.as_mut())
    }

    fn keyboard(&mut self, global: u32) -> Option<&mut Keyboard> {
        let mut each = self.seats.iter_mut();
        let seat = each.find(|seat| seat.global == global)?;
        seat.keyboard.as_mut()
    }

    /// Returns whether a keyboard types into the window called `key`.
    pub(super) fn has_keyboard(&self, key: u64) -> bool {
        let mut each = self.seats.iter().filter_map(|seat| seat.keyboard.as_ref());
        each.any(|keyboard| keyboard.over == Some(key))
    }

    /// Returns the modifiers that are held on any keyboard of the window called
    /// `key`.
    pub(super) fn modifiers(&self, key: u64) -> Modifiers {
        let each = self.seats.iter().filter_map(|seat| seat.keyboard.as_ref());
        let each = each.filter(|keyboard| keyboard.over == Some(key));
        let held = each.map(|keyboard| keyboard.held.modifiers());
        held.fold(Modifiers::default(), |all, one| Modifiers {
            shift: all.shift | one.shift,
            control: all.control | one.control,
            alt: all.alt | one.alt,
            meta: all.meta | one.meta,
        })
    }

    /// Gives the keyboard of the seat `global` to the window called `key`. The
    /// keys that are down already type nothing there.
    fn focus(&mut self, global: u32, key: u64) {
        self.unfocus(global);
        let first = !self.has_keyboard(key);
        let Some(keyboard) = self.keyboard(global) else {
            return;
        };
        keyboard.over = Some(key);
        keyboard.read_keymap();
        let modifiers = keyboard.held.modifiers();
        if first {
            self.hear(key, InputEvent::WindowFocus(true));
        }
        if modifiers != Modifiers::default() {
            self.hear(key, InputEvent::ModifiersChanged(modifiers));
        }
    }

    /// Takes the keyboard of the seat `global` from the window that has it,
    /// which hears of no release then.
    pub(super) fn unfocus(&mut self, global: u32) {
        let Some(keyboard) = self.keyboard(global) else {
            return;
        };
        let Some(key) = keyboard.over.take() else {
            return;
        };
        keyboard.repeats = None;
        keyboard.pressed.clear();
        keyboard.held = Held::default();
        if let Some(Some(compose)) = keyboard.compose.get_mut() {
            compose.reset();
        }
        let held = InputEvent::ModifiersChanged(self.modifiers(key));
        self.hear(key, held);
        if !self.has_keyboard(key) {
            self.hear(key, InputEvent::WindowFocus(false));
        }
    }

    /// Repeats the keys that are due at `now`, up to which every event of the
    /// compositor is known. A key whose window is not `open` anymore ends.
    pub(super) fn repeat_keys(&mut self, now: Instant, open: impl Fn(u64) -> bool) {
        for at in 0..self.seats.len() {
            let Some(keyboard) = &mut self.seats[at].keyboard else {
                continue;
            };
            let Some(key) = keyboard.over.filter(|key| open(*key)) else {
                keyboard.repeats = None;
                continue;
            };
            if let Some((input, press)) = keyboard.repeat(now) {
                self.hear_pressed(key, input, Some(press));
            }
        }
    }

    /// Ends the repeat of the key that is held on the keyboard of the seat `global`.
    pub(super) fn end_repeat(&mut self, global: u32) {
        if let Some(keyboard) = self.keyboard(global) {
            keyboard.repeats = None;
        }
    }

    /// Returns when the next key repeats, if one is held.
    pub(super) fn next_repeat(&mut self) -> Option<Instant> {
        let repeats = self.keyboards().filter_map(|one| one.repeats.as_ref());
        repeats.map(|repeat| repeat.due).min()
    }
}

impl Dispatch<WlKeyboard, u32> for State {
    fn event(
        state: &mut Self,
        handle: &WlKeyboard,
        event: wl_keyboard::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let shell = &state.0;
        let mut seats = shell.seats.borrow_mut();
        let seats = &mut *seats;
        let global = *global;
        let keyboard = seats.keyboard(global);
        let Some(keyboard) = keyboard.filter(|keyboard| keyboard.handle == *handle) else {
            return;
        };
        let input = match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                let known = format == WEnum::Value(KeymapFormat::XkbV1);
                let sent = known.then_some((fd, size));
                return keyboard.change_keymap(sent.ok_or(BrokenKeymap::Format));
            }
            wl_keyboard::Event::Enter { surface, .. } => {
                if let Some(key) = shell.owner(&surface) {
                    seats.focus(global, key);
                }
                return;
            }
            wl_keyboard::Event::Leave { .. } => return seats.unfocus(global),
            wl_keyboard::Event::Key {
                serial,
                key,
                state: WEnum::Value(state @ (KeyState::Pressed | KeyState::Released)),
                ..
            } if let Some(over) = keyboard.over => {
                let typed = keyboard.key(key, state == KeyState::Pressed, serial);
                if let Some((input, press)) = typed {
                    seats.hear_pressed(over, input, press);
                }
                return;
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                keyboard.held = Held::new(mods_depressed, mods_latched, mods_locked, group);
                let modifiers = keyboard.held.modifiers();
                InputEvent::ModifiersChanged(modifiers)
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                keyboard.rate = (rate > 0).then(|| Rate {
                    delay: Duration::from_millis(delay.max(0) as u64),
                    gap: Duration::from_secs(1) / rate as u32,
                });
                if keyboard.rate.is_none() {
                    keyboard.repeats = None;
                }
                return;
            }
            _ => return,
        };
        if let Some(key) = keyboard.over {
            seats.hear(key, input);
        }
    }
}
