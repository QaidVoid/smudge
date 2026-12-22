//! Builds every pointer and gesture event from outside the crates that define
//! them, and matches them with room for the kinds and fields still to come.

use smudge::core::input::{
    GesturePhase, InputEvent, Pointer, PointerButton, PointerId, PointerKind,
};
use smudge::prelude::*;

/// Every pointer event of `pointer`, built field by field.
pub fn events(pointer: Pointer) -> [InputEvent; 6] {
    let position = Point { x: 4.0, y: 8.0 };
    let button = PointerButton::Primary;
    [
        InputEvent::PointerMoved { position, pointer },
        InputEvent::PointerDown {
            position,
            button,
            pointer,
        },
        InputEvent::PointerUp {
            position,
            button,
            pointer,
        },
        InputEvent::PointerCancelled { pointer },
        InputEvent::PointerLeft { pointer },
        InputEvent::PointerHandedOver { position, pointer },
    ]
}

/// The events of the mouse, through their constructors.
pub fn mouse_events() -> [InputEvent; 4] {
    let position = Point { x: 4.0, y: 8.0 };
    [
        InputEvent::pointer_moved(position),
        InputEvent::pointer_down(position, PointerButton::Primary),
        InputEvent::pointer_up(position, PointerButton::Primary),
        InputEvent::pointer_left(),
    ]
}

/// The touchpad gestures.
pub fn gestures() -> [InputEvent; 2] {
    [
        InputEvent::Pinch {
            phase: GesturePhase::Started,
            scale: 1.0,
        },
        InputEvent::Pan {
            phase: GesturePhase::Ended,
            delta: Point::default(),
        },
    ]
}

/// Names the pointer an event belongs to.
pub fn kind(event: &InputEvent) -> Option<PointerKind> {
    match event {
        InputEvent::PointerMoved { pointer, .. }
        | InputEvent::PointerDown { pointer, .. }
        | InputEvent::PointerUp { pointer, .. }
        | InputEvent::PointerCancelled { pointer }
        | InputEvent::PointerLeft { pointer }
        | InputEvent::PointerHandedOver { pointer, .. } => Some(pointer.kind),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_names_the_pointer_it_was_built_with() {
        let id = PointerId(3);
        for pointer in [
            Pointer::MOUSE,
            Pointer::touch(id).with_pressure(0.5),
            Pointer::pen(id).with_tilt(10.0, -20.0),
            Pointer::eraser(id),
        ] {
            for event in events(pointer) {
                assert_eq!(kind(&event), Some(pointer.kind));
            }
        }
        for event in mouse_events() {
            assert_eq!(kind(&event), Some(PointerKind::Mouse));
        }
        for event in gestures() {
            assert_eq!(kind(&event), None);
        }
    }
}
