//! The keyboard.

use kbvm::Keysym;
use kbvm::xkb::x11::{KbvmX11Ext as _, X11Error};
use smudge_core::diagnostics::warn;
use smudge_core::input::{InputEvent, KeyEvent, Modifiers};
use x11rb::protocol::xinput::{
    self, EnterEvent, KeyEventFlags, KeyPressEvent, NotifyDetail, NotifyMode,
};
use x11rb::protocol::xkb::{
    self, ConnectionExt as _, EventType, MapPart, SelectEventsAux, StateNotifyEvent,
};
use x11rb::protocol::xproto::{ConnectionExt as _, Timestamp, Window};

use super::Shell;
use crate::keymap::{Compose, Held, Keymap, plain, press};

/// The number of the first key at the server, which Linux numbers 0.
const FIRST: u32 = 8;

/// A key that went down or up.
pub(super) struct Stroke {
    /// The window that has the keyboard.
    pub(super) window: Window,
    /// The number of the key at the server.
    pub(super) key: u8,
    /// The bits of the modifiers that are pressed, latched and locked, and the number of
    /// the layout.
    mods: [u32; 4],
    pub(super) pressed: bool,
    repeat: bool,
    pub(super) time: Timestamp,
}

impl Stroke {
    /// Returns the `key` that another program made up, with the modifiers and the layout
    /// in `state`.
    pub(super) fn made_up(window: Window, key: u8, state: u16, pressed: bool) -> Stroke {
        let layout = state >> 13 & 3;
        Stroke {
            window,
            key,
            mods: [u32::from(state & 0xff), 0, 0, layout.into()],
            pressed,
            repeat: false,
            time: x11rb::CURRENT_TIME,
        }
    }

    /// Returns the modifiers and the layout as one number.
    pub(super) fn state(&self) -> u16 {
        let [base, latched, locked, layout] = self.mods;
        ((base | latched | locked) & 0xff | (layout & 3) << 13) as u16
    }

    fn held(&self) -> Held {
        let [base, latched, locked, layout] = self.mods;
        Held::new(base, latched, locked, layout)
    }
}

/// The keyboard of the app.
#[derive(Default)]
pub(super) struct Keyboard {
    /// Whether the server tells of the modifiers and the layout. Nobody has asked for that
    /// before a window has the keyboard.
    follows: bool,
    /// Missing until the first key, and after the keyboard changed.
    keymap: Option<Keymap>,
    /// Whether the keymap cannot be read, which is said once.
    broken: bool,
    /// The keys that make a character together.
    compose: Compose,
    held: Held,
    /// The window that has the keyboard.
    pub(super) over: Option<Window>,
}

impl Keyboard {
    pub(super) fn modifiers(&self) -> Modifiers {
        self.held.modifiers()
    }
}

impl Shell {
    /// Asks the server to tell when the modifiers and the keymap change, once.
    fn follow_keyboard(&self) {
        if std::mem::replace(&mut self.keyboard.borrow_mut().follows, true) {
            return;
        }
        if self.connection.setup_xkb_extension().is_err() {
            return;
        }
        let every =
            EventType::NEW_KEYBOARD_NOTIFY | EventType::MAP_NOTIFY | EventType::STATE_NOTIFY;
        let parts = MapPart::from(0xff_u8);
        let _ = self.connection.xkb_select_events(
            xkb::ID::USE_CORE_KBD.into(),
            EventType::default(),
            every,
            parts,
            parts,
            &SelectEventsAux::new(),
        );
    }

    /// Reads the keymap of the server, unless it is known.
    fn read_keymap(&self) {
        let known = {
            let keyboard = self.keyboard.borrow();
            keyboard.keymap.is_some() || keyboard.broken
        };
        if known {
            return;
        }
        self.follow_keyboard();
        let connection = &self.connection;
        let read = || -> Result<Keymap, X11Error> {
            let device = connection.get_xkb_core_device_id()?;
            Ok(Keymap::of(&connection.get_xkb_keymap(device)?))
        };
        let mut keyboard = self.keyboard.borrow_mut();
        match read() {
            Ok(keymap) => keyboard.keymap = Some(keymap),
            Err(reason) => {
                keyboard.broken = true;
                warn(&format!(
                    "the keyboard types nothing, because the server gives no keymap: {reason}"
                ));
            }
        }
    }

    /// Forgets the keymap, which the next key reads again.
    pub(super) fn change_keymap(&self) {
        let mut keyboard = self.keyboard.borrow_mut();
        keyboard.keymap = None;
        keyboard.broken = false;
    }

    /// Takes the modifiers that are `held` now, and tells the window that has the
    /// keyboard if they changed.
    fn hold(&self, held: Held) {
        let mut keyboard = self.keyboard.borrow_mut();
        let before = keyboard.modifiers();
        keyboard.held = held;
        let now = keyboard.modifiers();
        if now != before
            && let Some(window) = keyboard.over
        {
            self.tell(window, InputEvent::ModifiersChanged(now));
        }
    }

    /// Takes the state of the modifiers that the server tells by itself.
    pub(super) fn hear_state(&self, event: &StateNotifyEvent) {
        if self.keyboard.borrow().over.is_none() {
            return;
        }
        self.hold(Held::new(
            event.base_mods.into(),
            event.latched_mods.into(),
            event.locked_mods.into(),
            u8::from(event.group).into(),
        ));
    }

    /// Takes a key that went down or up in the window that has the keyboard.
    pub(super) fn hear_key(&self, event: &KeyPressEvent) {
        if self.window(event.event).is_none() {
            return;
        }
        let Ok(key) = u8::try_from(event.detail) else {
            return;
        };
        let mods = &event.mods;
        let pressed = event.event_type == xinput::KEY_PRESS_EVENT;
        let stroke = Stroke {
            window: event.event,
            key,
            mods: [
                mods.base,
                mods.latched,
                mods.locked,
                event.group.effective.into(),
            ],
            pressed,
            repeat: pressed && event.flags.contains(KeyEventFlags::KEY_REPEAT),
            time: event.time,
        };
        self.time.set(event.time);
        self.hold(stroke.held());
        if let Some(stroke) = self.offer_key(stroke) {
            self.type_stroke(&stroke);
        }
    }

    /// Tells the app of the key `stroke`, which no input method wants.
    pub(super) fn type_stroke(&self, stroke: &Stroke) {
        let Some(code) = u32::from(stroke.key).checked_sub(FIRST) else {
            return;
        };
        self.read_keymap();
        let mut keyboard = self.keyboard.borrow_mut();
        let keyboard = &mut *keyboard;
        let Some(keymap) = &keyboard.keymap else {
            return;
        };
        let held = stroke.held();
        let mut keysym = keymap.keysym(code, &held);
        if keysym == Keysym::default() {
            keysym = self.spare_keysym(stroke);
        }
        let &Stroke {
            pressed, repeat, ..
        } = stroke;
        let (key, text) = if pressed && !repeat {
            press(keysym, &mut keyboard.compose)
        } else {
            plain(keysym)
        };
        let input = InputEvent::Key(KeyEvent {
            key,
            pressed,
            repeat,
            modifiers: held.modifiers(),
            text,
        });
        self.tell(stroke.window, input);
    }

    /// Returns what the server itself says that the key `stroke` means. The keymap leaves
    /// out a key without a name, and a program that types for the person puts characters
    /// of other layouts on such a key.
    fn spare_keysym(&self, stroke: &Stroke) -> Keysym {
        let sent = self.connection.get_keyboard_mapping(stroke.key, 1);
        let told = sent.ok().and_then(|sent| sent.reply().ok());
        let keysyms = told.map(|told| told.keysyms).unwrap_or_default();
        let layout = stroke.mods[3] as usize;
        let own = keysyms
            .chunks(2)
            .nth(layout)
            .filter(|levels| levels[0] != 0);
        let levels = own.or(keysyms.chunks(2).next()).unwrap_or_default();
        let small = levels.first().copied().unwrap_or_default();
        let large = levels.get(1).copied().filter(|keysym| *keysym != 0);
        let shifted = large.filter(|_| stroke.held().modifiers().shift);
        Keysym(shifted.unwrap_or(small))
    }

    /// Takes that a window got the keyboard or lost it.
    pub(super) fn hear_focus(&self, event: &EnterEvent) {
        let window = event.event;
        if event.detail == NotifyDetail::INFERIOR {
            return;
        }
        if event.event_type == xinput::FOCUS_OUT_EVENT {
            // The keys still come to a surface that took the keyboard.
            if event.mode == NotifyMode::WHILE_GRABBED
                && self.last_menu().is_none()
                && self.keeps_keys(window)
            {
                return;
            }
            // Another program can take the keyboard for a moment, as for a shortcut.
            if [NotifyMode::NORMAL, NotifyMode::WHILE_GRABBED].contains(&event.mode) {
                self.leave_menus();
            }
            return self.unfocus(window);
        }
        if self.window(window).is_none() || self.keyboard.borrow().over == Some(window) {
            return;
        }
        self.follow_keyboard();
        let before = self.keyboard.borrow_mut().over.take();
        if let Some(before) = before {
            self.tell(before, InputEvent::WindowFocus(false));
        }
        self.tell(window, InputEvent::WindowFocus(true));
        if let Some(shown) = self.window(window) {
            shown.heeded();
        }
        let mut keyboard = self.keyboard.borrow_mut();
        keyboard.over = Some(window);
        keyboard.held = Held::default();
        drop(keyboard);
        let mods = &event.mods;
        let layout = event.group.effective.into();
        self.hold(Held::new(mods.base, mods.latched, mods.locked, layout));
        self.follow_lock();
    }

    /// Notes that `window` is gone, which hears of nothing anymore.
    pub(super) fn forget_keyboard(&self, window: Window) {
        let mut keyboard = self.keyboard.borrow_mut();
        if keyboard.over.take_if(|over| *over == window).is_some() {
            keyboard.held = Held::default();
            keyboard.compose.reset();
        }
    }

    /// Takes the keyboard from `window`, which hears of no release then.
    pub(super) fn unfocus(&self, window: Window) {
        if self.keyboard.borrow().over != Some(window) {
            return;
        }
        self.hold(Held::default());
        let mut keyboard = self.keyboard.borrow_mut();
        keyboard.over = None;
        keyboard.compose.reset();
        drop(keyboard);
        self.tell(window, InputEvent::WindowFocus(false));
        self.follow_lock();
    }
}
