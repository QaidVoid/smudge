//! A sketch pad for a pen or the mouse.
//!
//! Run with `cargo run --example sketch -p smudge`, then draw. A line gets wider the
//! harder the pen presses, and the other end of the pen erases. The mouse draws lines
//! of one width, and erases while the switch is on.
//!
//! On Wayland, where a tablet needs the backend of the library itself, run it with
//! `SMUDGE_BACKEND=native cargo run --example sketch -p smudge`.

use std::rc::Rc;

use smudge::core::input::{ButtonEvent, Handled, PointerButton, PointerKind};
use smudge::core::path::{LineCap, Path, Stroke};
use smudge::core::style::Edges;
use smudge::core::widget::Widget;
use smudge::prelude::*;
use smudge::widgets::switch;

const PAPER: Color = Color::rgb(250, 248, 243);
const INK: Color = Color::rgb(35, 40, 60);
/// The width of the lines of a pointer that tells no pressure.
const WIDTH: f32 = 3.0;
/// How much wider the eraser is than a line.
const ERASER: f32 = 6.0;

/// A place on a line, with the width of the line there.
type Dot = (Point, f32);

/// What was drawn from a press to its release.
#[derive(Clone)]
struct Line {
    id: usize,
    erases: bool,
    dots: RwSignal<Vec<Dot>>,
}

fn dot(event: &ButtonEvent, erases: bool) -> Dot {
    let width = event
        .pointer
        .pressure
        .map_or(WIDTH, |pressure| 1.0 + 11.0 * pressure);
    let width = if erases { width * ERASER } else { width };
    (event.position, width)
}

/// Draws `line` with a stroke of its own from each dot to the next.
fn drawing(line: Line) -> impl IntoElement {
    let color = if line.erases { PAPER } else { INK };
    let content = canvas(move |painter| {
        line.dots.with(|dots| {
            if let [(place, width)] = dots[..] {
                painter.fill(&Path::circle(place, width / 2.0), color);
            }
            for pair in dots.windows(2) {
                let [(from, _), (to, width)] = [pair[0], pair[1]];
                let stroke = Stroke::new(width, color).with_cap(LineCap::Round);
                painter.stroke(&Path::line(from, to), stroke);
            }
        });
    });
    filling(content)
}

/// Lays `element` over the whole of what it is in.
fn filling<W: Widget>(element: Element<W>) -> Element<W> {
    element.absolute().inset(Edges::all(px(0.0)))
}

fn sketch() -> impl IntoElement {
    let lines = RwSignal::new(Vec::<Line>::new());
    let erasing = RwSignal::new(false);
    let is_empty = {
        let lines = lines.clone();
        Rc::new(move || lines.with(Vec::is_empty))
    };
    let (undone, cleared, shown) = (lines.clone(), lines.clone(), lines.clone());
    let (nothing_to_undo, nothing_to_clear) = (Rc::clone(&is_empty), is_empty);
    let (begun, erases) = (lines.clone(), erasing.clone());

    let tools = row()
        .align_items(Align::Center)
        .child(
            button("Undo")
                .on_press(move || undone.update(|lines| drop(lines.pop())))
                .disabled(move || nothing_to_undo()),
        )
        .child(
            button("Clear")
                .on_press(move || cleared.set(Vec::new()))
                .disabled(move || nothing_to_clear()),
        )
        .child(switch("Eraser", erasing));
    let paper = panel()
        .grow(1.0)
        .background(PAPER)
        .clip(true)
        .on_button_down(move |event| {
            if event.button != PointerButton::Primary {
                return Handled::No;
            }
            let erases = event.pointer.kind == PointerKind::Eraser || erases.get();
            begun.update(|lines| {
                lines.push(Line {
                    id: lines.len(),
                    erases,
                    dots: RwSignal::new(vec![dot(&event, erases)]),
                });
            });
            Handled::Yes
        })
        .on_button_move(move |event| {
            if let Some(line) = lines.with(|lines| lines.last().cloned()) {
                line.dots.update(|dots| dots.push(dot(&event, line.erases)));
            }
        })
        .child(filling(for_each(
            move || shown.get(),
            |line| line.id,
            drawing,
        )));
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .padding(px(12.0))
        .child(tools)
        .child(paper)
}

fn main() -> Result<(), PlatformError> {
    run(
        WindowAttributes::new()
            .title("Sketch")
            .size(Size::new(720.0, 520.0)),
        sketch,
    )
}

#[cfg(test)]
#[path = "sketch/sketch_tests.rs"]
mod tests;
