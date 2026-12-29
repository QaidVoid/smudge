//! The pieces that display lists name for renderers that keep them.

use std::rc::Rc;
use std::sync::Arc;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::{Element, Placement, for_each};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::paint::{
    DisplayItem, DisplayList, External, FontBlob, GlyphRun, PaintOp, PositionedGlyph,
};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Length, Overflow, px};
use smudge_core::theme::{ColorScheme, ColorToken, ColorValue, RadiusValue};
use smudge_core::tree::WidgetId;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_test::pieces::{Pieces, without_pieces};

const VIEW: f32 = 200.0;

fn config() -> AppConfig {
    AppConfig {
        viewport: Size::new(VIEW, VIEW),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

/// An app whose lists name pieces, which are checked in every frame.
struct Kept {
    app: App,
    pieces: Pieces,
}

impl Kept {
    fn new(build: impl FnOnce() -> Element<Panel>) -> Kept {
        let mut app = App::new(config(), build);
        app.mark_pieces();
        Kept {
            app,
            pieces: Pieces::default(),
        }
    }

    fn frame(&mut self) -> Vec<(WidgetId, u64)> {
        self.pieces.check(self.app.frame().list)
    }

    /// Runs a frame that draws `next` time something else in a corner, so that
    /// there is a new list.
    fn beside(&mut self, beside: &RwSignal<f32>) -> Vec<(WidgetId, u64)> {
        beside.update(|width| *width += 1.0);
        self.frame()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    key: u32,
    height: f32,
    shade: u8,
    opacity: f32,
    radius: f32,
    hidden: bool,
    picture: usize,
}

impl Row {
    fn new(key: u32) -> Row {
        Row {
            key,
            height: 12.0,
            shade: 0,
            opacity: 1.0,
            radius: 0.0,
            hidden: false,
            picture: 0,
        }
    }
}

#[derive(Clone)]
struct Knobs {
    rows: RwSignal<Vec<Row>>,
    offset: RwSignal<f32>,
    pin: RwSignal<Option<(usize, f32)>>,
    beside: RwSignal<f32>,
    open: RwSignal<bool>,
    tint: RwSignal<u8>,
    size: RwSignal<f32>,
    ink: RwSignal<u8>,
}

impl Knobs {
    fn new(rows: u32) -> Knobs {
        Knobs {
            rows: RwSignal::new((0..rows).map(Row::new).collect()),
            offset: RwSignal::new(0.0),
            pin: RwSignal::new(None),
            beside: RwSignal::new(1.0),
            open: RwSignal::new(false),
            tint: RwSignal::new(0),
            size: RwSignal::new(14.0),
            ink: RwSignal::new(0),
        }
    }
}

fn gray(shade: u8) -> ColorValue {
    Color::rgb(shade, shade, shade).into()
}

/// Draws a glyph in the text style that it inherits, and an image.
struct Writing(Image);

impl Widget for Writing {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let text = cx.text();
        let run = GlyphRun {
            font: FontBlob {
                id: 1,
                data: Arc::new(Vec::new()),
                index: 0,
            },
            size: text.size,
            glyphs: vec![PositionedGlyph {
                id: 7,
                x: 0.0,
                y: cx.rect.height(),
            }],
            embolden: 0.0,
            skew: 0.0,
            coords: Vec::new(),
            ink_bounds: Rect::new(0.0, 0.0, cx.rect.width(), cx.rect.height()),
        };
        out.push(PaintOp::Glyphs {
            origin: cx.rect.origin(),
            brush: text.color.into(),
            run: Arc::new(run),
        });
        out.push(PaintOp::Image {
            rect: cx.rect,
            radius: Corners::ZERO,
            image: self.0.clone(),
            tint: None,
        });
    }
}

/// The images that the rows change between.
fn images() -> [Image; 2] {
    [10, 200]
        .map(|level| Image::from_premultiplied_rgba(1, 1, vec![level; 4]).expect("a whole image"))
}

/// A row with a clipped child inside, and one that draws what its text style
/// and the `picture` of the row say.
fn row(row: Row, rows: &RwSignal<Vec<Row>>, pictures: [Image; 2]) -> Element<Panel> {
    let read = |get: fn(&Row) -> f32| {
        let rows = rows.clone();
        move || {
            let rows = rows.get();
            rows.iter()
                .find(|other| other.key == row.key)
                .map_or(0.0, get)
        }
    };
    let (height, shade) = (read(|row| row.height), read(|row| f32::from(row.shade)));
    let (opacity, radius) = (read(|row| row.opacity), read(|row| row.radius));
    let hidden = read(|row| f32::from(u8::from(row.hidden)));
    let picture = read(|row| row.picture as f32);
    panel()
        .height(move || px(height()))
        .hidden(move || hidden() > 0.0)
        .background(ColorToken::SURFACE)
        .hover(|patch| patch.background(gray(170)))
        .focusable()
        .focused(|patch| patch.border(1.0).border_color(gray(20)))
        .opacity(opacity)
        .overflow(Overflow::Clip)
        .corner_radius(move || RadiusValue::from(radius()))
        .child(
            panel()
                .height(px(30.0))
                .width(px(20.0))
                .background(move || gray(shade() as u8)),
        )
        .child(
            for_each(
                move || vec![picture() as usize],
                |picture| *picture,
                move |picture| {
                    Element::new(Writing(pictures[picture].clone()))
                        .width(px(9.0))
                        .height(px(9.0))
                },
            )
            .row(),
        )
}

/// A scrolled column of rows between two boxes, one of which changes with
/// `beside`, and a box in an overlay that changes with `tint`. With
/// [`Overflow::Clip`] the rows can be one piece together until they move.
fn page(knobs: &Knobs, overflow: Overflow, pictures: [Image; 2]) -> Element<Panel> {
    let (keys, rows) = (knobs.rows.clone(), knobs.rows.clone());
    let (offset, pin) = (knobs.offset.clone(), knobs.pin.clone());
    let (beside, tint) = (knobs.beside.clone(), knobs.tint.clone());
    let (size, ink) = (knobs.size.clone(), knobs.ink.clone());
    panel()
        .column()
        .font_size(move || px(size.get()))
        .text_color(move || gray(ink.get()))
        .child(panel().height(px(10.0)).background(gray(90)).overlay(
            knobs.open.clone(),
            Placement::Below,
            move || {
                let tint = tint.clone();
                panel()
                    .width(px(30.0))
                    .height(px(30.0))
                    .background(move || gray(tint.get()))
            },
        ))
        .child(
            panel()
                .height(px(120.0))
                .overflow(overflow)
                .scroll_offset(move || Point {
                    x: 0.0,
                    y: offset.get(),
                })
                .child(
                    panel()
                        .column()
                        .height(px(150.0))
                        .shrink(0.0)
                        .pin_child(move || pin.get())
                        .child(
                            for_each(
                                move || keys.get(),
                                |row| row.key,
                                move |of| row(of, &rows, pictures.clone()),
                            )
                            .column(),
                        ),
                ),
        )
        .child(
            panel()
                .height(px(5.0))
                .width(move || Length::px(beside.get()))
                .background(gray(10)),
        )
}

fn is_plain(list: &DisplayList) -> bool {
    let piece = |item: &DisplayItem| matches!(item, DisplayItem::Piece { .. });
    !list.items().iter().any(piece)
}

#[test]
fn lists_name_no_pieces_unless_they_are_asked_to() {
    let knobs = Knobs::new(4);
    let built = knobs.clone();
    let mut app = App::new(config(), move || page(&built, Overflow::Scroll, images()));
    assert!(is_plain(app.frame().list));
    knobs.beside.set(9.0);
    assert!(is_plain(app.frame().list));
}

#[test]
fn what_stands_still_beside_a_change_is_a_piece() {
    let knobs = Knobs::new(4);
    let built = knobs.clone();
    let mut kept = Kept::new(move || page(&built, Overflow::Scroll, images()));
    assert_eq!(kept.frame(), [], "nothing was drawn before");

    let first = kept.beside(&knobs.beside);
    assert!(!first.is_empty());
    assert_eq!(kept.beside(&knobs.beside), first);
}

#[test]
fn rows_stay_the_same_pieces_while_they_scroll() {
    let knobs = Knobs::new(40);
    let built = knobs.clone();
    let mut kept = Kept::new(move || page(&built, Overflow::Scroll, images()));
    kept.frame();
    knobs.offset.set(1.0);
    let first = kept.beside(&knobs.beside);
    assert!(first.len() > 9, "every row in view is one");
    knobs.offset.set(2.0);
    let second = kept.beside(&knobs.beside);
    assert!(first.iter().all(|row| second.contains(row)));
    let rest = kept.beside(&knobs.beside);
    assert!(second.iter().all(|row| rest.contains(row)), "and at rest");
}

#[test]
fn a_row_that_did_not_paint_yet_is_no_piece() {
    let knobs = Knobs::new(40);
    let built = knobs.clone();
    let mut kept = Kept::new(move || page(&built, Overflow::Scroll, images()));
    kept.frame();
    let rest = kept.beside(&knobs.beside);
    knobs.offset.set(12.0);
    kept.beside(&knobs.beside);
    let moved = kept.beside(&knobs.beside);
    let new = moved.iter().filter(|piece| !rest.contains(piece));
    assert_eq!(new.count(), 1, "the row that came into view");
}

#[test]
fn a_changed_row_leaves_the_pieces_for_one_list_and_the_others_stay() {
    let knobs = Knobs::new(40);
    let built = knobs.clone();
    let mut kept = Kept::new(move || page(&built, Overflow::Scroll, images()));
    kept.frame();
    let before = kept.beside(&knobs.beside);

    knobs.rows.update(|rows| rows[3].shade = 50);
    let during = kept.beside(&knobs.beside);
    let gone: Vec<_> = before.iter().filter(|old| !during.contains(old)).collect();
    assert_eq!(gone.len(), 1);
    let stayed = during.iter().filter(|piece| before.contains(piece));
    assert_eq!(stayed.count(), before.len() - 1);

    let after = kept.beside(&knobs.beside);
    let new: Vec<_> = after.iter().filter(|new| !before.contains(new)).collect();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].0, gone[0].0, "it is the same row");
    assert_ne!(new[0].1, gone[0].1, "it draws something else");
}

#[test]
fn an_overlay_leaves_the_page_below_as_it_is() {
    let knobs = Knobs::new(4);
    let built = knobs.clone();
    let mut kept = Kept::new(move || page(&built, Overflow::Scroll, images()));
    knobs.open.set(true);
    kept.frame();
    let before = kept.beside(&knobs.beside);
    let first = before[0];

    knobs.tint.set(77);
    assert_eq!(kept.frame()[0], first, "the host of the overlay stays");
}

/// Draws external content over a box.
struct Video;

impl Widget for Video {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
        let id = cx.register_external(Rc::new(External::new(1, 0, None, None)));
        out.push(PaintOp::External {
            rect: cx.content,
            radius: Corners::ZERO,
            id,
        });
    }
}

#[test]
fn external_content_splits_a_piece_around_it() {
    let beside = RwSignal::new(1.0);
    let width = beside.clone();
    let bar = || panel().height(px(10.0)).background(gray(30));
    let mut kept = Kept::new(move || {
        panel()
            .column()
            .child(
                panel()
                    .column()
                    .child(bar())
                    .child(Element::new(Video).height(px(20.0)))
                    .child(bar()),
            )
            .child(bar().width(move || Length::px(width.get())))
    });
    kept.frame();
    assert_eq!(kept.beside(&beside).len(), 2, "one piece on each side");
}

#[derive(Clone, Debug)]
enum Change {
    Offset(f32),
    Pin(Option<(usize, f32)>),
    Beside(f32),
    Open(bool),
    Tint(u8),
    Rotate(usize),
    Insert(usize, u32),
    Remove(usize),
    Height(usize, f32),
    Shade(usize, u8),
    Opacity(usize, f32),
    Radius(usize, f32),
    Hidden(usize, bool),
    Picture(usize, usize),
    Size(f32),
    Ink(u8),
    Dark(bool),
    Point(f32),
    Tab,
}

fn change() -> impl Strategy<Value = Change> {
    use Change::*;
    let row = 0usize..12;
    prop_oneof![
        4 => prop::sample::select(vec![0.0f32, 3.0, 10.5, 60.0]).prop_map(Offset),
        2 => proptest::option::of((0usize..2, -20.0f32..20.0)).prop_map(Pin),
        2 => (1.0f32..60.0).prop_map(Beside),
        1 => any::<bool>().prop_map(Open),
        1 => any::<u8>().prop_map(Tint),
        1 => row.clone().prop_map(Rotate),
        2 => (row.clone(), 100u32..200).prop_map(|(at, key)| Insert(at, key)),
        2 => row.clone().prop_map(Remove),
        2 => (row.clone(), 5.0f32..30.0).prop_map(|(at, to)| Height(at, to)),
        2 => (row.clone(), any::<u8>()).prop_map(|(at, to)| Shade(at, to)),
        2 => (row.clone(), prop::sample::select(vec![0.0f32, 0.5, 1.0])).prop_map(|(at, to)| Opacity(at, to)),
        2 => (row.clone(), prop::sample::select(vec![0.0f32, 4.0])).prop_map(|(at, to)| Radius(at, to)),
        2 => (row.clone(), any::<bool>()).prop_map(|(at, to)| Hidden(at, to)),
        2 => (row, 0usize..2).prop_map(|(at, to)| Picture(at, to)),
        1 => (8.0f32..30.0).prop_map(Size),
        1 => any::<u8>().prop_map(Ink),
        1 => any::<bool>().prop_map(Dark),
        2 => (0.0f32..VIEW).prop_map(Point),
        1 => Just(Tab),
    ]
}

fn apply(app: &mut App, knobs: &Knobs, change: &Change) {
    let edit = |at: usize, edit: &dyn Fn(&mut Row)| {
        knobs.rows.update(|rows| {
            let count = rows.len().max(1);
            if let Some(row) = rows.get_mut(at % count) {
                edit(row);
            }
        });
    };
    match *change {
        Change::Offset(to) => knobs.offset.set(to),
        Change::Pin(to) => knobs.pin.set(to),
        Change::Beside(to) => knobs.beside.set(to),
        Change::Open(to) => knobs.open.set(to),
        Change::Tint(to) => knobs.tint.set(to),
        Change::Rotate(by) => knobs.rows.update(|rows| {
            let count = rows.len().max(1);
            rows.rotate_left(by % count);
        }),
        Change::Insert(at, key) => knobs.rows.update(|rows| {
            if rows.iter().all(|row| row.key != key) {
                rows.insert(at % (rows.len() + 1), Row::new(key));
            }
        }),
        Change::Remove(at) => knobs.rows.update(|rows| {
            if !rows.is_empty() {
                rows.remove(at % rows.len());
            }
        }),
        Change::Height(at, to) => edit(at, &|row| row.height = to),
        Change::Shade(at, to) => edit(at, &|row| row.shade = to),
        Change::Opacity(at, to) => edit(at, &|row| row.opacity = to),
        Change::Radius(at, to) => edit(at, &|row| row.radius = to),
        Change::Hidden(at, to) => edit(at, &|row| row.hidden = to),
        Change::Picture(at, to) => edit(at, &|row| row.picture = to),
        Change::Size(to) => knobs.size.set(to),
        Change::Ink(to) => knobs.ink.set(to),
        Change::Dark(dark) => {
            let schemes = [ColorScheme::Light, ColorScheme::Dark];
            app.set_color_scheme(Some(schemes[usize::from(dark)]));
        }
        Change::Point(y) => app.handle_event(InputEvent::pointer_moved(Point { x: 50.0, y })),
        Change::Tab => {
            for pressed in [true, false] {
                app.handle_event(InputEvent::Key(KeyEvent {
                    key: Key::Tab,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::default(),
                    text: None,
                }));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    /// A piece that comes again draws the same, whatever changed since, and the
    /// list around the pieces has all that the list of an app without them has,
    /// which leaves out what lies outside its clip.
    #[test]
    fn pieces_change_nothing(overflow in prop::sample::select(vec![Overflow::Clip, Overflow::Scroll]), steps in prop::collection::vec(prop::collection::vec(change(), 0..3), 1..24)) {
        let (knobs, plain) = (Knobs::new(4), Knobs::new(4));
        let (built, other) = (knobs.clone(), plain.clone());
        let pictures = images();
        let shared = pictures.clone();
        let mut kept = Kept::new(move || page(&built, overflow, shared));
        let mut app = App::new(config(), move || page(&other, overflow, pictures));
        for step in &steps {
            for change in step {
                apply(&mut kept.app, &knobs, change);
                apply(&mut app, &plain, change);
            }
            let list = kept.app.frame().list;
            kept.pieces.check(list);
            let whole = without_pieces(list);
            let mut items = whole.items().iter();
            for item in app.frame().list.items() {
                prop_assert!(items.any(|other| other == item), "{:?} is new", item);
            }
        }
    }
}
