use proptest::prelude::*;

use super::*;
use crate::path::Segment;

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn close(left: &Path, right: &Path, within: f32) {
    let numbers = |path: &Path| -> Vec<(u8, Vec<f32>)> {
        path.segments()
            .iter()
            .map(|segment| match *segment {
                Segment::MoveTo(a) => (0, vec![a.x, a.y]),
                Segment::LineTo(a) => (1, vec![a.x, a.y]),
                Segment::QuadTo(a, b) => (2, vec![a.x, a.y, b.x, b.y]),
                Segment::CubicTo(a, b, c) => (3, vec![a.x, a.y, b.x, b.y, c.x, c.y]),
                Segment::Close => (4, Vec::new()),
            })
            .collect()
    };
    let (a, b) = (numbers(left), numbers(right));
    assert!(
        a.len() == b.len()
            && a.iter()
                .zip(&b)
                .all(|(a, b)| a.0 == b.0
                    && a.1.iter().zip(&b.1).all(|(a, b)| (a - b).abs() <= within)),
        "{left:?}\n{right:?}"
    );
}

#[test]
fn every_command_draws_from_where_the_last_one_ended() {
    let path = parse("M1 2 L3 4 h2 V8 H1 v-2 q1 1 2 0 t2 0 C1 1 2 2 3 3 s1 1 2 2 z l1 1").unwrap();
    let expected = Path::new()
        .move_to(at(1.0, 2.0))
        .line_to(at(3.0, 4.0))
        .line_to(at(5.0, 4.0))
        .line_to(at(5.0, 8.0))
        .line_to(at(1.0, 8.0))
        .line_to(at(1.0, 6.0))
        .quad_to(at(2.0, 7.0), at(3.0, 6.0))
        .quad_to(at(4.0, 5.0), at(5.0, 6.0))
        .cubic_to(at(1.0, 1.0), at(2.0, 2.0), at(3.0, 3.0))
        .cubic_to(at(4.0, 4.0), at(4.0, 4.0), at(5.0, 5.0))
        .close()
        .line_to(at(2.0, 3.0));
    assert_eq!(path, expected);
}

#[test]
fn a_smooth_curve_without_a_curve_before_it_starts_straight() {
    let path = parse("M1 1 S2 2 3 1 T5 1").unwrap();
    let expected = Path::new()
        .move_to(at(1.0, 1.0))
        .cubic_to(at(1.0, 1.0), at(2.0, 2.0), at(3.0, 1.0))
        .quad_to(at(3.0, 1.0), at(5.0, 1.0));
    assert_eq!(path, expected);
}

#[test]
fn numbers_need_no_more_space_than_it_takes_to_tell_them_apart() {
    let spaced = parse("M 0.5 , -0.5 L 0.5 0.5 L 10 -2 A 1 1 0 0 1 12 -2").unwrap();
    assert_eq!(parse("M.5-.5.5.5 1e1-2a1 1 0 012 0").unwrap(), spaced);
    assert_eq!(
        parse("\n\tM.5-.5L.5.5+10-2A1,1,0,0,1,12,-2 ").unwrap(),
        spaced
    );
}

#[test]
fn an_arc_follows_its_flags_and_its_turn() {
    let middle = |data: &str| match parse(data).unwrap().segments()[1] {
        Segment::CubicTo(_, _, to) => to,
        other => panic!("{other:?}"),
    };
    let near = |a: Point, x: f32, y: f32| (a.x - x).abs() < 1e-4 && (a.y - y).abs() < 1e-4;
    assert!(near(middle("M0 5A5 5 0 0 1 10 5"), 5.0, 0.0));
    assert!(near(middle("M0 5A5 5 0 0 0 10 5"), 5.0, 10.0));
    assert!(near(middle("M0 5A1 1 0 0 1 10 5"), 5.0, 0.0), "it grows");
    assert!(near(middle("M0 5A5 9 0 0 1 10 5"), 5.0, -4.0));
    assert!(near(middle("M0 5A9 5 90 0 1 10 5"), 5.0, -4.0));

    let bounds = |data: &str| parse(data).unwrap().bounds();
    let corner = std::f32::consts::SQRT_2 * 5.0;
    assert!(
        bounds("M0 5A5 5 0 0 1 5 0").width() <= 5.001,
        "the short way"
    );
    assert!(
        bounds("M0 5A5 5 0 1 1 5 0").width() > corner,
        "the long way"
    );
}

#[test]
fn an_arc_without_a_radius_or_a_way_to_go_stays_simple() {
    let line = Path::line(at(1.0, 1.0), at(4.0, 5.0));
    assert_eq!(parse("M1 1A0 3 0 0 1 4 5").unwrap(), line);
    assert_eq!(parse("M1 1a3 3 0 1 1 0 0L4 5").unwrap(), line);
}

#[test]
fn empty_data_is_an_empty_path() {
    assert_eq!(parse("").unwrap(), Path::new());
    assert_eq!(parse(" \n ").unwrap(), Path::new());
}

#[test]
fn wrong_data_says_what_is_wrong() {
    for (data, message) in [
        ("L1 1", "starts with M"),
        ("3 4", "expected a path command"),
        ("M1", "expected a number"),
        ("M1 1 R2 2", "expected a path command"),
        ("M1 1 é", "expected a path command"),
        ("M1 1,", "after the comma"),
        ("M1 1L", "expected a number"),
        ("M1 1L2 2 3", "expected a number"),
        ("M1,,1", "expected a number"),
        ("M1 1z2 2", "expected a path command"),
        ("M1 1A1 1 0 2 0 3 3", "flag"),
        ("MNaN 1", "expected a number"),
        ("Minf 1", "expected a number"),
        ("M1e999 1", "expected a number"),
        ("M1e300 1", "too far"),
        ("M1000001 1", "too far"),
        ("M1 1A1e300 1e300 0 0 1 1e308 1e308", "too far"),
    ] {
        let error = parse(data).unwrap_err();
        assert!(error.contains(message), "{data}: {error}");
    }
}

#[test]
fn the_length_of_the_data_is_limited() {
    let data = |length: usize| format!("M0 0{}", "h1".repeat((length - 4) / 2));
    assert_eq!(parse(&data(4096)).unwrap().segments().len(), 2047);
    assert!(parse(&data(4098)).unwrap_err().contains("4096"));
}

/// A command with its numbers, whose last two are where it ends.
fn command() -> impl Strategy<Value = (char, Vec<i32>)> {
    prop_oneof![
        Just(('M', 2)),
        Just(('L', 2)),
        Just(('T', 2)),
        Just(('Q', 4)),
        Just(('S', 4)),
        Just(('C', 6)),
        Just(('A', 5)),
        Just(('Z', 0)),
    ]
    .prop_flat_map(|(letter, count)| (Just(letter), prop::collection::vec(-99..99, count)))
}

/// Writes `commands` in quarters, relative and packed when they are asked for.
fn written(commands: &[(char, Vec<i32>)], relative: bool, packed: bool) -> String {
    let (mut at, mut start) = ([0, 0], [0, 0]);
    let mut out = String::new();
    for (letter, numbers) in commands {
        out.push(if relative {
            letter.to_ascii_lowercase()
        } else {
            *letter
        });
        for (index, number) in numbers.iter().enumerate() {
            let arc = *letter == 'A';
            let text = if arc && index == 2 {
                let (large, sweep) = (number & 1, number >> 1 & 1);
                if packed {
                    format!(" 30 {large}{sweep}")
                } else {
                    format!(" 30 , {large} {sweep} ")
                }
            } else {
                String::new()
            };
            out.push_str(&text);
            let number = match (arc, index) {
                (true, 2) => continue,
                (true, 0 | 1) => *number,
                (true, _) => number - if relative { at[index - 3] } else { 0 },
                _ => number - if relative { at[index % 2] } else { 0 },
            };
            let number = (f64::from(number) / 4.0).to_string();
            if packed {
                let short = number.replacen(
                    "0.",
                    ".",
                    usize::from(number.trim_start_matches('-').starts_with("0.")),
                );
                if !short.starts_with('-') && index > 0 {
                    out.push(' ');
                }
                out.push_str(&short);
            } else {
                out.push_str(&format!(" {number} ,"));
            }
        }
        if out.ends_with(',') {
            out.pop();
        }
        match (*letter, numbers.as_slice()) {
            ('Z', _) => at = start,
            (_, [.., x, y]) => at = [*x, *y],
            _ => {}
        }
        if *letter == 'M' {
            start = at;
        }
    }
    out
}

proptest! {
    #[test]
    fn the_same_shape_reads_the_same_in_every_spelling(
        mut commands in prop::collection::vec(command(), 1..12),
        first in prop::collection::vec(-99..99, 2),
    ) {
        commands.insert(0, ('M', first));
        let plain = parse(&written(&commands, false, false)).unwrap();
        for (relative, packed) in [(false, true), (true, false), (true, true)] {
            let text = written(&commands, relative, packed);
            close(&plain, &parse(&text).expect(&text), 1e-2);
        }
    }

    #[test]
    fn any_text_is_a_path_that_draws_or_an_error(
        data in "[MmLlHhVvCcSsQqTtAaZz0-9eE., +-]{0,120}",
    ) {
        if let Ok(path) = parse(&data) {
            prop_assert!(path.segments().is_empty() || path.is_drawable());
        }
        if let Ok(path) = parse(&format!("M0 0{data}")) {
            prop_assert!(path.is_drawable());
        }
    }
}
