//! What the keys of every keyboard mean together, under the layout of the machine.

use kbvm::state_machine::{Direction, Event, State, StateMachine};
use kbvm::xkb::Context;
use kbvm::{Components, Keycode, Keysym};
use smudge_core::diagnostics::warn;
use smudge_core::input::{InputEvent, Key, KeyEvent};

use crate::keymap::{Compose, Held, Keymap, plain, press};

/// The keysym that switches to the first terminal. Those of the others follow.
const FIRST_TERMINAL: u32 = 0x1008_fe01;

/// The number of the key for the letter Q, which every layout has.
const LETTER: u32 = 16;

/// The keyboards of a machine, which count as one.
pub(super) struct Keys {
    keymap: Keymap,
    machine: StateMachine,
    state: State,
    parts: Components,
    held: Held,
    compose: Compose,
    /// Scratch for what one key changes.
    events: Vec<Event>,
}

impl Keys {
    /// Reads the layout that the environment names, or the English one.
    pub(super) fn from_environment() -> Keys {
        let mut ignored = Vec::new();
        let context = Context::builder().build();
        let keymap = context.keymap_from_names(&mut ignored, None, None, None, None);
        let keys = Keys::new(&keymap);
        if keys.keymap.keysym(LETTER, &Held::default()) == Keysym::default() {
            warn("the keyboard types nothing, because no layout could be read");
        }
        keys
    }

    pub(super) fn new(keymap: &kbvm::xkb::Keymap) -> Keys {
        let machine = keymap.to_builder().build_state_machine();
        Keys {
            keymap: Keymap::of(keymap),
            state: machine.create_state(),
            machine,
            parts: Components::default(),
            held: Held::default(),
            compose: Compose::default(),
            events: Vec::new(),
        }
    }

    /// Adds what the press or the release of the key that Linux numbers `code` tells
    /// the app to `inputs`. Returns the terminal that the key switches to, if it does,
    /// and the app hears nothing of that press.
    pub(super) fn key(
        &mut self,
        code: u32,
        pressed: bool,
        inputs: &mut Vec<InputEvent>,
    ) -> Option<u32> {
        let keysym = self.keymap.keysym(code, &self.held);
        let terminal = keysym.0.wrapping_sub(FIRST_TERMINAL);
        let terminal = (pressed && terminal < 12).then_some(terminal + 1);
        if terminal.is_none() {
            let typed = if pressed {
                press(keysym, &mut self.compose)
            } else {
                plain(keysym)
            };
            inputs.push(self.event(typed, pressed, false));
        }
        self.step(code, pressed, inputs);
        terminal
    }

    /// Adds the repeat of a key that is held to `inputs`, if it is one that repeats.
    pub(super) fn repeat(&mut self, code: u32, inputs: &mut Vec<InputEvent>) {
        if self.keymap.repeats(code) {
            let keysym = self.keymap.keysym(code, &self.held);
            inputs.push(self.event(plain(keysym), true, true));
        }
    }

    /// Lets the modifiers follow the key, and tells the app when they changed.
    fn step(&mut self, code: u32, pressed: bool, inputs: &mut Vec<InputEvent>) {
        let direction = if pressed {
            Direction::Down
        } else {
            Direction::Up
        };
        let code = Keycode::from_evdev(code);
        self.events.clear();
        self.machine
            .handle_key(&mut self.state, &mut self.events, code, direction);
        for event in &self.events {
            self.parts.apply_event(*event);
        }
        let before = self.held.modifiers();
        let parts = &self.parts;
        self.held = Held::new(
            parts.mods_pressed.0,
            parts.mods_latched.0,
            parts.mods_locked.0,
            parts.group.0,
        );
        if before != self.held.modifiers() {
            inputs.push(InputEvent::ModifiersChanged(self.held.modifiers()));
        }
    }

    /// Forgets the keys that wait for another one to make a character.
    pub(super) fn reset_compose(&mut self) {
        self.compose.reset();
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
}
