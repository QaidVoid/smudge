//! The screen of this example: a window on the desktop that shows the output
//! and hands its mouse and keyboard over.
//!
//! A window manager has a display and input devices of its own instead, and
//! nothing here belongs to embedding an app.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use consumer_compositor::{Compositor, CursorIcon, Error};
use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState, Keycode};
use smithay::input::pointer::AxisFrame;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::error::CreateWindowError;
use winit::event::{
    ButtonSource, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent,
};
use winit::event_loop::pump_events::PumpStatus;
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::platform::scancode::PhysicalKeyExtScancode;
use winit::platform::wayland::ActiveEventLoopExtWayland;
use winit::window::{Window, WindowAttributes, WindowId};

/// The size of the window in logical pixels.
const SIZE: LogicalSize<f64> = LogicalSize::new(1024.0, 640.0);

/// How far one step of the wheel scrolls, in logical pixels.
const STEP: f64 = 15.0;

/// Why an event loop of another system cannot show the output.
const NO_PUMP: &str = "the event loop cannot run in turns";

/// A window that shows the output of the compositor.
pub struct Nested {
    /// The desktop's events, until they are handed out.
    desktop: EventLoop,
    surface: Surface<OwnedDisplayHandle, Box<dyn Window>>,
    input: Input,
    /// The size and the scale that the output has.
    shown: ((i32, i32), f64),
    /// What the desktop shows as the pointer over the window.
    cursor: Option<CursorIcon>,
}

/// What the window hands over to the compositor.
struct Input {
    started: Instant,
    /// The keys that are down. The desktop does not say that they come up
    /// once another window has the keyboard.
    keys: Vec<Keycode>,
    size: PhysicalSize<u32>,
    scale: f64,
    /// Whether the desktop lost the pixels of the window. A window of another
    /// size gets a new frame anyway.
    is_blank: bool,
}

impl Nested {
    /// Opens the window, and lets what happens to it wake an event loop.
    ///
    /// # Errors
    ///
    /// Returns an error when there is no desktop to open a window on.
    pub fn open(events: &LoopHandle<'static, Compositor>) -> Result<Nested, Error> {
        let mut desktop = EventLoop::new()?;
        let mut opener = Opener::default();
        while opener.window.is_none() {
            let pump = desktop.pump_events_ext().ok_or(NO_PUMP)?;
            if let PumpStatus::Exit(_) = pump.pump_app_events(None, &mut opener) {
                return Err("the desktop closed the window".into());
            }
        }
        let window = opener.window.ok_or("the window did not open")??;
        let context = Context::new(desktop.owned_display_handle())?;

        let readable = desktop.as_fd_ext().ok_or(NO_PUMP)?.as_fd();
        let source = Generic::new(readable.try_clone_to_owned()?, Interest::READ, Mode::Level);
        events.insert_source(source, |_, _, _| Ok(PostAction::Continue))?;
        let input = Input {
            started: Instant::now(),
            keys: Vec::new(),
            size: window.surface_size(),
            scale: window.scale_factor(),
            is_blank: false,
        };
        let surface = Surface::new(&context, window)?;
        Ok(Nested {
            shown: input.output(),
            cursor: Some(CursorIcon::Default),
            desktop,
            surface,
            input,
        })
    }

    /// The size of the window in pixels, and its scale.
    pub fn size(&self) -> ((i32, i32), f64) {
        self.shown
    }

    /// Hands over what happened to the window, and returns whether it is still
    /// open.
    pub fn hand_over(&mut self, compositor: &mut Compositor) -> Result<bool, Error> {
        let mut handler = Handler {
            compositor,
            input: &mut self.input,
        };
        let status = self
            .desktop
            .pump_events_ext()
            .ok_or(NO_PUMP)?
            .pump_app_events(Some(Duration::ZERO), &mut handler);
        let wanted = self.input.output();
        if self.shown != wanted {
            self.shown = wanted;
            self.input.is_blank = false;
            compositor.resize(wanted.0, wanted.1)?;
        }
        Ok(matches!(status, PumpStatus::Continue))
    }

    /// Shows the frame that the compositor drew, if it drew one or the desktop
    /// lost the last one. The desktop draws the pointer, except where a client has
    /// a picture for it.
    pub fn show(&mut self, compositor: &mut Compositor) -> Result<(), Error> {
        let cursor = compositor.cursor();
        if self.cursor != cursor {
            self.cursor = cursor;
            let window = self.surface.window();
            window.set_cursor_visible(cursor.is_some());
            window.set_cursor(cursor.unwrap_or_default().into());
        }
        let is_blank = std::mem::take(&mut self.input.is_blank);
        if !compositor.take_frame() && !is_blank {
            return Ok(());
        }
        let (width, height) = self.shown.0;
        let side = |length: i32| NonZeroU32::new(length as u32).unwrap_or(NonZeroU32::MIN);
        self.surface.resize(side(width), side(height))?;
        let mut shown = self.surface.buffer_mut()?;
        for (shown, drawn) in shown.iter_mut().zip(compositor.pixels()?.as_chunks().0) {
            *shown = u32::from_le_bytes(*drawn);
        }
        shown.present()?;
        Ok(())
    }
}

impl Input {
    /// The size in pixels and the scale that the output is to have.
    fn output(&self) -> ((i32, i32), f64) {
        let side = |length: u32| length.max(1) as i32;
        ((side(self.size.width), side(self.size.height)), self.scale)
    }
}

/// Opens the window, which the desktop allows only while its events are read.
#[derive(Default)]
struct Opener {
    window: Option<Result<Box<dyn Window>, CreateWindowError>>,
}

impl ApplicationHandler for Opener {
    fn can_create_surfaces(&mut self, desktop: &dyn ActiveEventLoop) {
        let attributes = WindowAttributes::default()
            .with_title("A compositor in a window")
            .with_surface_size(SIZE);
        self.window = Some(desktop.create_window(attributes));
    }

    fn window_event(&mut self, _: &dyn ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

/// Hands the events of the window over while the compositor is at hand.
///
/// On X11 the pointer also leaves the window in the middle of a drag, whose
/// moves and release still arrive, and a window that gets the keyboard hears of
/// the keys that are down already, which were pressed for another one.
struct Handler<'a> {
    compositor: &'a mut Compositor,
    input: &'a mut Input,
}

impl ApplicationHandler for Handler<'_> {
    fn can_create_surfaces(&mut self, _: &dyn ActiveEventLoop) {}

    fn window_event(&mut self, desktop: &dyn ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let time = self.input.started.elapsed().as_millis() as u32;
        let scale = self.input.scale;
        match event {
            WindowEvent::CloseRequested => desktop.exit(),
            WindowEvent::SurfaceResized(size) => self.input.size = size,
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => self.input.scale = scale_factor,
            WindowEvent::RedrawRequested => self.input.is_blank = true,
            WindowEvent::PointerMoved { position, .. }
            | WindowEvent::PointerEntered { position, .. } => {
                let place = (position.x / scale, position.y / scale);
                self.compositor.pointer_moved(place.into(), time);
            }
            WindowEvent::PointerLeft { .. }
                if desktop.is_wayland() || !self.compositor.is_pressed() =>
            {
                self.compositor.release_buttons(time);
                self.compositor.pointer_moved((-1.0, -1.0).into(), time);
            }
            WindowEvent::PointerButton {
                state,
                button: ButtonSource::Mouse(button),
                ..
            } => {
                let state = match state {
                    ElementState::Pressed => ButtonState::Pressed,
                    ElementState::Released => ButtonState::Released,
                };
                if let Some(button) = code(button) {
                    self.compositor.pointer_button(button, state, time);
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let turn = match delta {
                    MouseScrollDelta::LineDelta(x, y) => steps(time, x, y),
                    MouseScrollDelta::PixelDelta(by) => glide(time, by, scale, phase),
                    _ => return,
                };
                self.compositor.pointer_scrolled(turn);
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if !event.repeat => {
                let Some(code) = event.physical_key.to_scancode() else {
                    return;
                };
                let code = Keycode::new(code + 8);
                let held = self.input.keys.iter().position(|key| *key == code);
                match (event.state, held) {
                    (ElementState::Pressed, None) if !is_synthetic => {
                        self.input.keys.push(code);
                        self.compositor.key(code, KeyState::Pressed, time);
                    }
                    (ElementState::Released, Some(held)) => {
                        self.input.keys.remove(held);
                        self.compositor.key(code, KeyState::Released, time);
                    }
                    _ => {}
                }
            }
            WindowEvent::Focused(false) => {
                for code in self.input.keys.drain(..) {
                    self.compositor.key(code, KeyState::Released, time);
                }
                self.compositor.release_buttons(time);
            }
            _ => {}
        }
    }
}

/// The code Linux has for a button.
fn code(button: MouseButton) -> Option<u32> {
    match button {
        MouseButton::Left => Some(0x110),
        MouseButton::Right => Some(0x111),
        MouseButton::Middle => Some(0x112),
        MouseButton::Back => Some(0x113),
        MouseButton::Forward => Some(0x114),
        _ => None,
    }
}

/// Some steps of a wheel, which the desktop counts up and to the left.
fn steps(time: u32, x: f32, y: f32) -> AxisFrame {
    let turn = AxisFrame::new(time).source(AxisSource::Wheel);
    let sides = [(Axis::Horizontal, x), (Axis::Vertical, y)];
    let moved = sides.into_iter().filter(|(_, steps)| *steps != 0.0);
    moved.fold(turn, |turn, (axis, steps)| {
        turn.v120(axis, (-steps * 120.0) as i32)
            .value(axis, f64::from(-steps) * STEP)
    })
}

/// A motion of fingers on a touchpad, which ends when they leave it.
fn glide(time: u32, by: PhysicalPosition<f64>, scale: f64, phase: TouchPhase) -> AxisFrame {
    let turn = AxisFrame::new(time).source(AxisSource::Finger);
    match phase {
        TouchPhase::Ended | TouchPhase::Cancelled => {
            turn.stop(Axis::Horizontal).stop(Axis::Vertical)
        }
        _ => turn
            .value(Axis::Horizontal, -by.x / scale)
            .value(Axis::Vertical, -by.y / scale),
    }
}
