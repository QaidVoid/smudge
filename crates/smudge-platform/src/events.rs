//! Translation of windowing system events into Smudge input events.
//!
//! The winit event loop hands every window event to [`EventTranslator`],
//! which converts the events that map to an [`InputEvent`] and keeps the
//! state the conversion needs across events, such as the keyboard modifiers,
//! which winit reports separately from key events.

use dpi::PhysicalPosition;
use smudge_core::geometry::Point;
use smudge_core::input::{
    GesturePhase, InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, PointerId,
};
use winit::event::{
    ButtonSource, DeviceId, ElementState, FingerId, Force, Ime, KeyEvent as WinitKeyEvent,
    MouseButton, MouseScrollDelta, PointerKind, PointerSource, TabletToolButton, TabletToolData,
    TabletToolKind, TouchPhase, WindowEvent,
};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

#[cfg(not(target_arch = "wasm32"))]
use crate::file_drag::FileDrag;

/// How many logical pixels one line of a line-based wheel delta scrolls.
const LINE_HEIGHT: f32 = 40.0;

/// Translates the window events of one window into input events.
pub(crate) struct EventTranslator {
    /// The modifiers of the last modifiers event.
    modifiers: ModifiersState,
    /// The files that somebody drags over the window.
    #[cfg(not(target_arch = "wasm32"))]
    drag: FileDrag,
    /// Whether the last preedit the input method sent holds text.
    ///
    /// An input method can stop without clearing its preedit, so a stop
    /// clears the text on its behalf, and only while there is some.
    composing: bool,
    /// The fingers on the screen: the device, the number it gave each and the
    /// id the app knows it by.
    fingers: Vec<(Option<DeviceId>, FingerId, PointerId)>,
    /// The id of the pen that is near the screen.
    pen: Option<PointerId>,
    /// The id the last finger or pen got. The mouse is 0, and a number a device
    /// gives can equal it or that of another device.
    last_id: u64,
    /// Whether the platform moves the cursor to a finger right before it
    /// reports the finger, as X11 does.
    echoes_touch: bool,
    /// A cursor move that may be the echo of a finger, held until the next
    /// event or the end of the event batch tells.
    echo: Option<(PhysicalPosition<f64>, Point)>,
    /// The buffer of the last input events, to fill again.
    spare: Vec<InputEvent>,
}

impl EventTranslator {
    /// Creates a translator that knows no modifiers and no pointers yet.
    pub(crate) fn new() -> EventTranslator {
        EventTranslator {
            modifiers: ModifiersState::empty(),
            #[cfg(not(target_arch = "wasm32"))]
            drag: FileDrag::default(),
            composing: false,
            fingers: Vec::new(),
            pen: None,
            last_id: 0,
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

    /// Returns the modifiers that are down.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(crate) fn modifiers(&self) -> Modifiers {
        translate_modifiers(self.modifiers)
    }

    /// Translates one window event into the input events it is.
    ///
    /// `scale` is the number of physical pixels per logical pixel and must be
    /// positive.
    pub(crate) fn window_event(&mut self, event: &WindowEvent, scale: f32) -> Vec<InputEvent> {
        let mut reported = std::mem::take(&mut self.spare);
        if let Some((echo, position)) = self.echo.take()
            && finger_position(event) != Some(echo)
        {
            reported.push(InputEvent::pointer_moved(position));
        }
        if let WindowEvent::PointerMoved {
            position,
            source: PointerSource::Mouse,
            ..
        } = event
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

    /// Reports a held cursor move, if there is one.
    ///
    /// The event loop calls this once an event batch ends, when no finger follows
    /// a cursor move any more.
    pub(crate) fn flush(&mut self) -> Option<InputEvent> {
        let (_, position) = self.echo.take()?;
        Some(InputEvent::pointer_moved(position))
    }

    /// Translates one window event into an input event.
    ///
    /// Returns `None` when the event maps to no input event, for example because
    /// the platform handles it elsewhere, such as a resize. `scale` is the number
    /// of physical pixels per logical pixel and must be positive.
    pub(crate) fn translate(&mut self, event: &WindowEvent, scale: f32) -> Option<InputEvent> {
        match event {
            WindowEvent::PointerMoved {
                device_id,
                position,
                source,
                ..
            } => {
                let position = logical_point(*position, scale);
                match source {
                    PointerSource::Touch { finger_id, force } => {
                        let known = self.finger(*device_id, *finger_id)?;
                        let pointer = finger(self.fingers[known].2, *force);
                        Some(InputEvent::PointerMoved { position, pointer })
                    }
                    PointerSource::TabletTool { kind, data } => {
                        let pointer = self.pen(*kind, Some(data));
                        Some(InputEvent::PointerMoved { position, pointer })
                    }
                    _ => Some(InputEvent::pointer_moved(position)),
                }
            }
            // No move follows for the place where a pointer comes in.
            WindowEvent::PointerEntered { position, kind, .. } => {
                let position = logical_point(*position, scale);
                match kind {
                    PointerKind::Touch(_) => None,
                    PointerKind::TabletTool(kind) => {
                        let pointer = self.pen(*kind, None);
                        Some(InputEvent::PointerMoved { position, pointer })
                    }
                    _ => Some(InputEvent::pointer_moved(position)),
                }
            }
            WindowEvent::PointerLeft {
                device_id, kind, ..
            } => match kind {
                // One that came up is gone already, so this one was taken away.
                PointerKind::Touch(id) => {
                    let known = self.finger(*device_id, *id)?;
                    let pointer = Pointer::touch(self.fingers.swap_remove(known).2);
                    Some(InputEvent::PointerCancelled { pointer })
                }
                PointerKind::TabletTool(kind) => {
                    let pointer = self.pen(*kind, None);
                    self.pen = None;
                    Some(InputEvent::PointerLeft { pointer })
                }
                _ => Some(InputEvent::pointer_left()),
            },
            WindowEvent::PointerButton {
                device_id,
                state,
                position,
                button,
                ..
            } => {
                let position = logical_point(*position, scale);
                let pressed = *state == ElementState::Pressed;
                let (pointer, button) = match button {
                    ButtonSource::Mouse(button) => (Pointer::MOUSE, pointer_button(*button)),
                    ButtonSource::Touch { finger_id, force } => {
                        let id = self.press_finger(*device_id, *finger_id, pressed)?;
                        (finger(id, *force), PointerButton::Primary)
                    }
                    ButtonSource::TabletTool { kind, button, data } => {
                        (self.pen(*kind, Some(data)), pen_button(*button))
                    }
                    ButtonSource::Unknown(number) => {
                        (Pointer::MOUSE, PointerButton::Other(*number))
                    }
                    _ => return None,
                };
                Some(if pressed {
                    InputEvent::PointerDown {
                        position,
                        button,
                        pointer,
                    }
                } else {
                    InputEvent::PointerUp {
                        position,
                        button,
                        pointer,
                    }
                })
            }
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
            #[cfg(not(target_arch = "wasm32"))]
            drag => self.drag.event(drag, scale),
            #[cfg(target_arch = "wasm32")]
            _ => None,
        }
    }

    /// Returns where the finger `id` of `device` is among those on the screen.
    fn finger(&self, device: Option<DeviceId>, id: FingerId) -> Option<usize> {
        let mut fingers = self.fingers.iter();
        fingers.position(|&(of, known, _)| (of, known) == (device, id))
    }

    /// Returns the id of a finger that comes down or up. One whose start was not
    /// reported is left out, and one that starts again before its end was reported
    /// keeps its id, so the app ends what it held.
    fn press_finger(
        &mut self,
        device: Option<DeviceId>,
        id: FingerId,
        pressed: bool,
    ) -> Option<PointerId> {
        match (self.finger(device, id), pressed) {
            (Some(known), true) => Some(self.fingers[known].2),
            (Some(known), false) => Some(self.fingers.swap_remove(known).2),
            (None, true) => {
                let new = self.next_id();
                self.fingers.push((device, id, new));
                Some(new)
            }
            (None, false) => None,
        }
    }

    /// Describes the pen that an event is about.
    fn pen(&mut self, kind: TabletToolKind, data: Option<&TabletToolData>) -> Pointer {
        let id = self.pen.unwrap_or_else(|| self.next_id());
        self.pen = Some(id);
        let mut pointer = match kind {
            TabletToolKind::Eraser => Pointer::eraser(id),
            _ => Pointer::pen(id),
        };
        if let Some(data) = data {
            pointer.pressure = data.force.map(|force| force.normalized(data.angle) as f32);
            let tilt = data.tilt.or_else(|| Some(data.angle?.tilt()));
            pointer.tilt = tilt.map(|tilt| (tilt.x.into(), tilt.y.into()));
        }
        pointer
    }

    fn next_id(&mut self) -> PointerId {
        self.last_id += 1;
        PointerId(self.last_id)
    }
}

/// Returns where the finger is that `event` is about, if it is about one.
fn finger_position(event: &WindowEvent) -> Option<PhysicalPosition<f64>> {
    match event {
        WindowEvent::PointerMoved {
            position,
            source: PointerSource::Touch { .. },
            ..
        }
        | WindowEvent::PointerEntered {
            position,
            kind: PointerKind::Touch(_),
            ..
        }
        | WindowEvent::PointerButton {
            position,
            button: ButtonSource::Touch { .. },
            ..
        } => Some(*position),
        _ => None,
    }
}

/// Describes the finger `id` that presses with `force`.
fn finger(id: PointerId, force: Option<Force>) -> Pointer {
    let mut pointer = Pointer::touch(id);
    pointer.pressure = force.map(|force| force.normalized(None) as f32);
    pointer
}

/// Converts a button of a pen, whose tip is one. On Windows its eraser is a button
/// that nothing but a press tells.
fn pen_button(button: TabletToolButton) -> PointerButton {
    const ERASER: TabletToolButton = TabletToolButton::Other(4);
    if cfg!(windows) && button == ERASER {
        return PointerButton::Primary;
    }
    match (Option::<MouseButton>::from(button), button) {
        (Some(button), _) => pointer_button(button),
        (None, TabletToolButton::Other(number)) => PointerButton::Other(number),
        _ => PointerButton::Primary,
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
pub(crate) fn logical_point(position: PhysicalPosition<f64>, scale: f32) -> Point {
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
        _ => Point::default(),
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
        other => PointerButton::Other(other as u16),
    }
}

/// Converts a logical winit key by its meaning.
fn key_name(key: &WinitKey) -> Key {
    match key {
        WinitKey::Character(text) if text == " " => Key::Space,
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
        meta: state.contains(ModifiersState::META),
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
