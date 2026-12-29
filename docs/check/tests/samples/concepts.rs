//! Mirrors docs/guide/concepts.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use smudge::prelude::*;

#[test]
fn built_once() {
    let name = RwSignal::new(String::from("Ada"));
    let typed = name.clone();
    let shown = name.clone();

    let greeting = column()
        .child(text_input(typed).accessible_label("Name"))
        .child(label(move || format!("Hello, {}!", shown.get())));
}

#[test]
fn state_struct() {
    #[derive(Clone)]
    struct Draft {
        title: RwSignal<String>,
        body: RwSignal<String>,
    }

    impl Draft {
        fn clear(&self) {
            self.title.update(String::clear);
            self.body.update(String::clear);
        }
    }

    let draft = Draft {
        title: RwSignal::new(String::new()),
        body: RwSignal::new(String::new()),
    };
    let wipe = draft.clone();

    let editor = column()
        .child(text_input(draft.title.clone()).accessible_label("Title"))
        .child(text_area(draft.body.clone()).accessible_label("Body"))
        .child(button("Discard").on_press(move || wipe.clear()));
}

#[test]
fn write_is_the_request() {
    let degrees = RwSignal::new(18.0_f32);
    let shown = degrees.clone();

    let readout = label(move || format!("{:.1} °C", shown.get()));

    degrees.set(21.5);
}

#[test]
fn canvas_swatch() {
    let picked = RwSignal::new(false);
    let shown = picked.clone();

    let swatch = canvas(move |painter| {
        let size = painter.size();
        let color = if shown.get() {
            Color::rgb(80, 150, 255)
        } else {
            Color::rgb(60, 64, 72)
        };
        painter.fill_rect(
            Rect::new(4.0, 4.0, size.width - 4.0, size.height - 4.0),
            Corners::all(8.0),
            color,
        );
    })
    .width(px(48.0))
    .height(px(48.0));
}

#[test]
fn custom_widget() {
    use smudge::core::paint::PaintOp;
    use smudge::core::widget::{PaintCx, Widget};

    struct Swatch {
        color: Color,
    }

    impl Widget for Swatch {
        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            out.push(PaintOp::FillRect {
                rect: cx.rect,
                radius: Corners::ZERO,
                brush: self.color.into(),
            });
        }
    }

    let swatch = Element::new(Swatch { color: Color::rgb(80, 150, 255) })
        .size(Size::new(48.0, 48.0));
}

#[test]
fn bound_scroll_offset() {
    let position = RwSignal::new(0.0_f32);
    let to_top = position.clone();

    let reader = scroll(
        column().children((0..200).map(|line| label(format!("line {line}")))),
    )
    .offset(position.clone())
    .height(px(320.0));
    let back = button("Back to top").on_press(move || to_top.set(0.0));
}

#[test]
fn rows_by_key() {
    #[derive(Clone)]
    struct Note { id: u32, title: String }

    let notes = RwSignal::new(vec![
        Note { id: 1, title: String::from("Read the guide") },
        Note { id: 2, title: String::from("Try the tour") },
    ]);
    let listed = notes.clone();

    let rows = for_each(
        move || listed.get(),
        |note| note.id,
        |note| label(note.title).padding(px(6.0)),
    );
    let notebook = column().child(rows.direction(Direction::Column));
}

#[test]
fn containers() {
    let side = scroll(
        column().children((0..64).map(|row| label(format!("Row {row}")))),
    )
    .height(px(200.0));

    let form = grid([Track::Px(110.0), Track::Fr(1.0)])
        .gap(Size::new(12.0, 8.0))
        .child(label("Host"))
        .child(text_input(RwSignal::new(String::new())));

    let pane = row().child(side).child(form);
}

#[test]
fn popup() {
    use smudge::core::element::Placement;

    let open = RwSignal::new(false);
    let toggle = open.clone();

    let more = button("More")
        .on_press(move || toggle.update(|open| *open = !*open))
        .overlay(open, Placement::Below, || {
            column()
                .padding(px(8.0))
                .background(ColorToken::SURFACE)
                .border(1.0)
                .border_color(ColorToken::BORDER)
                .child(label("Rename"))
                .child(label("Delete"))
        });
}

#[test]
fn dialog() {
    let open = RwSignal::new(false);
    let ask = open.clone();
    let close = open.clone();

    let delete = column()
        .child(button("Delete").on_press(move || ask.set(true)))
        .child(modal(open, move || {
            let close = close.clone();
            column()
                .padding(px(16.0))
                .background(ColorToken::SURFACE)
                .accessible_label("Delete the note?")
                .child(label("Delete the note?"))
                .child(button("Keep it").on_press(move || close.set(false)))
        }));
}

#[test]
fn one_window() {
    fn main() -> Result<(), PlatformError> {
        let draft = RwSignal::new(String::new());
        run_with(
            WindowOptions::new("Notes", Size::new(640.0, 480.0)),
            move || text_area(draft).placeholder("Write something"),
            |app| app.set_color_scheme(Some(ColorScheme::Dark)),
        )
    }
}

#[test]
fn widget_focus_stops() {
    use smudge::core::geometry::{Corners, Rect};
    use smudge::core::input::{Handled, Key, KeyEvent};
    use smudge::core::paint::PaintOp;
    use smudge::core::theme::ColorToken;
    use smudge::core::widget::{PaintCx, Widget};

    struct Pair {
        chosen: usize,
    }

    impl Widget for Pair {
        fn focus_stops(&self) -> usize {
            2
        }

        fn stop_rect(&self, index: usize) -> Option<Rect> {
            (index < 2).then(|| {
                let left = 24.0 * index as f32;
                Rect::new(left, 0.0, left + 24.0, 24.0)
            })
        }

        fn key_at_stop(&mut self, index: usize, event: &KeyEvent) -> Handled {
            if event.pressed && !event.repeat && event.key == Key::Enter {
                self.chosen = index;
                Handled::Yes
            } else {
                Handled::No
            }
        }

        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            if let Some(rect) = cx.focused_stop().and_then(|index| self.stop_rect(index)) {
                out.push(PaintOp::StrokeRect {
                    rect: rect.translated(cx.content.origin()),
                    radius: Corners::ZERO,
                    width: 1.5,
                    brush: cx.theme.color(ColorToken::FOCUS_RING).into(),
                });
            }
        }
    }
}
