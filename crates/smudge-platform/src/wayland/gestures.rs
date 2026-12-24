//! What several fingers do on the touchpad of each seat, beside scrolling.

use smudge_core::geometry::Point;
use smudge_core::input::{GesturePhase, InputEvent};
use wayland_client::protocol::wl_pointer::WlPointer;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{
    self, ZwpPointerGesturePinchV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_swipe_v1::{
    self, ZwpPointerGestureSwipeV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;

use super::State;
use super::pointer::{Seats, point};

/// The least distance of the fingers of a pinch, as a part of that at its start.
const LEAST: f64 = 0.01;

/// The gestures on the touchpads of a seat, of which there is one at a time.
pub(super) struct Gestures {
    swipe: ZwpPointerGestureSwipeV1,
    pinch: ZwpPointerGesturePinchV1,
    /// What the fingers do now.
    now: Option<Gesture>,
}

/// What the fingers on a touchpad do.
struct Gesture {
    /// The window that hears of it.
    window: u64,
    /// Whether it is a pinch, and otherwise a swipe.
    is_pinch: bool,
    /// How far the fingers of a pinch are apart, with 1 at its start.
    scale: f64,
}

impl Gesture {
    /// Returns the event that it is in `phase` now, without a change.
    fn turns(&self, phase: GesturePhase) -> InputEvent {
        if self.is_pinch {
            InputEvent::Pinch { phase, scale: 1.0 }
        } else {
            let delta = Point::default();
            InputEvent::Pan { phase, delta }
        }
    }
}

impl Drop for Gestures {
    fn drop(&mut self) {
        self.swipe.destroy();
        self.pinch.destroy();
    }
}

impl Gestures {
    /// Follows the gestures of `pointer`, which belongs to the seat `global`.
    pub(super) fn new(
        all: &ZwpPointerGesturesV1,
        pointer: &WlPointer,
        queue: &QueueHandle<State>,
        global: u32,
    ) -> Gestures {
        Gestures {
            swipe: all.get_swipe_gesture(pointer, queue, global),
            pinch: all.get_pinch_gesture(pointer, queue, global),
            now: None,
        }
    }
}

impl Seats {
    fn gestures(&mut self, global: u32) -> Option<&mut Gestures> {
        self.mouse(global)?.gestures.as_mut()
    }

    /// Starts a pinch or a swipe of the seat `global` on `window`.
    fn begin_gesture(&mut self, global: u32, window: Option<u64>, is_pinch: bool) {
        self.end_gesture(global, GesturePhase::Cancelled);
        let (Some(gestures), Some(window)) = (self.gestures(global), window) else {
            return;
        };
        let gesture = Gesture {
            window,
            is_pinch,
            scale: 1.0,
        };
        let input = gesture.turns(GesturePhase::Started);
        gestures.now = Some(gesture);
        self.hear(window, input);
    }

    /// Notes that the fingers of the seat `global` moved by `delta` and are apart
    /// by `scale` since the gesture started. A pinch can do both at once.
    fn change_gesture(&mut self, global: u32, delta: Point, scale: f64) {
        let gestures = self.gestures(global);
        let Some(gesture) = gestures.and_then(|gestures| gestures.now.as_mut()) else {
            return;
        };
        let (window, phase) = (gesture.window, GesturePhase::Changed);
        let scale = scale.max(LEAST);
        let factor = (scale / std::mem::replace(&mut gesture.scale, scale)) as f32;
        if delta != Point::default() {
            self.hear(window, InputEvent::Pan { phase, delta });
        }
        if factor != 1.0 {
            let scale = factor;
            self.hear(window, InputEvent::Pinch { phase, scale });
        }
    }

    /// Ends the gesture of the seat `global` with `phase`, if there is one.
    pub(super) fn end_gesture(&mut self, global: u32, phase: GesturePhase) {
        let gestures = self.gestures(global);
        if let Some(gesture) = gestures.and_then(|gestures| gestures.now.take()) {
            self.hear(gesture.window, gesture.turns(phase));
        }
    }
}

/// Returns how a gesture ends of which the compositor says whether it was
/// `cancelled`.
fn end(cancelled: i32) -> GesturePhase {
    if cancelled == 0 {
        GesturePhase::Ended
    } else {
        GesturePhase::Cancelled
    }
}

impl Dispatch<ZwpPointerGestureSwipeV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGestureSwipeV1,
        event: zwp_pointer_gesture_swipe_v1::Event,
        &global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_pointer_gesture_swipe_v1::Event;
        let mut seats = state.0.seats.borrow_mut();
        match event {
            Event::Begin { surface, .. } => {
                seats.begin_gesture(global, state.0.owner(&surface), false);
            }
            Event::Update { dx, dy, .. } => seats.change_gesture(global, point(dx, dy), 1.0),
            Event::End { cancelled, .. } => seats.end_gesture(global, end(cancelled)),
            _ => {}
        }
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        &global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_pointer_gesture_pinch_v1::Event;
        let mut seats = state.0.seats.borrow_mut();
        match event {
            Event::Begin { surface, .. } => {
                seats.begin_gesture(global, state.0.owner(&surface), true);
            }
            Event::Update { dx, dy, scale, .. } => {
                seats.change_gesture(global, point(dx, dy), scale);
            }
            Event::End { cancelled, .. } => seats.end_gesture(global, end(cancelled)),
            _ => {}
        }
    }
}
