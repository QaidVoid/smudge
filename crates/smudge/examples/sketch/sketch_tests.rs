use smudge::core::input::{InputEvent, Pointer, PointerId};
use smudge_test::Harness;

use super::*;

/// Draws a line of `pointer` from the left to the right at `y`.
fn stroke(harness: &mut Harness, pointer: Pointer, y: f32) {
    let button = PointerButton::Primary;
    let at = |x| Point { x, y };
    harness.event(InputEvent::PointerMoved {
        position: at(50.0),
        pointer,
    });
    harness.event(InputEvent::PointerDown {
        position: at(50.0),
        button,
        pointer,
    });
    for x in [100.0, 150.0, 200.0] {
        harness.event(InputEvent::PointerMoved {
            position: at(x),
            pointer,
        });
    }
    harness.event(InputEvent::PointerUp {
        position: at(200.0),
        button,
        pointer,
    });
    harness.settle();
}

/// Returns how many pixels are inked in the middle of the lines.
fn inked(harness: &Harness) -> usize {
    let is_dark = |y: &u32| harness.pixel(125, *y).expect("the window has it")[0] < 100;
    (60..300).filter(is_dark).count()
}

#[test]
fn a_line_is_as_wide_as_the_pen_presses_and_can_be_erased() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 300.0, 1.0, sketch);
    harness.settle();
    let pen = Pointer::pen(PointerId(3));
    let mut widths = Vec::new();
    for pointer in [
        pen.with_pressure(0.1),
        pen.with_pressure(0.9),
        Pointer::MOUSE,
    ] {
        stroke(&mut harness, pointer, 200.0);
        widths.push(inked(&harness));
        harness.press("role:button[Undo]").expect("a button");
        harness.settle();
        assert_eq!(inked(&harness), 0, "undone");
    }
    let [light, hard, mouse] = widths[..] else {
        panic!("three lines");
    };
    assert!(light >= 1 && hard > 3 * light, "{widths:?}");
    assert!((light..hard).contains(&mouse), "{widths:?}");

    stroke(&mut harness, pen.with_pressure(0.5), 200.0);
    let drawn = inked(&harness);
    let eraser = Pointer::eraser(PointerId(4)).with_pressure(0.5);
    stroke(&mut harness, eraser, 200.0);
    assert_eq!(inked(&harness), 0, "erased");
    harness.press("role:button[Undo]").expect("a button");
    harness.settle();
    assert_eq!(inked(&harness), drawn, "the eraser is undone too");
}
