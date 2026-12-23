//! Lists that a finger scrolls, and what a frame of them costs without a
//! window.

use std::fmt::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::input::{InputEvent, Pointer, PointerButton, PointerId};
use smudge::prelude::*;

use crate::cells::{avatar, card};
use crate::pixels::Surface;

/// What a list shows.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Rows {
    /// 10,000 rows of text.
    Text,
    /// 300 cards with a picture.
    Cards {
        /// Whether the list has a rounded clip.
        rounded: bool,
        /// Whether each card has a shadow.
        shadows: bool,
        /// Whether one line of each card has an opacity.
        faded: bool,
    },
}

impl Rows {
    /// Returns the list that the check calls `name`.
    pub(crate) fn named(name: &str) -> Option<Rows> {
        let cards = |rounded, shadows, faded| Rows::Cards {
            rounded,
            shadows,
            faded,
        };
        Some(match name {
            "rows" => Rows::Text,
            "cards" => cards(true, true, true),
            "cards-square" => cards(false, true, true),
            "cards-flat" => cards(true, false, true),
            "cards-square-flat" => cards(false, false, true),
            "cards-solid" => cards(true, true, false),
            _ => return None,
        })
    }
}

/// Builds the list `rows` for a surface.
pub(crate) fn rows(rows: Rows, surface: Surface) -> AnyElement {
    let cards = rows != Rows::Text;
    let (round, shadows, faded) = match rows {
        Rows::Text => (false, false, false),
        Rows::Cards {
            rounded,
            shadows,
            faded,
        } => (rounded, shadows, faded),
    };
    let (count, height) = if cards { (300, 72.0) } else { (10_000, 24.0) };
    let items: Rc<[usize]> = (0..count).collect();
    let picture = avatar();
    let build = move |row: &usize| {
        if cards {
            let opacity = if faded { 0.7 } else { 1.0 };
            let mut card = card(*row, &picture, opacity).width(pct(100.0));
            if !shadows {
                card = card.shadows(Rc::<[Shadow]>::from([]));
            }
            return panel().padding(px(6.0)).child(card).into_any();
        }
        label(characters(*row).as_str())
            .height(px(height))
            .into_any()
    };
    virtual_list_keyed(move || items.clone(), |row| *row, height, build)
        .width(px(surface.width as f32 / surface.scale))
        .height(pct(100.0))
        .clip(true)
        .corner_radius(if round { 24.0 } else { 0.0 })
        .into_any()
}

/// The text of a row: a character that no row near it has, and more of the
/// 3,500 common ones, each as often as in real text, where the use of a
/// character falls with its rank. Characters of a similar rank lie far apart
/// in the font.
fn characters(row: usize) -> String {
    let character = |place: usize| char::from_u32(0x4E00 + (place * 7919 % 20_000) as u32);
    let mut random = row as u32;
    let common = (0..19).filter_map(|_| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let share = (random >> 8) as f32 / (1 << 24) as f32;
        character(3500_f32.powf(share) as usize)
    });
    let text = character(3500 + row).into_iter().chain(common);
    format!("{row} ").chars().chain(text).collect()
}

/// Scrolls a list in an app without a window at 1,000 logical pixels in a
/// second, without a pause and at the pace of two displays. Returns a line for
/// each pace with the milliseconds of each part of a frame, on average and in
/// all but a tenth of the frames.
pub(crate) fn profile(list: Rows, surface: Surface) -> String {
    let paces = [(8333, false), (8333, true), (16667, true)];
    let lines = paces.map(|(pace, sleeps)| paced(list, surface, pace, sleeps));
    lines.join("\n")
}

/// Scrolls a list with a frame every `pace` microseconds, or one after the
/// other when it never `sleeps`.
fn paced(list: Rows, surface: Surface, pace: u64, sleeps: bool) -> String {
    let viewport = Size::new(
        surface.width as f32 / surface.scale,
        surface.height as f32 / surface.scale,
    );
    let config = AppConfig {
        viewport,
        scale: surface.scale,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, move || rows(list, surface));
    app.frame();
    app.frame();
    let mut time = Instant::now();
    let mut place = Point {
        x: viewport.width / 2.0,
        y: viewport.height * 0.8,
    };
    let finger = |time| Pointer::touch(PointerId(1)).with_time(time);
    app.handle_event(InputEvent::PointerDown {
        position: place,
        button: PointerButton::Primary,
        pointer: finger(time),
    });
    const PARTS: [&str; 6] = ["input", "effects", "layout", "paint", "list", "all"];
    let mut times: [Vec<Duration>; PARTS.len()] = Default::default();
    for _ in 0..150 {
        time += Duration::from_micros(pace);
        place.y -= pace as f32 / 1000.0;
        if sleeps {
            std::thread::sleep(time.saturating_duration_since(Instant::now()));
        }
        let start = Instant::now();
        app.handle_event(InputEvent::PointerMoved {
            position: place,
            pointer: finger(time),
        });
        let input = start.elapsed();
        app.frame_at(time);
        let all = start.elapsed();
        let stats = app.stats();
        let parts = [
            input,
            stats.flush,
            stats.layout,
            stats.paint,
            stats.list,
            all,
        ];
        for (times, part) in times.iter_mut().zip(parts) {
            times.push(part);
        }
    }
    let how = if sleeps {
        "one every"
    } else {
        "at once, each for"
    };
    let mut line = format!("{how} {:.1} ms:", pace as f64 / 1e3);
    for (name, mut times) in PARTS.into_iter().zip(times) {
        let mean = times.iter().sum::<Duration>() / times.len() as u32;
        times.sort_unstable();
        let most = times[times.len() * 9 / 10];
        let [mean, most] = [mean, most].map(|time| time.as_secs_f64() * 1e3);
        let _ = write!(line, " {name} {mean:.2}/{most:.2}");
    }
    line
}
