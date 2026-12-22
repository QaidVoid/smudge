//! Rows of shapes that move by in every frame, as a list does under a finger.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use smudge::core::App;
use smudge::core::geometry::Point;
use smudge::core::paint::PaintOp;
use smudge::core::reactive::RenderEffect;
use smudge::core::style::{Edges, Overflow};
use smudge::core::timer;
use smudge::core::tree::Dirty;
use smudge::core::widget::{PaintCx, Widget};
use smudge::core::window::{self, Activity};
use smudge::prelude::*;

const ROWS: u32 = 200;
const HEIGHT: f32 = 64.0;

/// Logical pixels per second.
const SPEED: f32 = 900.0;

/// Opens the app with the moving rows.
pub(crate) fn run(options: WindowOptions) -> Result<(), PlatformError> {
    let way = Way::new();
    let shown = way.clone();
    run_with(options, move || list(shown), move |app| way.drive(app))
}

/// Opens the app with rows that move for five seconds, rest for five and so
/// on. Nothing asks for a frame while they rest.
pub(crate) fn run_and_rest(options: WindowOptions) -> Result<(), PlatformError> {
    smudge::window::run(options, moving_and_resting)
}

fn moving_and_resting() -> impl IntoElement + 'static {
    let moves = RwSignal::new(true);
    let turns = moves.clone();
    timer::every(Duration::from_secs(5), move || {
        turns.update(|moves| *moves = !*moves);
    })
    .detach();
    let way = Way::new();
    let engine = Engine {
        way: way.clone(),
        runs: false,
    };
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .child(list(way))
        .child(
            Element::new(engine)
                .bind(
                    Runs,
                    move || moves.get(),
                    |engine, runs| {
                        engine.runs = runs;
                        engine.way.last.set(None);
                        Dirty::Paint
                    },
                )
                .absolute()
                .inset(Edges::all(px(0.0)))
                .width(px(1.0))
                .height(px(1.0)),
        )
}

/// Moves the rows from frame to frame while it runs.
struct Engine {
    way: Way,
    runs: bool,
}

/// The key of [`Engine::runs`].
struct Runs;

impl Widget for Engine {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
        if self.runs {
            self.way.go(Instant::now());
        }
    }

    fn animating(&self, _cx: &PaintCx<'_>) -> bool {
        self.runs
    }
}

/// How far the rows have moved. They stand still while the app is not active.
#[derive(Clone)]
struct Way {
    offset: RwSignal<f32>,
    /// The time of the last frame, unless the app has just returned.
    last: Rc<Cell<Option<Instant>>>,
}

impl Way {
    fn new() -> Way {
        Way {
            offset: RwSignal::new(0.0),
            last: Rc::default(),
        }
    }

    fn drive(self, app: &mut App) {
        app.set_tick(move |now| self.go(now));
    }

    fn go(&self, now: Instant) {
        let since = self.last.replace(Some(now)).unwrap_or(now);
        let step = now.duration_since(since).as_secs_f32() * SPEED;
        let around = HEIGHT * (ROWS / 2) as f32;
        self.offset
            .update(|offset| *offset = (*offset + step) % around);
    }
}

fn list(way: Way) -> impl IntoElement + 'static {
    let Way { offset, last } = way;
    RenderEffect::new(move || {
        if window::activity() != Activity::Active {
            last.set(None);
        }
    });
    panel()
        .column()
        .width(pct(100.0))
        .height(pct(100.0))
        .overflow(Overflow::Scroll)
        .scroll_offset(move || Point {
            x: 0.0,
            y: offset.get(),
        })
        .children((0..ROWS).map(row))
}

/// One row, which looks the same as the one half the list further on.
fn row(number: u32) -> Element<Panel> {
    let number = number % (ROWS / 2);
    let tint = Color::rgb(90 + (number * 37 % 150) as u8, 110, 200);
    let bar = |width: f32, height: f32, color| {
        panel()
            .width(px(width))
            .height(px(height))
            .corner_radius(height / 2.0)
            .background(color)
    };
    panel()
        .height(px(HEIGHT))
        .shrink(0.0)
        .padding(px(12.0))
        .gap(12.0)
        .row()
        .border_edges(Edges {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 1.0,
        })
        .border_color(Color::rgb(60, 66, 78))
        .child(bar(40.0, 40.0, tint))
        .child(
            panel()
                .column()
                .gap(8.0)
                .child(bar(120.0 + (number * 53 % 90) as f32, 12.0, Color::WHITE))
                .child(bar(180.0, 8.0, Color::rgb(140, 146, 158)))
                .child(bar(150.0, 8.0, Color::rgb(100, 106, 118))),
        )
        .child(
            bar(52.0, 24.0, Color::rgb(24, 28, 36))
                .border(2.0)
                .border_color(tint),
        )
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
