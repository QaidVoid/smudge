//! The size that the content of a surface asks for, through the public API.

use std::cell::Cell;
use std::rc::Rc;

use proptest::prelude::{ProptestConfig, prop_assert, proptest};
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{InputEvent, Pointer};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::{Direction, Edges, Overflow, em, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::text::TextScale;
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Widget, panel};

const WINDOW: Size = Size::new(200.0, 100.0);
const ROOM: Size = Size::new(500.0, 400.0);

fn app<W: Widget>(build: impl FnOnce() -> Element<W>) -> App {
    let config = AppConfig {
        viewport: WINDOW,
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    App::new(config, build)
}

/// A line of words that wraps, 10 high for each line it takes.
struct Words {
    length: f32,
    /// How often it was measured, and the width of its lines since the last
    /// time.
    asked: Asked,
}

type Asked = Rc<Cell<(usize, f32)>>;

impl Widget for Words {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let offered = input.known_width.unwrap_or(match input.available_width {
            AvailableSpace::Definite(width) => width,
            AvailableSpace::MinContent => 0.0,
            AvailableSpace::MaxContent => f32::INFINITY,
        });
        let width = self.length.min(offered.max(10.0));
        self.asked.set((self.asked.get().0 + 1, width));
        Some(Size::new(width, (self.length / width).ceil() * 10.0))
    }

    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

/// A root that notes the size it is laid out at.
struct Root(Rc<Cell<Size>>);

impl Widget for Root {
    fn laid_out(&mut self, rect: Rect, _: Rect) {
        self.0.set(Size::new(rect.width(), rect.height()));
    }

    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

fn words(length: f32, asked: &Asked) -> Element<Words> {
    let asked = Rc::clone(asked);
    Element::new(Words { length, asked })
}

#[test]
fn the_content_asks_for_its_own_size_and_not_that_of_the_window() {
    let shown = Rc::new(Cell::new(Size::default()));
    let seen = Rc::clone(&shown);
    let mut app = app(move || {
        Element::new(Root(seen))
            .margin(px(4.0))
            .padding(px(6.0))
            .child(panel().size(Size::new(120.0, 30.0)))
    });
    let wanted = Size::new(140.0, 50.0);
    assert_eq!(app.wanted_size(ROOM), wanted, "before the first frame");
    app.frame();
    let laid_out = shown.get();
    assert_eq!(app.wanted_size(ROOM), wanted, "after a frame");
    app.frame();
    assert_eq!(shown.get(), laid_out);
}

#[test]
fn the_size_set_on_the_root_counts() {
    let width = RwSignal::new(90.0);
    let bound = width.clone();
    let shown = Rc::new(Cell::new(Size::default()));
    let seen = Rc::clone(&shown);
    let mut app = app(move || {
        Element::new(Root(seen))
            .width(move || px(bound.get()))
            .height(px(40.0))
    });
    assert_eq!(app.wanted_size(ROOM), Size::new(90.0, 40.0));
    app.frame();
    assert_eq!(shown.get(), WINDOW);
    width.set(70.0);
    assert_eq!(app.wanted_size(ROOM), Size::new(70.0, 40.0));
}

#[test]
fn content_wider_than_the_room_wraps_and_stays_inside() {
    let asked = Asked::default();
    let count = Rc::clone(&asked);
    let mut app = app(move || panel().margin(px(5.0)).child(words(300.0, &count)));
    assert_eq!(app.wanted_size(ROOM), Size::new(310.0, 20.0));
    assert_eq!(
        app.wanted_size(Size::new(110.0, 400.0)),
        Size::new(110.0, 40.0)
    );
    assert_eq!(
        app.wanted_size(Size::new(110.0, 25.0)),
        Size::new(110.0, 25.0)
    );
    app.frame();
    assert_eq!(app.wanted_size(ROOM), Size::new(310.0, 20.0));
}

#[test]
fn the_same_question_costs_no_layout_until_the_content_changes() {
    let asked = Asked::default();
    let count = Rc::clone(&asked);
    let color = RwSignal::new(Color::WHITE);
    let height = RwSignal::new(20.0);
    let (shade, tall) = (color.clone(), height.clone());
    let mut app = app(move || {
        panel()
            .column()
            .background(move || shade.get().into())
            .child(words(80.0, &count))
            .child(panel().height(move || px(tall.get())))
    });
    app.wanted_size(ROOM);
    app.frame();
    let before = app.wanted_size(ROOM);
    let measured = asked.get();
    assert_eq!(app.wanted_size(ROOM), before);
    color.set(Color::BLACK);
    assert_eq!(app.wanted_size(ROOM), before);
    assert_eq!(asked.get(), measured);
    assert!(!app.take_wanted_change());

    height.set(40.0);
    app.frame();
    assert!(app.take_wanted_change());
    assert!(!app.take_wanted_change(), "it says so once");
    assert_eq!(
        app.wanted_size(ROOM),
        Size::new(before.width, before.height + 20.0)
    );
}

#[test]
fn a_window_of_another_size_changes_nothing_about_the_answer() {
    let mut app = app(|| panel().size(Size::new(60.0, 30.0)));
    app.wanted_size(ROOM);
    app.frame();
    app.set_viewport(Size::new(60.0, 30.0), 1.0);
    app.frame();
    assert!(!app.take_wanted_change());
}

#[test]
fn a_fraction_of_a_pixel_gets_a_whole_one() {
    let asked = Asked::default();
    let mut app = app(move || panel().child(words(36.3, &asked)));
    assert_eq!(app.wanted_size(ROOM), Size::new(37.0, 10.0));
}

#[test]
fn a_question_leaves_the_frame_of_the_window_as_it_is() {
    let asked = Asked::default();
    let count = Rc::clone(&asked);
    let mut app = app(move || panel().background(Color::BLACK).child(words(300.0, &count)));
    app.frame();
    assert!(app.frame().damage.is_empty());
    assert_eq!(asked.get().1, WINDOW.width);
    app.wanted_size(ROOM);
    assert!(app.frame().damage.is_empty());
    assert_eq!(asked.get().1, WINDOW.width, "the lines fit the window");
}

#[test]
fn a_scroll_after_the_question_moves_what_the_window_shows() {
    let shown = Rc::new(Cell::new(Size::default()));
    let seen = Rc::clone(&shown);
    let offset = RwSignal::new(Point::default());
    let scrolled = offset.clone();
    let mut app = app(move || {
        let filling = Element::new(Root(seen)).grow(1.0).height(px(300.0));
        panel().scroll_offset(move || scrolled.get()).child(filling)
    });
    app.frame();
    let laid_out = shown.get();
    assert_eq!(laid_out.width, WINDOW.width);
    app.wanted_size(ROOM);
    offset.set(Point { x: 0.0, y: 40.0 });
    app.frame();
    assert_eq!(shown.get(), laid_out);
    let mut boxes = Vec::new();
    app.visit_nodes(|_, _, rect| boxes.push(rect));
    assert_eq!(boxes[1], Rect::new(0.0, -40.0, WINDOW.width, 260.0));
}

#[test]
fn every_change_between_two_questions_counts() {
    let height = RwSignal::new(20.0);
    let tall = height.clone();
    let mut app = app(move || panel().child(panel().height(move || px(tall.get()))));
    for wanted in [20.0, 40.0, 60.0] {
        height.set(wanted);
        assert_eq!(app.wanted_size(ROOM).height, wanted);
    }
}

/// Paints a box as high as the space it was offered last.
struct Offered;

impl Widget for Offered {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let height = match input.available_height {
            AvailableSpace::Definite(height) => input.known_height.unwrap_or(height),
            _ => input.known_height.unwrap_or(20.0),
        };
        PAINTED.set(height);
        Some(Size::new(input.known_width.unwrap_or(40.0), height))
    }

    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

thread_local! {
    static PAINTED: Cell<f32> = const { Cell::new(0.0) };
}

#[test]
fn a_question_leaves_a_widget_as_the_window_measured_it() {
    let mut app = app(|| Element::new(Offered));
    app.frame();
    assert_eq!(PAINTED.get(), WINDOW.height);
    app.wanted_size(ROOM);
    assert_eq!(PAINTED.get(), WINDOW.height);
}

#[test]
fn a_question_before_a_change_is_laid_out_leaves_no_answer_of_its_own() {
    let mut app = app(|| Element::new(Offered));
    app.wanted_size(ROOM);
    app.frame();
    assert_eq!(PAINTED.get(), WINDOW.height);
    app.set_viewport(WINDOW, 2.0);
    app.wanted_size(ROOM);
    app.frame();
    assert_eq!(PAINTED.get(), WINDOW.height);
    app.set_viewport(Size::new(40.0, 20.0), 2.0);
    app.frame();
    assert_eq!(PAINTED.get(), 20.0);
}

#[test]
fn a_root_with_a_share_of_the_window_fills_it_after_a_resize_and_a_new_scale() {
    let shown = Rc::new(Cell::new(Size::default()));
    let seen = Rc::clone(&shown);
    let mut app = app(move || {
        panel()
            .width(pct(50.0))
            .height(pct(25.0))
            .child(Element::new(Root(seen)).width(pct(50.0)).height(pct(50.0)))
    });
    let root = |app: &App| {
        let mut boxes = Vec::new();
        app.visit_nodes(|_, _, rect| boxes.push(rect));
        boxes[0]
    };
    let sizes = [(200.0, 100.0, 1.0), (320.0, 60.0, 1.0), (320.0, 60.0, 2.0)];
    for (width, height, scale) in sizes {
        app.set_viewport(Size::new(width, height), scale);
        app.frame();
        assert_eq!(root(&app), Rect::new(0.0, 0.0, width, height));
        assert_eq!(shown.get(), Size::new(width / 2.0, height / 2.0));
        app.wanted_size(ROOM);
        app.frame();
        assert_eq!(root(&app), Rect::new(0.0, 0.0, width, height));
    }
}

#[test]
fn larger_text_of_the_system_makes_the_content_ask_for_more() {
    let mut app = app(|| panel().child(panel().width(em(10.0)).height(em(1.0)).font_size(20.0)));
    app.frame();
    assert_eq!(app.wanted_size(ROOM), Size::new(200.0, 20.0));
    app.set_text_scale(TextScale::sampled(
        TextScale::SAMPLED.map(|size| size * 1.5),
    ));
    assert_eq!(app.wanted_size(ROOM), Size::new(300.0, 30.0));
}

#[test]
fn what_the_system_covers_counts_beside_a_padding_in_pixels_and_one_in_shares() {
    let clear = || panel().safe_area_padding().child(panel().height(px(20.0)));
    let mut app = app(move || {
        panel()
            .padding(px(2.0))
            .safe_area_padding()
            .child(panel().width(px(100.0)).child(clear().padding(pct(10.0))))
    });
    app.frame();
    assert_eq!(app.wanted_size(ROOM), Size::new(104.0, 44.0));

    let bars = Edges {
        top: 5.0,
        right: 0.0,
        bottom: 3.0,
        left: 1.0,
    };
    app.set_insets(bars, 7.0);
    assert_eq!(app.wanted_size(ROOM), Size::new(105.0, 74.0));
    app.frame();
    assert_eq!(app.wanted_size(ROOM), Size::new(105.0, 74.0));

    app.set_insets(Edges::all(0.0), 0.0);
    assert_eq!(app.wanted_size(ROOM), Size::new(104.0, 44.0));
}

/// The boxes of the root and of every node below it.
fn boxes(app: &App) -> Vec<Rect> {
    let mut boxes = Vec::new();
    app.visit_nodes(|_, _, rect| boxes.push(rect));
    boxes
}

#[test]
fn the_style_of_a_disabled_root_counts_for_its_content_and_not_for_the_window() {
    let disabled = RwSignal::new(false);
    let off = disabled.clone();
    let mut app = app(move || {
        panel()
            .height(px(30.0))
            .disabled(move || off.get())
            .disabled_style(|patch| patch.width(px(80.0)))
            .child(panel().width(px(50.0)))
    });
    app.frame();
    assert_eq!(boxes(&app)[0], Rect::new(0.0, 0.0, 200.0, 100.0));
    assert_eq!(app.wanted_size(ROOM), Size::new(50.0, 30.0));

    disabled.set(true);
    assert!(app.take_wanted_change());
    app.frame();
    for width in [200.0, 300.0] {
        app.set_viewport(Size::new(width, 100.0), 1.0);
        app.frame();
        assert_eq!(boxes(&app)[0], Rect::new(0.0, 0.0, width, 100.0));
        assert_eq!(app.wanted_size(ROOM), Size::new(80.0, 30.0));
        app.frame();
        assert_eq!(boxes(&app)[0], Rect::new(0.0, 0.0, width, 100.0));
    }

    disabled.set(false);
    assert_eq!(app.wanted_size(ROOM), Size::new(50.0, 30.0));
    app.frame();
    assert_eq!(boxes(&app)[0], Rect::new(0.0, 0.0, 300.0, 100.0));
}

#[test]
fn a_size_of_the_root_that_equals_the_window_and_one_from_a_stylesheet_count() {
    let width = RwSignal::new(90.0);
    let bound = width.clone();
    let mut app = app(move || {
        panel()
            .class("menu")
            .width(move || px(bound.get()))
            .child(panel().height(px(10.0)))
    });
    app.frame();
    assert_eq!(app.wanted_size(ROOM), Size::new(90.0, 10.0));
    width.set(WINDOW.width);
    assert!(app.take_wanted_change());
    assert_eq!(app.wanted_size(ROOM), Size::new(WINDOW.width, 10.0));

    app.add_stylesheet(Stylesheet::parse(
        "menu.css",
        ".menu { height: 70px; } .menu:hover { height: 90px; }",
    ));
    app.frame();
    assert_eq!(boxes(&app)[0], Rect::new(0.0, 0.0, 200.0, 100.0));
    assert_eq!(app.wanted_size(ROOM), Size::new(WINDOW.width, 70.0));
    app.handle_event(InputEvent::PointerMoved {
        position: Point { x: 5.0, y: 5.0 },
        pointer: Pointer::MOUSE,
    });
    assert!(app.take_wanted_change());
    assert_eq!(app.wanted_size(ROOM), Size::new(WINDOW.width, 90.0));
    app.frame();
    assert_eq!(boxes(&app)[0], Rect::new(0.0, 0.0, 200.0, 100.0));
}

#[test]
fn a_padding_that_is_a_share_of_the_window_widens_it() {
    let mut app = app(|| {
        panel()
            .padding(pct(10.0))
            .safe_area_padding()
            .child(panel().width(px(80.0)).height(px(20.0)).shrink(0.0))
    });
    assert_eq!(app.wanted_size(ROOM), Size::new(100.0, 40.0));
    app.set_insets(
        Edges {
            top: 5.0,
            ..Edges::all(0.0)
        },
        0.0,
    );
    assert_eq!(app.wanted_size(ROOM), Size::new(100.0, 45.0));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_window_of_the_wanted_size_holds_the_content_exactly(
        length in 12.0f32..300.0,
        [top, side, bottom] in [0.0f32..12.0, 0.0f32..30.0, 0.0f32..12.0],
        fixed in 0.0f32..9.0,
        [bars, keyboard] in [0.0f32..14.0, 0.0f32..40.0],
        text in 0.8f32..2.0,
        limit in 0usize..4,
        room in 60.0f32..500.0,
    ) {
        let content = Rc::new(Cell::new(Rect::default()));
        let (seen, asked) = (Rc::clone(&content), Asked::default());
        let mut app = app(move || {
            let root = Element::new(Inside(seen))
                .direction(Direction::Column)
                .font_size(10.0)
                .class("menu")
                .safe_area_padding()
                .child(words(length, &asked).shrink(0.0))
                .child(panel().width(em(3.0)).height(em(1.0)).shrink(0.0));
            match limit {
                0 => root.min_width(px(90.0)),
                1 => root.max_width(px(140.0)),
                _ => root,
            }
        });
        let bars = Edges { top: bars, left: bars / 2.0, ..Edges::all(0.0) };
        app.set_text_scale(TextScale::sampled(TextScale::SAMPLED.map(|size| size * text)));
        app.set_insets(bars, keyboard);
        app.add_stylesheet(Stylesheet::parse(
            "menu.css",
            &format!(".menu {{ padding: {top}% {side}% {bottom}% {fixed}px; }}"),
        ));
        let wanted = app.wanted_size(Size::new(room, 4000.0));
        app.set_viewport(wanted, 1.0);
        app.frame();

        let below = boxes(&app)[1..]
            .iter()
            .copied()
            .reduce(|all, rect| all.union(rect))
            .expect("the root has children");
        let content = content.get();
        prop_assert!(
            wanted.width == room || content.x0 <= below.x0 && below.x1 <= content.x1 + 1.0,
            "{below:?} is wider than {content:?} in {wanted:?}"
        );
        prop_assert!(
            (content.height() - below.height()).abs() <= 1.5,
            "{below:?} is not as high as {content:?} in {wanted:?}"
        );
        let widest = length.max(30.0 * text);
        if limit > 1 && wanted.width < room {
            prop_assert!(
                (content.width() - widest).abs() <= 2.5,
                "{content:?} is not {widest} wide in {wanted:?}"
            );
        }
    }
}

/// A root that notes its content box.
struct Inside(Rc<Cell<Rect>>);

impl Widget for Inside {
    fn laid_out(&mut self, _: Rect, content: Rect) {
        self.0.set(content);
    }

    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

#[test]
fn a_limit_in_percent_leaves_out_the_margin() {
    let mut app = app(|| {
        panel()
            .column()
            .margin(px(10.0))
            .max_height(pct(50.0))
            .overflow(Overflow::Scroll)
            .child(panel().shrink(0.0).width(px(80.0)).height(px(900.0)))
    });
    app.frame();
    let wanted = app.wanted_size(Size::new(500.0, 300.0));
    assert_eq!(
        wanted,
        Size::new(100.0, 160.0),
        "half of 280, and 20 around"
    );
}

#[test]
fn a_limit_in_percent_is_a_share_of_the_room_however_often_it_is_asked() {
    let room = Size::new(500.0, 300.0);
    for (limit, height) in [(100.0, 300.0), (50.0, 150.0)] {
        let rows = RwSignal::new(40);
        let list = rows.clone();
        let mut app = app(move || {
            panel()
                .column()
                .max_height(pct(limit))
                .overflow(Overflow::Scroll)
                .child(
                    panel()
                        .shrink(0.0)
                        .width(px(80.0))
                        .height(move || px(list.get() as f32 * 20.0)),
                )
        });
        app.frame();
        assert_eq!(app.wanted_size(room), Size::new(80.0, height));
        app.set_viewport(Size::new(80.0, height), 1.0);
        rows.set(41);
        app.frame();
        assert_eq!(app.wanted_size(room), Size::new(80.0, height), "{limit}");
    }
}
