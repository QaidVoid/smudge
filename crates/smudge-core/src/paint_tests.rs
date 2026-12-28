#![cfg(debug_assertions)]

use crate::geometry::{Color, Corners, Point, Rect};
use crate::paint::{DisplayList, PaintOp, Shift};

/// Every frame keeps one item for each thing it draws, so a field that makes
/// all of them larger raises this on purpose.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(
        size_of::<super::DisplayItem>() <= 56,
        "an item of the display list has grown"
    );
};

fn fill() -> PaintOp {
    PaintOp::FillRect {
        rect: Rect::new(0.0, 0.0, 10.0, 10.0),
        radius: Corners::ZERO,
        color: Color::BLACK,
    }
}

#[test]
#[should_panic(expected = "PushClip with no matching PopClip")]
fn finish_panics_when_a_clip_is_not_closed() {
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
    list.push_op(fill());
    list.finish();
}

#[test]
#[should_panic(expected = "PopClip with no open clip")]
fn finish_panics_when_a_clip_is_closed_twice() {
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
    list.pop_clip();
    list.pop_clip();
    list.finish();
}

#[test]
fn finish_accepts_a_balanced_list() {
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
    list.extend_ops(&[fill()]);
    list.push_clip(Rect::new(2.0, 2.0, 4.0, 4.0));
    list.pop_clip();
    list.pop_clip();
    list.finish();
    assert_eq!(list.len(), 5);
}

/// A run at 16 logical pixels carrying `embolden` and `skew`, with no glyphs.
fn synthetic(embolden: f32, skew: f32) -> crate::paint::GlyphRun {
    crate::paint::GlyphRun {
        font: crate::paint::FontBlob {
            id: 0,
            data: std::sync::Arc::new(Vec::new()),
            index: 0,
        },
        size: 16.0,
        color: Color::BLACK,
        glyphs: Vec::new(),
        embolden,
        skew,
        coords: Vec::new(),
        ink_bounds: Rect::default(),
    }
}

#[test]
fn a_hand_built_run_draws_within_the_synthesis_limits() {
    use crate::paint::{MAX_EMBOLDEN, MAX_EMBOLDEN_SHARE, MAX_SKEW};

    assert_eq!(
        synthetic(0.5, 14.0).synthesis(),
        (0.5, 14.0),
        "text's values pass"
    );
    assert_eq!(
        synthetic(1.0e30, 90.0).synthesis(),
        (16.0 * MAX_EMBOLDEN_SHARE, MAX_SKEW)
    );
    assert_eq!(synthetic(-3.0, -90.0).synthesis(), (0.0, -MAX_SKEW));
    assert_eq!(synthetic(f32::NAN, f32::INFINITY).synthesis(), (0.0, 0.0));
    let huge = crate::paint::GlyphRun {
        size: 1.0e30,
        ..synthetic(f32::MAX, 0.0)
    };
    assert_eq!(
        huge.synthesis(),
        (MAX_EMBOLDEN, 0.0),
        "a huge size does not lift the cap"
    );
}

#[test]
fn a_scroll_by_whole_physical_pixels_keeps_the_fraction_of_a_place() {
    let places = [0.0, 0.249_999_99, 0.25, 0.5, 7.3, 190.75, 40_000.1];
    for scale in [1.0, 1.1, 1.75, 2.625, 2.75, 3.5] {
        for at in places {
            let still = Shift::default().pixels(Point { x: at, y: at }, scale);
            for pixels in 1..5000 {
                let mut shift = Shift::default();
                shift.push_offset(Point {
                    x: pixels as f32 / scale,
                    y: -(pixels as f32) / scale,
                });
                let moved = shift.pixels(Point { x: at, y: at }, scale);
                let whole = f64::from(pixels);
                assert_eq!(
                    moved,
                    [still[0] + whole, still[1] - whole],
                    "{at} at {scale}"
                );
                let fractions = [still[0], moved[0]].map(|x| x - x.floor());
                assert_eq!(fractions[0], fractions[1], "{at} at {scale}");
            }
        }
    }
}

#[test]
fn a_scroll_by_half_a_physical_pixel_is_no_whole_one() {
    let mut shift = Shift::default();
    shift.push_offset(Point {
        x: -4_194_304.5,
        y: -0.5,
    });
    let at = Point {
        x: 4_194_314.5,
        y: 3.0,
    };
    assert_eq!(shift.pixels(at, 1.0), [10.0, 2.5]);
}
