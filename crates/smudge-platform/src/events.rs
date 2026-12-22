//! Translation of windowing system events into Smudge input events.
//!
//! The winit event loop hands every window event to [`EventTranslator`],
//! which converts the events that map to an [`InputEvent`] and keeps the
//! state the conversion needs across events: the pointer position, which
//! button events do not carry, and the keyboard modifiers, which winit
//! reports separately from key events.

use std::path::Path;
use std::path::PathBuf;

use smudge_core::dropped_file::DroppedFile;
use smudge_core::geometry::Point;
use smudge_core::input::{
    GesturePhase, InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, PointerId,
};
use winit::dpi::PhysicalPosition;
use winit::event::{
    DeviceId, ElementState, Ime, KeyEvent as WinitKeyEvent, MouseButton, MouseScrollDelta, Touch,
    TouchPhase, WindowEvent,
};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

/// How many logical pixels one line of a line-based wheel delta scrolls.
const LINE_HEIGHT: f32 = 40.0;

/// Translates the window events of one window into input events.
pub(crate) struct EventTranslator {
    /// The modifiers of the last modifiers event.
    modifiers: ModifiersState,
    /// The pointer position of the last cursor move, in logical pixels.
    ///
    /// Button events carry no position of their own, so they reuse this one.
    /// So do the file events, which the platforms report without a position
    /// of their own.
    position: Option<Point>,
    /// The per-file events of one drag gesture, gathered so far.
    ///
    /// The platforms report a drag one file at a time, so consecutive
    /// per-file events gather into one input event, which the event of
    /// another kind that interrupts the run or the end of the event batch
    /// reports through [`EventTranslator::flush`].
    files: Option<GatheredFiles>,
    /// Whether the app heard the hover of the drag still in the air.
    ///
    /// The platforms report a cancellation of a drag whose hover never
    /// reached the app, and hearing a cancellation for a hover the app
    /// never saw would leave it unbalanced, so only a reported hover
    /// arms the cancellation.
    hovering: bool,
    /// Whether the last preedit the input method sent holds text.
    ///
    /// An input method can stop without clearing its preedit, so a stop
    /// clears the text on its behalf, and only while there is some.
    composing: bool,
    /// The fingers on the screen: the device, the number it gave each and the
    /// id the app knows it by.
    fingers: Vec<(DeviceId, u64, PointerId)>,
    /// The id the last finger got. The mouse is 0, and a number a device
    /// gives can equal it or that of another device.
    last_finger: u64,
    /// Whether the platform moves the cursor to a finger right before it
    /// reports the finger, as X11 does.
    echoes_touch: bool,
    /// A cursor move that may be the echo of a finger, held until the next
    /// event or the end of the event batch tells.
    echo: Option<(PhysicalPosition<f64>, Point)>,
    /// The buffer of the last input events, to fill again.
    spare: Vec<InputEvent>,
}

/// The per-file window events gathered into one input event.
struct GatheredFiles {
    /// Whether the files are a drop, as opposed to a hover.
    dropped: bool,
    /// The gathered paths, in the order the window reported them.
    paths: Vec<PathBuf>,
}

impl EventTranslator {
    /// Creates a translator that reports no pointer position and no
    /// modifiers.
    pub(crate) fn new() -> EventTranslator {
        EventTranslator {
            modifiers: ModifiersState::empty(),
            position: None,
            files: None,
            hovering: false,
            composing: false,
            fingers: Vec::new(),
            last_finger: 0,
            echoes_touch: false,
            echo: None,
            spare: Vec::new(),
        }
    }

    /// Sets whether the platform moves the cursor to a finger right before
    /// it reports the finger, so those moves are left out.
    pub(crate) fn with_touch_echo(mut self, echoes_touch: bool) -> EventTranslator {
        self.echoes_touch = echoes_touch;
        self
    }

    /// Takes the buffer of handled events back, so the next event needs no
    /// new one.
    pub(crate) fn recycle(&mut self, mut buffer: Vec<InputEvent>) {
        buffer.clear();
        self.spare = buffer;
    }

    /// Translates one window event into the input events it is.
    ///
    /// Most events translate into at most one. The per-file events of a
    /// drag, which the platforms report one file at a time, gather until an
    /// event of another kind or the end of the event batch reports what
    /// gathered, so an interrupted run reports before the event that
    /// interrupts it reaches the app. `scale` is the number of physical
    /// pixels per logical pixel and must be positive.
    pub(crate) fn window_event(&mut self, event: &WindowEvent, scale: f32) -> Vec<InputEvent> {
        let mut reported = std::mem::take(&mut self.spare);
        match (event, self.echo.take()) {
            (WindowEvent::Touch(touch), Some((echo, _))) if echo == touch.location => {}
            (_, Some((_, position))) => reported.push(self.cursor_moved(position)),
            _ => {}
        }
        match event {
            WindowEvent::HoveredFile(path) => {
                self.gather_file(path, false, &mut reported);
                return reported;
            }
            WindowEvent::DroppedFile(path) => {
                self.gather_file(path, true, &mut reported);
                return reported;
            }
            // A drag that never reported files reaches no app, and neither
            // does its cancellation, while one whose hover was reported
            // hears this cancellation.
            WindowEvent::HoveredFileCancelled => {
                self.files = None;
                if std::mem::take(&mut self.hovering) {
                    reported.push(InputEvent::FileHoverCancelled);
                }
                return reported;
            }
            _ => {}
        }
        if let Some(gathered) = self.files.take() {
            reported.push(self.file_event(gathered));
        }
        if let WindowEvent::CursorMoved { position, .. } = event
            && self.echoes_touch
        {
            self.echo = Some((*position, logical_point(*position, scale)));
        } else if let Some(input) = self.translate(event, scale) {
            reported.push(input);
        }
        reported
    }

    /// Forgets the preedit the input method last sent.
    ///
    /// The window calls this when it turns the input method off, so the stop
    /// the platform announces later clears nothing in a widget that has
    /// taken the place of the composing one.
    pub(crate) fn forget_composition(&mut self) {
        self.composing = false;
    }

    /// Reports the files gathered since the last event, or a held cursor
    /// move, when there is one.
    ///
    /// The event loop calls this once an event batch ends, which is when a
    /// run of per-file events with nothing between them is complete, and when
    /// no finger follows a cursor move any more. Only the last event of the
    /// batch can leave something behind, so it is never both.
    pub(crate) fn flush(&mut self) -> Option<InputEvent> {
        if let Some((_, position)) = self.echo.take() {
            return Some(self.cursor_moved(position));
        }
        let gathered = self.files.take()?;
        Some(self.file_event(gathered))
    }

    fn cursor_moved(&mut self, position: Point) -> InputEvent {
        self.position = Some(position);
        InputEvent::pointer_moved(position)
    }

    /// Gathers one per-file event into the run it belongs to.
    ///
    /// A file of the other kind ends the run before it: a hover that a drop
    /// interrupts is reported first, and the drop gathers from scratch.
    fn gather_file(&mut self, path: &Path, dropped: bool, reported: &mut Vec<InputEvent>) {
        match self.files.take() {
            Some(mut gathered) if gathered.dropped == dropped => {
                gathered.paths.push(path.to_owned());
                self.files = Some(gathered);
            }
            gathered => {
                if let Some(gathered) = gathered {
                    reported.push(self.file_event(gathered));
                }
                self.files = Some(GatheredFiles {
                    dropped,
                    paths: vec![path.to_owned()],
                });
            }
        }
    }

    /// Builds the input event the gathered files are.
    ///
    /// The platforms report no position with a file drag, so the files sit
    /// at the last position a cursor move reported, which is where the
    /// pointer last entered the window. A window that never saw a cursor
    /// move reports them at the origin.
    fn file_event(&mut self, gathered: GatheredFiles) -> InputEvent {
        let position = self.position.unwrap_or_default();
        self.hovering = !gathered.dropped;
        if gathered.dropped {
            InputEvent::FileDropped {
                files: gathered
                    .paths
                    .into_iter()
                    .map(DroppedFile::from_path)
                    .collect(),
                position,
            }
        } else {
            InputEvent::FileHovered {
                files: gathered
                    .paths
                    .into_iter()
                    .map(DroppedFile::from_path)
                    .collect(),
                position,
            }
        }
    }

    /// Translates one window event into an input event.
    ///
    /// Returns `None` when the event maps to no input event, either because
    /// the platform handles it elsewhere, such as a resize, or because it
    /// carries no position yet: a button event before the first cursor move
    /// is dropped instead of guessed. `scale` is the number of physical
    /// pixels per logical pixel and must be positive.
    pub(crate) fn translate(&mut self, event: &WindowEvent, scale: f32) -> Option<InputEvent> {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                Some(self.cursor_moved(logical_point(*position, scale)))
            }
            WindowEvent::CursorLeft { .. } => Some(InputEvent::pointer_left()),
            WindowEvent::MouseInput { state, button, .. } => {
                let button = pointer_button(*button);
                let position = self.position?;
                Some(match state {
                    ElementState::Pressed => InputEvent::pointer_down(position, button),
                    ElementState::Released => InputEvent::pointer_up(position, button),
                })
            }
            WindowEvent::Touch(touch) => self.touch(touch, scale),
            WindowEvent::PinchGesture { delta, phase, .. } => Some(InputEvent::Pinch {
                phase: gesture_phase(*phase),
                scale: pinch_scale(*delta),
            }),
            WindowEvent::PanGesture { delta, phase, .. } => Some(InputEvent::Pan {
                phase: gesture_phase(*phase),
                delta: Point {
                    x: delta.x / scale,
                    y: delta.y / scale,
                },
            }),
            WindowEvent::MouseWheel { delta, .. } => Some(InputEvent::Wheel {
                delta: wheel_delta(*delta, scale),
            }),
            WindowEvent::KeyboardInput { event, .. } => Some(InputEvent::Key(key_event(
                event,
                translate_modifiers(self.modifiers),
            ))),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                Some(InputEvent::ModifiersChanged(translate_modifiers(
                    self.modifiers,
                )))
            }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                self.composing = !text.is_empty();
                Some(InputEvent::ImePreedit {
                    text: text.clone(),
                    cursor: *cursor,
                })
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                Some(InputEvent::ImeCommit { text: text.clone() })
            }
            WindowEvent::Ime(Ime::Disabled) => {
                std::mem::take(&mut self.composing).then(|| InputEvent::ImePreedit {
                    text: String::new(),
                    cursor: None,
                })
            }
            WindowEvent::Focused(focused) => {
                self.composing &= *focused;
                Some(InputEvent::WindowFocus(*focused))
            }
            _ => None,
        }
    }

    /// Translates one event of a finger. A finger whose start was not
    /// reported is left out, and one that starts again before its end was
    /// reported keeps its id, so the app ends what it held.
    fn touch(&mut self, touch: &Touch, scale: f32) -> Option<InputEvent> {
        let position = logical_point(touch.location, scale);
        let known = self
            .fingers
            .iter()
            .position(|&(device, id, _)| (device, id) == (touch.device_id, touch.id));
        let id = match (touch.phase, known) {
            (TouchPhase::Started | TouchPhase::Moved, Some(at)) => self.fingers[at].2,
            (TouchPhase::Started, None) => {
                self.last_finger += 1;
                let id = PointerId(self.last_finger);
                self.fingers.push((touch.device_id, touch.id, id));
                id
            }
            (_, Some(at)) => self.fingers.swap_remove(at).2,
            (_, None) => return None,
        };
        let mut pointer = Pointer::touch(id);
        pointer.pressure = touch.force.map(|force| force.normalized() as f32);
        let button = PointerButton::Primary;
        Some(match touch.phase {
            TouchPhase::Started => InputEvent::PointerDown {
                position,
                button,
                pointer,
            },
            TouchPhase::Moved => InputEvent::PointerMoved { position, pointer },
            TouchPhase::Ended => InputEvent::PointerUp {
                position,
                button,
                pointer,
            },
            TouchPhase::Cancelled => InputEvent::PointerCancelled { pointer },
        })
    }
}

/// Converts the phase of a touchpad gesture.
fn gesture_phase(phase: TouchPhase) -> GesturePhase {
    match phase {
        TouchPhase::Started => GesturePhase::Started,
        TouchPhase::Moved => GesturePhase::Changed,
        TouchPhase::Ended => GesturePhase::Ended,
        TouchPhase::Cancelled => GesturePhase::Cancelled,
    }
}

/// Converts how much a pinch magnifies to a factor. The platform can report
/// a value that is not a number, which changes nothing.
fn pinch_scale(delta: f64) -> f32 {
    if delta.is_finite() {
        (1.0 + delta as f32).max(0.01)
    } else {
        1.0
    }
}

/// Converts a physical position to logical pixels for `scale`.
fn logical_point(position: PhysicalPosition<f64>, scale: f32) -> Point {
    Point {
        x: position.x as f32 / scale,
        y: position.y as f32 / scale,
    }
}

/// Converts a wheel delta to logical pixels for `scale`, positive for
/// scrolling right and down.
///
/// The window system's sign is the opposite: a positive delta moves the
/// content right and down, which scrolls towards its left and top. A line
/// delta is a number of text lines, which scrolls at a fixed height of
/// [`LINE_HEIGHT`] logical pixels per line. A pixel delta is already in
/// physical pixels and only loses the scale.
fn wheel_delta(delta: MouseScrollDelta, scale: f32) -> Point {
    let moved = match delta {
        MouseScrollDelta::LineDelta(x, y) => Point {
            x: x * LINE_HEIGHT,
            y: y * LINE_HEIGHT,
        },
        MouseScrollDelta::PixelDelta(position) => logical_point(position, scale),
    };
    Point {
        x: -moved.x,
        y: -moved.y,
    }
}

/// Converts a mouse button.
fn pointer_button(button: MouseButton) -> PointerButton {
    match button {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Right => PointerButton::Secondary,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::Back => PointerButton::Back,
        MouseButton::Forward => PointerButton::Forward,
        MouseButton::Other(number) => PointerButton::Other(number),
    }
}

/// Converts a logical winit key by its meaning.
fn key_name(key: &WinitKey) -> Key {
    match key {
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Named(named) => match named {
            NamedKey::Enter => Key::Enter,
            NamedKey::Tab => Key::Tab,
            NamedKey::Escape => Key::Escape,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::ArrowLeft => Key::ArrowLeft,
            NamedKey::ArrowRight => Key::ArrowRight,
            NamedKey::ArrowUp => Key::ArrowUp,
            NamedKey::ArrowDown => Key::ArrowDown,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Space => Key::Space,
            NamedKey::ContextMenu => Key::ContextMenu,
            NamedKey::F1 => Key::Function(1),
            NamedKey::F2 => Key::Function(2),
            NamedKey::F3 => Key::Function(3),
            NamedKey::F4 => Key::Function(4),
            NamedKey::F5 => Key::Function(5),
            NamedKey::F6 => Key::Function(6),
            NamedKey::F7 => Key::Function(7),
            NamedKey::F8 => Key::Function(8),
            NamedKey::F9 => Key::Function(9),
            NamedKey::F10 => Key::Function(10),
            NamedKey::F11 => Key::Function(11),
            NamedKey::F12 => Key::Function(12),
            NamedKey::F13 => Key::Function(13),
            NamedKey::F14 => Key::Function(14),
            NamedKey::F15 => Key::Function(15),
            NamedKey::F16 => Key::Function(16),
            NamedKey::F17 => Key::Function(17),
            NamedKey::F18 => Key::Function(18),
            NamedKey::F19 => Key::Function(19),
            NamedKey::F20 => Key::Function(20),
            NamedKey::F21 => Key::Function(21),
            NamedKey::F22 => Key::Function(22),
            NamedKey::F23 => Key::Function(23),
            NamedKey::F24 => Key::Function(24),
            _ => Key::Other,
        },
        WinitKey::Dead(_) | WinitKey::Unidentified(_) => Key::Other,
    }
}

/// Converts a winit modifier state to the platform-independent one.
fn translate_modifiers(state: ModifiersState) -> Modifiers {
    Modifiers {
        shift: state.contains(ModifiersState::SHIFT),
        control: state.contains(ModifiersState::CONTROL),
        alt: state.contains(ModifiersState::ALT),
        meta: state.contains(ModifiersState::SUPER),
    }
}

/// Converts a winit key event, with the modifiers of the last modifiers
/// event, which winit reports separately.
fn key_event(event: &WinitKeyEvent, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        key: key_name(&event.logical_key),
        pressed: event.state == ElementState::Pressed,
        repeat: event.repeat,
        modifiers,
        text: event.text.as_ref().map(|text| text.to_string()),
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
