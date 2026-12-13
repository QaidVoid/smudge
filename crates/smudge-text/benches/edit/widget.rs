//! Drives the headless application without allocating renderer buffers.

use std::hint::black_box;
use std::time::{Duration, Instant};

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::timer::VirtualClock;
use smudge_text::{TextArea, TextDocument, TextSystem, text_area, text_area_document};

use super::WORD;

/// Selects the widget binding while sharing the same event sequence and timer.
enum Binding {
    String(RwSignal<String>),
    Document(RwSignal<TextDocument>),
}

impl Binding {
    fn new(original: &str) -> Self {
        match std::env::var("SMUDGE_EDIT_BINDING").as_deref() {
            Ok("string") | Err(std::env::VarError::NotPresent) => {
                Self::String(RwSignal::new(original.to_owned()))
            }
            Ok("document") => Self::Document(RwSignal::new(TextDocument::from(original))),
            _ => panic!("SMUDGE_EDIT_BINDING must be string or document"),
        }
    }

    fn area(&self) -> Element<TextArea> {
        match self {
            Self::String(value) => text_area(value.clone()),
            Self::Document(value) => text_area_document(value.clone()),
        }
    }

    fn verify(&self, check: impl FnOnce(&str)) {
        match self {
            Self::String(value) => value.read(|value| check(value)),
            Self::Document(value) => value.read(|value| check(&value.to_string())),
        }
    }
}

/// A focused area with a saved copy of the fixture for verification.
pub(super) struct Area {
    app: App,
    value: Binding,
    original: String,
}

impl Area {
    /// Mounts the fixed area and moves to EOF through keyboard dispatch.
    pub(super) fn new(original: String) -> Self {
        TextSystem::bundled_only().install();
        let value = Binding::new(&original);
        let config = AppConfig {
            viewport: Size::new(1280.0, 800.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        };
        let start = Instant::now();
        let mut app = App::with_clock(config, VirtualClock::new(start).into(), || {
            value.area().width(px(1280.0)).height(px(800.0)).autofocus()
        });
        app.handle_event(InputEvent::WindowFocus(true));
        assert!(app.frame().full);
        eprintln!("mount_ns={}", start.elapsed().as_nanos());
        assert!(app.focused().is_some());
        assert_eq!(app.surface_size(), (1280, 800));
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        app.handle_event(key_press(Key::Home, control, None));
        app.handle_event(key_press(Key::End, control, None));
        black_box(app.frame());
        let area = Self {
            app,
            value,
            original,
        };
        area.verify(0);
        area
    }

    /// Times one already constructed key press and the very next frame.
    fn timed_frame(&mut self, event: InputEvent) -> Duration {
        let start = Instant::now();
        self.app.handle_event(event);
        black_box(self.app.frame());
        let elapsed = start.elapsed();
        assert!(self.app.stats().nodes_painted > 0);
        elapsed
    }

    /// Verifies the complete binding and the exact appended suffix.
    fn verify(&self, appended: usize) {
        self.value.verify(|actual| {
            assert_eq!(actual.len(), self.original.len() + appended);
            let (prefix, suffix) = actual.as_bytes().split_at(self.original.len());
            assert!(
                prefix == self.original.as_bytes(),
                "document prefix changed"
            );
            assert_eq!(suffix, &[b'x'; WORD][..appended], "edit was not at EOF");
        });
    }

    /// Measures one key per frame and removes the appended characters
    /// outside the timer by sending backspaces and running a reset frame.
    pub(super) fn type_and_reset(&mut self, times: &mut [Duration]) {
        for elapsed in times.iter_mut() {
            *elapsed = self.timed_frame(typing_press());
        }
        self.verify(times.len());
        for _ in times {
            self.app
                .handle_event(key_press(Key::Backspace, Modifiers::default(), None));
        }
        black_box(self.app.frame());
        self.verify(0);
    }

    /// Types a word off the clock and times a single undo shortcut and frame.
    pub(super) fn undo_word(&mut self) -> Duration {
        for _ in 0..WORD {
            self.app.handle_event(typing_press());
        }
        black_box(self.app.frame());
        self.verify(WORD);
        let command = Modifiers {
            control: cfg!(not(target_os = "macos")),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        };
        let elapsed = self.timed_frame(key_press(Key::Character("z".into()), command, None));
        self.verify(0);
        elapsed
    }
}

/// A non-repeating key-down event with optional text from the platform.
fn key_press(key: Key, modifiers: Modifiers, text: Option<&str>) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key,
        modifiers,
        text: text.map(str::to_owned),
        pressed: true,
        repeat: false,
    })
}

/// The printable key used for each character in the fixture.
fn typing_press() -> InputEvent {
    key_press(Key::Character("x".into()), Modifiers::default(), Some("x"))
}
