use std::cell::Cell;
use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::brush::{Extend, Gradient};
use smudge_core::geometry::{Color, Point};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_core::path::{Dash, FillRule, LineCap, LineJoin, Path, PathPaint, Stroke};

use crate::encode::Encoder;
use crate::wire;

const COLOR: Color = Color::rgb(0, 0, 255);
const ARGB: i32 = 0xff00_00ff_u32 as i32;

fn copy<T: Copy>(cells: &[Cell<T>]) -> Vec<T> {
    cells.iter().map(Cell::get).collect()
}

/// Encodes the paths and returns the commands, the records after them and the
/// floats of both.
fn encode(encoder: &mut Encoder, paths: &[PathPaint], x: f32) -> (Vec<i32>, Vec<i32>, Vec<f32>) {
    let mut list = DisplayList::new();
    list.push_offset(Point { x, y: 0.0 });
    for path in paths {
        list.push_op(PaintOp::Path(Arc::new(path.clone())));
    }
    list.pop_offset();
    list.finish();
    let frame = FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[],
        full: true,
        clear_color: Color::rgba(0, 0, 0, 0),
        scale: 2.0,
    };
    encoder.encode(&frame, None, (200, 160));
    let ints = copy(encoder.ints());
    let split = ints[wire::BITMAPS] as usize;
    (
        ints[wire::HEADER..split].to_vec(),
        ints[split..ints[wire::INTS] as usize].to_vec(),
        copy(&encoder.floats()[..ints[wire::FLOATS] as usize]),
    )
}

/// How many paths and gradients the records make, and how many they let go.
fn changes(mut records: &[i32]) -> (usize, usize) {
    let (mut made, mut gone) = (0, 0);
    while let [change, rest @ ..] = records {
        if *change == wire::PATH {
            let end = rest[4..].iter().position(|segment| *segment == wire::END);
            records = &rest[5 + end.expect("the segments end")..];
            made += 1;
        } else if *change == wire::GRADIENT {
            records = &rest[5 + rest[4] as usize..];
            made += 1;
        } else {
            assert_eq!(*change, wire::PATH_FREE);
            records = &rest[1..];
            gone += 1;
        }
    }
    (made, gone)
}

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn triangle(size: f32) -> Path {
    Path::polygon([point(0.0, 0.0), point(size, 0.0), point(0.0, size)])
}

#[test]
fn a_path_arrives_with_every_segment_and_its_dashes() {
    let path = Path::new()
        .move_to(point(1.0, 2.0))
        .line_to(point(3.0, 4.0))
        .quad_to(point(5.0, 6.0), point(7.0, 8.0))
        .cubic_to(point(9.0, 10.0), point(11.0, 12.0), point(13.0, 14.0))
        .close();
    let stroke = Stroke::new(1.5, COLOR)
        .with_cap(LineCap::Round)
        .with_join(LineJoin::Bevel)
        .with_dash(Dash::new([3.0]));
    let paint = PathPaint::filled(path, COLOR)
        .with_fill_rule(FillRule::EvenOdd)
        .with_stroke(stroke);
    let (commands, records, floats) = encode(&mut Encoder::new(), &[paint], 10.0);
    assert_eq!(
        commands,
        [
            wire::FILL_PATH,
            0,
            ARGB,
            -1,
            wire::STROKE_PATH,
            0,
            ARGB,
            -1,
            1,
            2
        ]
    );
    assert_eq!(floats[..7], [22.0, 4.0, 2.0, 22.0, 4.0, 2.0, 1.5]);
    let segments = [wire::MOVE, wire::LINE, wire::QUAD, wire::CUBIC, wire::CLOSE];
    assert_eq!(records[..5], [wire::PATH, 0, 8, 1, 2]);
    assert_eq!(records[5..10], segments);
    assert_eq!(records[10..], [wire::END]);
    assert_eq!(floats[8..11], [0.0, 3.0, 3.0]);
    assert!(
        floats[11..]
            .iter()
            .copied()
            .eq((0..14).map(|at| (at / 2 * 2) as f32))
    );
}

#[test]
fn a_path_is_made_once_wherever_it_lies_and_whatever_its_color() {
    let mut encoder = Encoder::new();
    let blue = PathPaint::filled(triangle(20.0), COLOR);
    let thick = PathPaint::stroked(triangle(20.0), Stroke::new(3.0, Color::WHITE));
    let (_, records, _) = encode(&mut encoder, &[blue.clone(), thick], 0.0);
    assert_eq!(changes(&records), (1, 0));
    let (commands, records, _) = encode(&mut encoder, &[blue], 30.0);
    assert_eq!(commands, [wire::FILL_PATH, 0, ARGB, -1]);
    assert_eq!(records, []);
}

#[test]
fn a_path_goes_with_the_first_picture_that_does_not_draw_it() {
    let mut encoder = Encoder::new();
    for step in 0..50 {
        let paths = [0, 1].map(|at| PathPaint::filled(triangle(9.0 + (step + at) as f32), COLOR));
        let (commands, records, _) = encode(&mut encoder, &paths, 0.0);
        let numbers = [commands[1], commands[5]];
        assert_ne!(numbers[0], numbers[1]);
        assert!(numbers.iter().all(|number| (0..3).contains(number)));
        let expected = if step == 0 { (2, 0) } else { (1, 1) };
        assert_eq!(changes(&records), expected);
    }
    let (_, records, _) = encode(&mut encoder, &[], 0.0);
    assert_eq!(changes(&records), (0, 2));
}

#[test]
fn a_path_that_draws_nothing_has_no_command() {
    let clear = PathPaint::filled(triangle(20.0), Color::rgba(1, 2, 3, 0));
    let flat = PathPaint::stroked(triangle(20.0), Stroke::new(0.0, COLOR));
    let broken = PathPaint::filled(triangle(f32::NAN), COLOR);
    let (commands, records, _) = encode(&mut Encoder::new(), &[clear, flat, broken], 0.0);
    assert_eq!((commands, records), (Vec::new(), Vec::new()));
}

#[test]
fn equal_paths_in_many_places_are_made_once_and_stay_when_they_move() {
    let icon = |x: f32, y: f32| {
        let path = Path::new()
            .move_to(point(x + 3.3, y + 1.1))
            .quad_to(point(x + 7.7, y + 2.3), point(x + 9.1, y + 8.6))
            .line_to(point(x + 0.2, y + 5.9))
            .close();
        PathPaint::stroked(path, Stroke::new(1.5, COLOR))
    };
    let mut encoder = Encoder::new();
    for top in [0.0, 3.7, 7.1] {
        let rows: Vec<_> = (0..20)
            .map(|row| icon(16.1, top + 12.3 * row as f32))
            .collect();
        let (commands, records, floats) = encode(&mut encoder, &rows, 0.0);
        let expected = if top == 0.0 { (1, 0) } else { (0, 0) };
        assert_eq!(changes(&records), expected);
        assert!(commands.len() >= 6 * 4, "four rows show");
        for (row, place) in floats.as_chunks::<5>().0[..4].iter().enumerate() {
            let y = 2.0 * (top + 12.3 * row as f32 + 1.1);
            assert!((place[0] - 38.8).abs() < 0.01 && (place[1] - y).abs() < 0.01);
        }
    }
}

#[test]
fn a_gradient_is_made_once_and_moves_with_its_path() {
    let painted = |x: f32| {
        let gradient = Gradient::radial(point(x + 4.0, 5.0), 6.0)
            .with_stop(0.25, COLOR)
            .with_stop(1.0, Color::TRANSPARENT)
            .with_extend(Extend::Reflect);
        let stroke = Stroke::new(2.0, gradient.clone());
        let path = triangle(20.0).translated(point(x, 0.0));
        PathPaint::filled(path, gradient).with_stroke(stroke)
    };
    let mut encoder = Encoder::new();
    let (commands, records, floats) = encode(&mut encoder, &[painted(3.0)], 0.0);
    assert_eq!(changes(&records), (2, 0));
    let black = 0xff00_0000_u32 as i32;
    assert_eq!(commands[..4], [wire::FILL_PATH, 0, black, 1]);
    assert_eq!(commands[4..8], [wire::STROKE_PATH, 0, black, 1]);
    let made = records.iter().position(|int| *int == wire::GRADIENT);
    let made = &records[made.expect("a gradient")..];
    assert_eq!((made[1], &made[3..]), (1, &[2, 2, 2, ARGB, 0][..]));
    let lengths = &floats[made[2] as usize..];
    assert_eq!(lengths[..6], [4.0, 5.0, 6.0, 0.0, 0.25, 1.0]);
    let (_, records, _) = encode(&mut encoder, &[painted(30.0)], 3.0);
    assert_eq!(changes(&records), (0, 0));
    let (_, records, _) = encode(&mut encoder, &[], 0.0);
    assert_eq!(changes(&records), (0, 2));
}

#[test]
fn a_gradient_with_the_smallest_change_is_another_one() {
    let bands = |end: f32| {
        let gradient = Gradient::linear(point(5.0, 0.0), point(end, 0.0))
            .with_stop(0.0, COLOR)
            .with_stop(1.0, Color::WHITE)
            .with_extend(Extend::Repeat);
        PathPaint::filled(triangle(20.0), gradient)
    };
    let mut encoder = Encoder::new();
    encode(&mut encoder, &[bands(6.0)], 0.0);
    let (_, records, _) = encode(&mut encoder, &[bands(6.001)], 0.0);
    assert_eq!(changes(&records), (1, 1));
}

#[test]
fn a_conic_gradient_arrives_with_its_angle_in_degrees() {
    let turn = Gradient::conic(point(9.0, 7.0), std::f32::consts::FRAC_PI_2)
        .with_stop(0.0, COLOR)
        .with_stop(1.0, Color::WHITE);
    let path = triangle(20.0).translated(point(4.0, 1.0));
    let paint = PathPaint::filled(path, turn);
    let (_, records, floats) = encode(&mut Encoder::new(), &[paint], 0.0);
    let made = records.iter().position(|int| *int == wire::GRADIENT);
    let made = &records[made.expect("a gradient")..];
    assert_eq!(made[3..6], [3, 0, 2]);
    assert_eq!(floats[made[2] as usize..][..3], [5.0, 6.0, 90.0]);
}
