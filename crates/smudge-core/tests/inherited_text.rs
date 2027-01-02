//! Live inheritance through the public element, style and paint APIs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::element::{Element, KeepAlive, Placement, show};
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Size};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{ComputedText, FontFamilies, FontFamily, TextAlign, em, lh, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, ColorValue};
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Widget, panel};
use smudge_test::Harness;

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn sheet(css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("text.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

struct Ink;

impl Widget for Ink {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            brush: (cx.text().color).into(),
        });
    }
}

#[test]
fn a_retained_subtree_inherits_from_its_new_parent_through_plain_slots() {
    let right = RwSignal::new(false);
    let read = right.clone();
    let mounts = Rc::new(Cell::new(0));
    let count = mounts.clone();
    let mut harness = Harness::new(160.0, 70.0, 1.0, move || {
        let kept = KeepAlive::new(move |_| {
            count.set(count.get() + 1);
            panel().child(
                Element::new(Ink)
                    .font_size(em(1.5))
                    .width(em(2.0))
                    .height(lh(1.0)),
            )
        });
        panel().row().children([false, true].map(|second| {
            let visible = read.clone();
            let store = kept.clone();
            panel()
                .width(px(80.0))
                .height(px(70.0))
                .text_color(if second { BLUE } else { RED })
                .font_size(if second { 24.0 } else { 20.0 })
                .line_height(1.5)
                .child(show(
                    move || visible.get() == second,
                    move || store.slot("ink"),
                ))
        }))
    });
    for second in [false, true, false] {
        right.set(second);
        harness.frame();
        let (x, w, h, color) = if second {
            (80, 72, 54, [0, 0, 255, 255])
        } else {
            (0, 60, 45, [255, 0, 0, 255])
        };
        assert_eq!(mounts.get(), 1);
        assert_eq!(harness.pixel(x + w - 1, h - 1), Some(color));
        assert_eq!(harness.pixel(x + w, 2), Some([255; 4]));
        assert_eq!(harness.pixel(x + 2, h), Some([255; 4]));
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn overlay_contents_inherit_the_live_host_style() {
    let red = RwSignal::new(true);
    let read = red.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel().child(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .text_color(move || if read.get() { RED.into() } else { BLUE.into() })
                .overlay(RwSignal::new(true), Placement::Below, || {
                    panel().child(Element::new(Ink).width(px(40.0)).height(px(40.0)))
                }),
        )
    });
    harness.frame();
    assert_eq!(harness.pixel(10, 30), Some([255, 0, 0, 255]));
    red.set(false);
    assert!(!harness.frame().layout_ran);
    assert_eq!(harness.pixel(10, 30), Some([0, 0, 255, 255]));
}

/// Paints a bar where text of its alignment goes, and hears of no change.
struct Bar;

impl Widget for Bar {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let mut rect = cx.rect;
        match cx.text().align {
            TextAlign::Start => rect.x1 = 10.0,
            TextAlign::Center => (rect.x0, rect.x1) = (45.0, 55.0),
            TextAlign::End => rect.x0 = 90.0,
        }
        out.push(PaintOp::FillRect {
            rect,
            radius: Corners::ZERO,
            brush: BLUE.into(),
        });
    }
}

#[test]
fn a_new_alignment_repaints_a_widget_that_reads_it_and_measures_nothing() {
    let align = RwSignal::new(TextAlign::Start);
    let read = align.clone();
    let mut harness = Harness::new(100.0, 20.0, 1.0, move || {
        panel()
            .text_align(move || read.get())
            .child(Element::new(Bar).width(px(100.0)).height(px(20.0)))
    });
    harness.settle();
    for (wanted, at) in [
        (TextAlign::Center, 50),
        (TextAlign::End, 95),
        (TextAlign::Start, 5),
    ] {
        align.set(wanted);
        assert!(!harness.frame().layout_ran);
        for x in [5, 50, 95] {
            let is_blue = harness.pixel(x, 10) == Some([0, 0, 255, 255]);
            assert_eq!(is_blue, x == at, "{wanted:?} at {x}");
        }
        harness.assert_matches_full_repaint();
    }
}

struct Capture(Rc<RefCell<ComputedText>>);

impl Widget for Capture {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        self.0.replace(text.clone());
        Dirty::Clean
    }

    fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
        assert_eq!(&*self.0.borrow(), cx.text());
    }
}

#[test]
fn text_builders_and_patches_override_only_the_fields_they_supply() {
    let value = Rc::new(RefCell::new(ComputedText::default()));
    let seen = value.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        panel()
            .class("host")
            .font_size(18.0)
            .font_family(FontFamily::Serif)
            .font_weight(500)
            .italic(false)
            .line_height(1.5)
            .text_align(TextAlign::Center)
            .text_color(RED)
            .hover(|p| {
                p.font_size(20.0)
                    .font_weight(900)
                    .italic(true)
                    .line_height(2.0)
                    .text_align(TextAlign::End)
                    .text_color(BLUE)
                    .font_family(FontFamily::Monospace)
            })
            .child(Element::new(Capture(seen)).width(px(80.0)).height(px(60.0)))
    });
    harness.app().add_stylesheet(sheet(
        ".host { font-family: sans-serif; color: black; font-size: 28px;
                 font-weight: 300; font-style: italic; line-height: 3;
                 text-align: end; }
         .host:hover { font-family: system-ui; color: yellow; font-size: 50px;
                       font-weight: 600; font-style: normal; line-height: 4;
                       text-align: start; }",
    ));
    harness.frame();
    let mut expected = ComputedText {
        size: 18.0,
        family: Some(FontFamily::Serif.into()),
        weight: 500,
        line_height: 1.5,
        letter_spacing: 0.0,
        align: TextAlign::Center,
        italic: false,
        color: RED,
    };
    assert_eq!(*value.borrow(), expected);
    harness.move_to(Point { x: 15.0, y: 10.0 });
    assert!(harness.frame().layout_ran);
    expected = ComputedText {
        size: 20.0,
        family: Some(FontFamily::Monospace.into()),
        weight: 900,
        line_height: 2.0,
        letter_spacing: 0.0,
        align: TextAlign::End,
        italic: true,
        color: BLUE,
    };
    assert_eq!(*value.borrow(), expected);
    harness.app().add_stylesheet(sheet(
        ".host { font-family: 'Example', system-ui !important;
                 font-size: 2em !important; font-style: normal !important; }",
    ));
    harness.frame();
    expected.size = 28.0;
    expected.italic = false;
    expected.family = Some(FontFamilies::from([
        FontFamily::named("Example"),
        FontFamily::SystemUi,
    ]));
    assert_eq!(*value.borrow(), expected);
}

#[test]
fn forced_initials_reset_individual_text_fields_and_invalid_substitution_inherits() {
    let value = Rc::new(RefCell::new(ComputedText::default()));
    let seen = value.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        panel()
            .font_size(20.0)
            .font_weight(800)
            .italic(true)
            .line_height(2.0)
            .text_align(TextAlign::End)
            .font_family(FontFamily::Monospace)
            .text_color(RED)
            .child(
                panel()
                    .class("reset")
                    .child(Element::new(Capture(seen)).width(px(60.0)).height(px(50.0))),
            )
    });
    harness.app().add_stylesheet(sheet(
        ".reset { font-family: initial; font-size: initial; font-style: initial;
                  line-height: initial; text-align: initial; font-weight: 300; font-weight: var(--absent);
                  color: inherit; }",
    ));
    harness.frame();
    assert_eq!(
        *value.borrow(),
        ComputedText {
            color: RED,
            weight: 800,
            ..ComputedText::default()
        }
    );
}

struct BoxMetrics(Rc<Cell<f32>>);

impl Widget for BoxMetrics {
    fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
        let size = cx.text().size;
        self.0.set(cx.rect.width());
        assert_eq!(cx.rect.width(), size * 3.0);
        assert_eq!(cx.rect.height(), size * 2.0);
        assert_eq!(cx.border_widths().left, size * 0.25);
        assert_eq!(cx.corner_radii().top_left, size * 0.5);
        assert_eq!(cx.content.width(), size * 1.5);
        assert_eq!(
            cx.style.paint.shadows.as_ref().expect("shadow is painted")[0].blur,
            size * 0.5
        );
    }
}

#[test]
fn stylesheet_em_geometry_uses_the_winning_size_independent_of_declaration_order() {
    let width = Rc::new(Cell::new(0.0));
    let painted = width.clone();
    let parent = RwSignal::new(16.0);
    let read = parent.clone();
    let mut harness = Harness::new(300.0, 180.0, 1.0, move || {
        panel().font_size(move || read.get()).child(
            panel().child(
                Element::new(BoxMetrics(painted))
                    .class("box")
                    .height(lh(1.0)),
            ),
        )
    });
    harness.app().add_stylesheet(sheet(
        ".box { width: 3em; padding: 0.5em; border-width: 0.25em;
                border-radius: 0.5em; box-shadow: 0 0 0.5em red;
                line-height: 2; font-size: 1.5em; }",
    ));
    for (size, extent) in [(16.0, 72.0), (24.0, 108.0)] {
        parent.set(size);
        assert!(harness.frame().layout_ran);
        assert_eq!(width.get(), extent);
    }
}

#[test]
fn current_color_uses_the_same_spring_sample_across_an_unmatched_node() {
    let mut harness = Harness::new(160.0, 50.0, 1.0, || {
        panel().child(
            panel()
                .transition(Spring::SMOOTH)
                .text_color(RED)
                .hover(|p| p.text_color(BLUE))
                .child(
                    panel()
                        .row()
                        .child(Element::new(Ink).width(px(40.0)).height(px(40.0)))
                        .child(panel().class("fill").width(px(40.0)).height(px(40.0)))
                        .child(
                            panel()
                                .class("fill")
                                .text_color(Color::BLACK)
                                .width(px(40.0))
                                .height(px(40.0)),
                        ),
                ),
        )
    });
    harness
        .app()
        .add_stylesheet(sheet(".fill { background: currentColor; }"));
    harness.frame();
    assert_eq!(harness.pixel(5, 5), Some([255, 0, 0, 255]));
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    let mut samples = 0;
    for _ in 0..80 {
        assert!(!harness.advance(Duration::from_millis(16)).layout_ran);
        let ink = harness.pixel(5, 5).expect("on the ink");
        assert_eq!(harness.pixel(45, 5), Some(ink));
        assert_eq!(harness.pixel(85, 5), Some([0, 0, 0, 255]));
        if ink[0] > 0 && ink[2] > 0 {
            samples += 1;
        }
    }
    assert!(samples > 3);
    assert_eq!(harness.pixel(5, 5), Some([0, 0, 255, 255]));
}

struct Word(f32);

impl Widget for Word {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        self.0 = text.size;
        Dirty::Layout
    }

    fn measure(&mut self, _: MeasureInput) -> Option<Size> {
        Some(Size {
            width: 4.0 * self.0,
            height: self.0,
        })
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Ink.paint(cx, out);
    }
}

#[test]
fn a_hover_that_shrinks_text_measurement_stays_pinned_until_pointer_motion() {
    let mut harness = Harness::new(120.0, 50.0, 1.0, || {
        panel().child(panel().class("host").child(Element::new(Word(0.0))))
    });
    harness.app().add_stylesheet(sheet(
        ".host { font-size: 20px; color: red; }
         .host:hover { font-size: 5px; color: blue; }",
    ));
    harness.frame();
    assert_eq!(harness.pixel(50, 2), Some([255, 0, 0, 255]));
    harness.move_to(Point { x: 50.0, y: 2.0 });
    harness.frame();
    assert_eq!(harness.pixel(2, 2), Some([0, 0, 255, 255]));
    assert_eq!(harness.pixel(50, 2), Some([255; 4]));
    harness.move_to(Point { x: 110.0, y: 2.0 });
    harness.frame();
    assert_eq!(harness.pixel(50, 2), Some([255, 0, 0, 255]));
}

#[test]
fn the_root_text_default_matches_explicit_var_through_token_overrides_and_recovery() {
    let mut harness = Harness::new(150.0, 40.0, 1.0, || {
        panel()
            .row()
            .children(["inherited", "explicit", "local"].map(|name| {
                Element::new(Ink)
                    .class(name)
                    .width(px(40.0))
                    .height(px(40.0))
            }))
    });
    harness.app().add_stylesheet(sheet(
        ".explicit { color: var(--text); } .local { --text: green; }",
    ));
    let check = |h: &mut Harness, expected| {
        h.frame();
        for x in [5, 45, 85] {
            assert_eq!(h.pixel(x, 5), Some(expected), "sample at {x}");
        }
    };
    let fallback = [26, 26, 26, 255];
    check(&mut harness, fallback);
    harness
        .app()
        .set_desktop_stylesheets(vec![sheet(":root { --text: red; }")]);
    check(&mut harness, [255, 0, 0, 255]);
    harness
        .app()
        .add_stylesheet(sheet(":root { --text: blue; }"));
    check(&mut harness, [0, 0, 255, 255]);
    harness
        .app()
        .add_stylesheet(sheet(":root { --text: 12px; }"));
    check(&mut harness, fallback);
    harness
        .app()
        .add_stylesheet(sheet(":root { --text: var(--missing); }"));
    check(&mut harness, fallback);
    harness
        .app()
        .set_desktop_stylesheets(vec![sheet(":root { --text: red !important; }")]);
    check(&mut harness, [255, 0, 0, 255]);
}

#[test]
fn a_dormant_text_spring_starts_at_the_inheriting_childs_last_painted_color() {
    let target = RwSignal::new(RED);
    let read = target.clone();
    let mut harness = Harness::new(80.0, 80.0, 1.0, move || {
        panel().child(
            panel()
                .text_color(move || read.get().into())
                .hover(|p| p.text_color(Color::BLACK).transition(Spring::SMOOTH))
                .child(panel().child(Element::new(Ink).width(px(50.0)).height(px(50.0)))),
        )
    });
    harness.frame();
    target.set(BLUE);
    harness.frame();
    assert_eq!(harness.pixel(5, 5), Some([0, 0, 255, 255]));
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert_eq!(harness.pixel(5, 5), Some([0, 0, 255, 255]));
    harness.advance(Duration::from_secs(2));
    assert_eq!(harness.pixel(5, 5), Some([0, 0, 0, 255]));
}

#[test]
fn a_live_unit_switch_with_the_same_number_recomputes_the_inherited_size() {
    let value = Rc::new(RefCell::new(ComputedText::default()));
    let seen = value.clone();
    let unit = RwSignal::new(px(2.0));
    let read = unit.clone();
    let mut harness = Harness::new(120.0, 80.0, 1.0, move || {
        panel().font_size(px(12.0)).child(
            panel()
                .font_size(move || read.get())
                .child(Element::new(Capture(seen)).width(em(2.0)).height(lh(1.0))),
        )
    });
    harness.frame();
    assert_eq!(value.borrow().size, 2.0);
    unit.set(em(2.0));
    assert!(harness.frame().layout_ran);
    assert_eq!(value.borrow().size, 24.0);
    unit.set(px(2.0));
    assert!(harness.frame().layout_ran);
    assert_eq!(value.borrow().size, 2.0);
}

#[test]
fn an_authored_size_change_with_identical_metrics_repaints_only_its_reader() {
    struct Unit;
    impl Widget for Unit {
        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            out.push(PaintOp::FillRect {
                rect: cx.rect,
                radius: Corners::ZERO,
                brush: (if cx.style.text.weight.is_some() && cx.style.text.family.is_some() {
                    Color::BLACK
                } else if cx.style.font_size_in_em {
                    BLUE
                } else {
                    RED
                })
                .into(),
            });
        }
    }
    for parent in [14.0, 1.0] {
        let unit = RwSignal::new(px(parent));
        let read = unit.clone();
        let mut h = Harness::new(100.0, 60.0, 1.0, move || {
            panel()
                .font_size(parent)
                .font_weight(400)
                .font_family(FontFamily::Serif)
                .child(
                    Element::new(Unit)
                        .hover(|p| p.font_weight(400).font_family(FontFamily::Serif))
                        .width(px(40.0))
                        .height(px(20.0))
                        .font_size(move || read.get())
                        .child(Element::new(Ink).width(px(10.0)).height(px(10.0))),
                )
        });
        h.frame();
        assert_eq!(h.pixel(30, 2), Some([255, 0, 0, 255]));
        for (size, expected) in [(em(1.0), [0, 0, 255, 255]), (px(parent), [255, 0, 0, 255])] {
            unit.set(size);
            let frame = h.frame();
            assert_eq!(h.pixel(30, 2), Some(expected));
            assert!(!frame.layout_ran);
            assert_eq!(frame.nodes_painted, 1);
            assert_eq!(
                frame.damage,
                [PixelRect {
                    x: 0,
                    y: 0,
                    width: 40,
                    height: 20
                }]
            );
        }
        h.move_to(Point { x: 30.0, y: 2.0 });
        let frame = h.frame();
        assert_eq!(h.pixel(30, 2), Some([0, 0, 0, 255]));
        assert!(!frame.layout_ran);
        assert_eq!(frame.nodes_painted, 1);
        h.assert_matches_full_repaint();
    }
}

struct StyleInk;

impl Widget for StyleInk {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let color = cx
            .style
            .text
            .color
            .expect("the node sets a color")
            .resolve(cx.theme);
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            brush: color.into(),
        });
    }
}

#[test]
fn a_painter_reading_only_the_style_repaints_for_authored_colors_and_scoped_tokens() {
    let authored = RwSignal::new(ColorValue::from(RED));
    let read = authored.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        panel().child(
            Element::new(StyleInk)
                .class("ink")
                .width(px(40.0))
                .height(px(20.0))
                .text_color(move || read.get())
                .child(panel().width(px(20.0)).height(px(10.0))),
        )
    });
    harness
        .app()
        .add_stylesheet(sheet(".ink { --accent: blue; }"));
    harness.frame();
    assert_eq!(harness.pixel(2, 2), Some([255, 0, 0, 255]));
    let whole = PixelRect {
        x: 0,
        y: 0,
        width: 40,
        height: 20,
    };
    let check = |h: &mut Harness, expected, damage: &[PixelRect]| {
        let frame = h.frame();
        assert_eq!(h.pixel(2, 2), Some(expected));
        assert!(!frame.layout_ran);
        assert_eq!(frame.nodes_painted, 1, "a plain child needs no repaint");
        assert_eq!(frame.damage, damage);
    };
    authored.set(BLUE.into());
    check(&mut harness, [0, 0, 255, 255], &[whole]);
    authored.set(ColorToken::ACCENT.into());
    check(&mut harness, [0, 0, 255, 255], &[]);
    harness
        .app()
        .add_stylesheet(sheet(".ink { --accent: red; }"));
    check(&mut harness, [255, 0, 0, 255], &[whole]);
    harness.assert_matches_full_repaint();
}

fn swatch(css: &str) -> Harness {
    let mut harness = Harness::new(140.0, 60.0, 1.0, || {
        panel().child(
            panel()
                .class("fill")
                .width(px(120.0))
                .height(px(50.0))
                .transition(Spring::SMOOTH)
                .text_color(RED)
                .hover(|p| p.text_color(BLUE))
                .border(4.0)
                .child(Element::new(Ink).width(px(30.0)).height(px(30.0))),
        )
    });
    harness.app().add_stylesheet(sheet(css));
    harness.frame();
    harness.move_to(Point { x: 15.0, y: 15.0 });
    harness.frame();
    harness
}

fn assert_independent(harness: &Harness) {
    for x in [1, 70] {
        let color = harness.pixel(x, 20).expect("inside the box");
        assert!(color[0] > 0 && color[0] < 255, "still moving: {color:?}");
        assert_eq!(color[0], color[1]);
        assert_eq!(color[1], color[2]);
    }
}

fn assert_linked(h: &Harness) {
    let ink = h.pixel(15, 15).expect("inside the ink");
    assert_eq!(h.pixel(70, 20), Some(ink), "the background follows the ink");
    assert_eq!(h.pixel(1, 20), Some(ink), "the border follows the ink");
}

#[test]
fn a_spring_samples_current_color_once_even_through_variables_and_mixes() {
    for rule in [
        ".fill { background: currentColor; border-color: currentColor; }",
        ".fill { --ink: currentColor; background: var(--ink);
                 border-color: color-mix(in srgb, var(--ink), currentColor); }",
        ".fill { --accent: currentColor; --tint: var(--accent); background: var(--tint);
                 border-color: var(--accent); }",
    ] {
        let mut h = swatch(rule);
        for _ in 0..80 {
            assert!(!h.advance(Duration::from_millis(16)).layout_ran);
            assert_linked(&h);
        }
        assert_eq!(h.pixel(15, 15), Some([0, 0, 255, 255]));
    }
}

#[test]
fn a_winning_current_color_takes_over_moving_paint_without_lag() {
    for winning in [
        ".fill { background: currentColor !important; border-color: currentColor !important; }",
        ".fill { --accent: currentColor; background: var(--missing,var(--accent)) !important;
                 border-color: var(--accent) !important; }",
        ".fill { --accent: currentColor; --alias: var(--absent,  var(--accent, var(--unused)) );
                 background: VAR( --alias, white ) !important;
                 border-color: var(--accent) !important; }",
    ] {
        let mut harness = Harness::new(140.0, 60.0, 1.0, || {
            panel().child(
                panel()
                    .class("fill")
                    .width(px(120.0))
                    .height(px(50.0))
                    .transition(Spring::SMOOTH)
                    .text_color(RED)
                    .border(4.0)
                    .background(Color::WHITE)
                    .border_color(Color::BLACK)
                    .hover(|p| {
                        p.text_color(BLUE)
                            .background(Color::BLACK)
                            .border_color(Color::WHITE)
                    })
                    .child(Element::new(Ink).width(px(30.0)).height(px(30.0))),
            )
        });
        harness.app().add_stylesheet(sheet(
            ".fill { background: currentColor; border-color: currentColor; }
        .fill:hover { background: currentColor; border-color: currentColor; }",
        ));
        harness.frame();
        harness.move_to(Point { x: 15.0, y: 15.0 });
        harness.frame();
        harness.advance(Duration::from_millis(48));
        assert_independent(&harness);
        harness.app().add_stylesheet(sheet(winning));
        harness.frame();
        assert_linked(&harness);
        for _ in 0..60 {
            harness.advance(Duration::from_millis(16));
            assert_linked(&harness);
        }
    }
}

fn inherited_swatch(rule: &str) -> Harness {
    struct SampledPanel;

    impl Widget for SampledPanel {
        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            if let Some(value) = cx.style.text.color {
                assert_eq!(value.resolve(cx.theme), cx.text().color);
            }
            smudge_core::widget::Panel.paint(cx, out);
        }
    }

    let mut harness = Harness::new(140.0, 60.0, 1.0, || {
        panel()
            .text_color(RED)
            .hover(|p| p.text_color(BLUE))
            .transition(Spring::SMOOTH)
            .child(
                panel().child(
                    Element::new(SampledPanel)
                        .class("fill")
                        .width(px(120.0))
                        .height(px(50.0))
                        .border(4.0)
                        .transition(Spring::SMOOTH)
                        .child(Element::new(Ink).width(px(30.0)).height(px(30.0))),
                ),
            )
    });
    harness.app().add_stylesheet(sheet(&format!(
        ":root {{ --accent: currentColor; }}
         .fill {{ background: currentColor; border-color: var(--accent); }}
         {rule}",
    )));
    harness.frame();
    harness.move_to(Point { x: 15.0, y: 15.0 });
    harness.frame();
    harness
}

#[test]
fn an_inherited_spring_does_not_start_a_second_spring_on_the_reader() {
    for rule in [
        "",
        ".fill { color: currentColor; }",
        ".fill { --ink: currentColor; color: var(--ink); }",
        ".fill { color: var(--accent); }",
        ".fill { --accent-hover: currentColor; --ink: var(--accent-hover); color: var(--ink); }",
    ] {
        let mut h = inherited_swatch(rule);
        for _ in 0..60 {
            assert!(!h.advance(Duration::from_millis(16)).layout_ran);
            assert_linked(&h);
        }
        assert_eq!(h.pixel(15, 15), Some([0, 0, 255, 255]));
    }
}

#[test]
fn a_text_mix_using_current_color_samples_the_ancestor_without_lag() {
    let mut h = inherited_swatch(
        ".fill { color: color-mix(in srgb, currentColor, black);
                 border-color: color-mix(in srgb, var(--accent), black); }",
    );
    for _ in 0..60 {
        h.advance(Duration::from_millis(16));
        assert_linked(&h);
    }
    assert_eq!(h.pixel(15, 15), Some([0, 0, 128, 255]));
}

#[test]
fn independent_child_text_targets_still_animate_during_a_parent_spring() {
    for rule in [
        ".fill { color: white; border-color: currentColor; }
         .fill:hover { color: black; }",
        ".fill { --ink: white; color: color-mix(in srgb, var(--ink, var(--accent)), white);
                 border-color: currentColor; }
         .fill:hover { --ink: black; }",
    ] {
        let mut h = inherited_swatch(rule);
        h.advance(Duration::from_millis(48));
        assert_linked(&h);
        let ink = h.pixel(15, 15).expect("inside the ink");
        assert!(
            ink[0] > 128 && ink[0] < 255,
            "moving independently: {ink:?}"
        );
        assert_eq!(ink[0], ink[1]);
        assert_eq!(ink[1], ink[2]);
    }
}

#[test]
fn unused_current_color_aliases_do_not_disable_independent_paint_springs() {
    let mut h = swatch(
        ":root { --accent: currentColor; --link: var(--accent); }
         .fill { --accent: white; --plain: black;
                 background: var(--accent); border-color: var(--plain, var(--link)); }
         .fill:hover { --accent: black; --plain: white; }",
    );
    h.advance(Duration::from_millis(48));
    assert_independent(&h);
}

fn mix_swatch(css: &str, moving: bool) -> Harness {
    let mut h = Harness::new(140.0, 60.0, 1.0, move || {
        let mut root = panel().text_color(Color::BLACK);
        if moving {
            root = root
                .transition(Spring::SMOOTH)
                .hover(|p| p.text_color(BLUE));
        }
        root.child(
            panel()
                .class("fill")
                .width(px(120.0))
                .height(px(50.0))
                .border(4.0)
                .transition(Spring::SMOOTH)
                .child(Element::new(Ink).width(px(30.0)).height(px(30.0))),
        )
    });
    h.app().add_stylesheet(sheet(css));
    h.frame();
    h.move_to(Point { x: 15.0, y: 15.0 });
    h.frame();
    h
}

#[test]
fn changing_a_mix_around_fixed_ink_animates_the_changed_input() {
    for (rule, text) in [
        (
            ".fill { color: black; background: color-mix(in srgb,currentColor,white);
                 border-color: color-mix(in srgb,currentColor,white); }
          .fill:hover { background: color-mix(in srgb,currentColor,red);
                 border-color: color-mix(in srgb,currentColor,red); }",
            false,
        ),
        (
            ".fill { --tint: white; --accent: color-mix(in srgb,currentColor,var(--tint));
                 --alias: var(--accent); background: var(--alias); border-color: var(--accent); }
          .fill:hover { --tint: red; }",
            false,
        ),
        (
            ".fill { --tint: white; color: color-mix(in srgb,currentColor,var(--tint));
                 background: currentColor; border-color: currentColor; }
          .fill:hover { --tint: red; }",
            true,
        ),
    ] {
        let mut h = mix_swatch(rule, false);
        for (ms, level) in [(0, 128), (16, 127), (32, 120), (100, 86), (1000, 0)] {
            assert!(!h.advance(Duration::from_millis(ms)).layout_ran);
            for x in [1, 70] {
                assert_eq!(
                    h.pixel(x, 20),
                    Some([128, level, level, 255]),
                    "{rule}, +{ms}ms"
                );
            }
            if text {
                assert_linked(&h);
            }
        }
        h.frame();
        assert!(!h.app().needs_frame());
    }
}

#[test]
fn a_weight_after_a_typed_variable_is_an_independent_mix_input() {
    for stop in [
        "var(--accent)",
        "  VAR( --accent, var(--unused, white) )  ",
        "var(--absent, var(--accent))",
    ] {
        let mut h = mix_swatch(
            &format!(
                ".fill {{ --accent: currentColor; --stop: {stop} 10%;
                          background: color-mix(in srgb, var(--stop), white);
                          border-color: color-mix(in srgb, var(--stop), white); }}
                 .fill:hover {{ --stop: {stop} 90%; }}"
            ),
            false,
        );
        for (ms, level) in [(0, 230), (16, 228), (32, 216), (100, 158), (1000, 25)] {
            h.advance(Duration::from_millis(ms));
            for x in [1, 70] {
                assert_eq!(
                    h.pixel(x, 20),
                    Some([level, level, level, 255]),
                    "{stop}, +{ms}ms"
                );
            }
        }
    }
}

#[test]
fn changing_a_mix_to_a_different_ink_owner_animates_both_ways() {
    for rule in [
        ":root { background: color-mix(in srgb,currentColor,white);
                 border-color: color-mix(in srgb,currentColor,white); }
         .fill { color: red; background: inherit; border-color: var(--absent, inherit); }
         .fill:hover { background: color-mix(in srgb,currentColor,white);
                       border-color: color-mix(in srgb,currentColor,white); }",
        ":root { --accent: color-mix(in srgb,currentColor,white); }
         .fill { color: red; --alias: var(--accent); background: var(--alias);
                 border-color: var(--accent); }
         .fill:hover { --accent: color-mix(in srgb,currentColor,white); }",
        ":root { --accent: currentColor; }
         .fill { color: red; --alias: var(--accent);
                 background: color-mix(in srgb,var(--alias),white);
                 border-color: color-mix(in srgb,var(--accent),white); }
         .fill:hover { --accent: currentColor; }",
    ] {
        let mut h = mix_swatch(rule, false);
        for reverse in [false, true] {
            if reverse {
                h.move_to(Point { x: 130.0, y: 55.0 });
                h.frame();
            }
            let levels = if reverse {
                [255, 253, 243, 196, 128]
            } else {
                [128, 132, 153, 213, 255]
            };
            for (ms, level) in [0, 16, 32, 100, 1000].into_iter().zip(levels) {
                h.advance(Duration::from_millis(ms));
                for x in [1, 70] {
                    assert_eq!(
                        h.pixel(x, 20),
                        Some([level, 128, 128, 255]),
                        "{rule}, +{ms}ms"
                    );
                }
            }
        }
    }
}

#[test]
fn a_token_that_starts_supplying_text_retargets_its_paint_spring() {
    for (declarations, source) in [
        (
            "--accent: color-mix(in srgb,currentColor,white);",
            "var(--accent)",
        ),
        (
            "--accent: currentColor; --deep: color-mix(in srgb,var(--accent),white);
             --accent-hover: var(--deep); --alias: var(--accent-hover);",
            "var(--missing, var(--alias))",
        ),
    ] {
        let mut h = mix_swatch(
            &format!(
                ".fill {{ color:red; {declarations} background:{source}; border-color:{source}; }}
                 .fill:hover {{ color:{source}; }}"
            ),
            false,
        );
        let mut reference = mix_swatch(
            ".fill { color:red; background:#ff8080; border-color:#ff8080; }
             .fill:hover { color:#808080; background:#808080; border-color:#808080; }",
            false,
        );
        for (ms, red) in [(0, 255), (16, 253), (32, 243), (100, 196), (1000, 128)] {
            h.advance(Duration::from_millis(ms));
            reference.advance(Duration::from_millis(ms));
            assert_eq!(
                h.pixel(15, 15),
                reference.pixel(15, 15),
                "text, {source} +{ms}ms"
            );
            for x in [1, 70] {
                assert_eq!(h.pixel(x, 20), reference.pixel(x, 20), "{source} +{ms}ms");
                assert_eq!(h.pixel(x, 20), Some([red, 128, 128, 255]));
            }
        }
        h.move_to(Point { x: 130.0, y: 15.0 });
        h.frame();
        for x in [1, 70] {
            assert_eq!(
                h.pixel(x, 20),
                Some([128, 128, 128, 255]),
                "reversal, {source}"
            );
        }
        h.advance(Duration::from_millis(48));
        let fill = h.pixel(70, 20).expect("inside fill");
        assert!((129..255).contains(&fill[0]), "{source}: {fill:?}");
        assert_eq!(h.pixel(1, 20), Some(fill));
        h.advance(Duration::from_secs(2));
        assert_eq!(h.pixel(70, 20), Some([255, 128, 128, 255]));
        h.frame();
        assert!(!h.app().needs_frame());
    }
}

#[test]
fn a_token_keeps_the_same_local_sample_when_parent_and_child_colors_cross() {
    let mut h = mix_swatch(
        ".fill { color:black; --accent: color-mix(in srgb,currentColor,currentColor);
                 --alias: var(--accent); background:var(--alias); border-color:var(--accent); }
         .fill:hover { color:blue; }",
        false,
    );
    for x in [15.0, 130.0] {
        h.move_to(Point { x, y: 15.0 });
        h.frame();
        for _ in 0..70 {
            h.advance(Duration::from_millis(16));
            assert_linked(&h);
        }
    }
}

#[test]
fn raw_aliases_keep_the_system_inputs_read_where_they_are_used() {
    for (channel, alias) in [
        ("AccentColor", "var(--blend)"),
        ("AccentColorText", "var(--missing,var(--blend))"),
    ] {
        let mut h = mix_swatch(
            &format!(
                ".fill {{ --accent:currentColor;
                          --blend:color-mix(in srgb,var(--accent),{channel});
                          background:{alias};
                          border-color:color-mix(in srgb,var(--accent),{channel}); }}"
            ),
            false,
        );
        for scheme in [ColorScheme::Dark, ColorScheme::Light] {
            let initial = h.pixel(70, 20);
            h.app().set_color_scheme(Some(scheme));
            h.frame();
            assert_eq!(h.pixel(70, 20), initial, "{channel} {scheme:?}");
            for ms in [0, 16, 32, 100, 1000] {
                h.advance(Duration::from_millis(ms));
                assert_eq!(
                    h.pixel(70, 20),
                    h.pixel(1, 20),
                    "{channel} {scheme:?} +{ms}ms"
                );
            }
            assert_ne!(h.pixel(70, 20), initial);
        }
    }
}

fn rust_ink_alias(css: &str) -> Harness {
    let mut h = Harness::new(140.0, 60.0, 1.0, || {
        panel()
            .text_color(Color::BLACK)
            .background(ColorToken("blend"))
            .child(
                panel()
                    .class("fill")
                    .width(px(120.0))
                    .height(px(50.0))
                    .border(4.0)
                    .background(ColorToken("blend"))
                    .transition(Spring::SMOOTH),
            )
    });
    h.app().add_stylesheet(sheet(css));
    h.frame();
    h
}

fn follows_border(h: &mut Harness, before: [u8; 4], after: [u8; 4]) {
    h.frame();
    assert_eq!(h.pixel(70, 20), Some(before));
    for ms in [0, 16, 32, 100, 1000] {
        h.advance(Duration::from_millis(ms));
        assert_eq!(h.pixel(70, 20), h.pixel(1, 20), "+{ms}ms");
        if ms == 32 {
            assert_ne!(h.pixel(70, 20), Some(before));
            assert_ne!(h.pixel(70, 20), Some(after));
        }
    }
    assert_eq!(h.pixel(70, 20), Some(after));
}

#[test]
fn rust_ink_alias_tracks_the_palette_sampled_at_the_use_site() {
    for (channel, light, dark) in [
        ("AccentColor", [0, 48, 102, 255], [39, 82, 128, 255]),
        ("AccentColorText", [128, 128, 128, 255], [0, 0, 0, 255]),
    ] {
        let mut h = rust_ink_alias(&format!(
            ":root {{ --blend:black; }}
             .fill {{ color:black; --accent:currentColor;
                      --blend:color-mix(in srgb,var(--accent),{channel}); border-color:var(--blend); }}"
        ));
        h.app().set_color_scheme(Some(ColorScheme::Dark));
        follows_border(&mut h, light, dark);
        h.app().set_color_scheme(Some(ColorScheme::Light));
        follows_border(&mut h, dark, light);
    }
}

#[test]
fn rust_ink_alias_tracks_each_node_that_samples_current_color() {
    let mut h = Harness::new(260.0, 60.0, 1.0, || {
        panel()
            .row()
            .text_color(Color::BLACK)
            .background(ColorToken("blend"))
            .children([RED, BLUE].map(|color| {
                panel()
                    .class("fill")
                    .text_color(color)
                    .width(px(120.0))
                    .height(px(50.0))
                    .border(4.0)
                    .background(ColorToken("blend"))
                    .transition(Spring::SMOOTH)
            }))
    });
    h.app().add_stylesheet(sheet(
        ":root { --accent:currentColor; --blend:color-mix(in srgb,var(--accent),currentColor); }
         .fill { border-color:var(--blend); }
         .fill:hover { background:inherit !important; border-color:black; }",
    ));
    h.frame();
    let black = [0, 0, 0, 255];
    for (offset, local) in [(0, [128, 0, 0, 255]), (120, [0, 0, 128, 255])] {
        for (x, before, after) in [(offset + 15, local, black), (250, black, local)] {
            h.move_to(Point {
                x: x as f32,
                y: 15.0,
            });
            h.frame();
            assert_eq!(h.pixel(offset + 70, 20), Some(before));
            for ms in [0, 16, 32, 100, 1000] {
                h.advance(Duration::from_millis(ms));
                assert_eq!(
                    h.pixel(offset + 70, 20),
                    h.pixel(offset + 1, 20),
                    "{x} +{ms}ms"
                );
            }
            assert_eq!(h.pixel(offset + 70, 20), Some(after));
        }
    }
}

#[test]
fn a_new_selected_fallback_changes_the_rust_alias_channels() {
    let mut h = rust_ink_alias(
        ":root { --blend:black; }
         .fill { color:black; --accent:currentColor;
                 --blend:color-mix(in srgb,var(--accent),var(--option,currentColor));
                 border-color:var(--blend); }
         .fill:hover { --option:AccentColorText; }",
    );
    let light = [128, 128, 128, 255];
    let dark = [0, 0, 0, 255];
    h.move_to(Point { x: 15.0, y: 15.0 });
    follows_border(&mut h, [0, 0, 0, 255], light);
    h.app().set_color_scheme(Some(ColorScheme::Dark));
    follows_border(&mut h, light, dark);
    h.app().set_color_scheme(Some(ColorScheme::Light));
    follows_border(&mut h, dark, light);
}

#[test]
fn raw_rust_aliases_ignore_unused_system_inputs() {
    for second in ["currentColor", "AccentColor 0%", "AccentColorText 0%"] {
        let mut h = rust_ink_alias(&format!(
            ":root {{ color:var(--text) !important; --blend:black; }}
             .fill {{ --accent:currentColor;
                      --blend:color-mix(in srgb,var(--accent),{second}); border-color:currentColor; }}"
        ));
        for (scheme, level) in [(ColorScheme::Dark, 240), (ColorScheme::Light, 26)] {
            h.app().set_color_scheme(Some(scheme));
            h.frame();
            assert_eq!(
                h.pixel(70, 20),
                Some([level, level, level, 255]),
                "{second}"
            );
            assert_eq!(h.pixel(1, 20), h.pixel(70, 20));
        }
    }
}

#[test]
fn discarding_a_zero_weight_stop_keeps_the_mix_opacity() {
    for (half, full) in [
        ("currentColor 0%,red 50%", "currentColor 0%,red 100%"),
        (
            "var(--accent-hover) 50%,red 0%",
            "var(--accent-hover) 100%,blue 0%",
        ),
        (
            "currentColor 50%,var(--accent) 0%",
            "currentColor 100%,var(--accent) 0%",
        ),
    ] {
        let mut h = mix_swatch(
            &format!(
                ".fill {{ color:red; --accent-hover:currentColor; background:color-mix(in srgb,{half}); }}
             .fill:hover {{ background:color-mix(in srgb,{full}); }}"
            ),
            false,
        );
        let mut reference = mix_swatch(
            ".fill { background:rgba(255,0,0,50%); } .fill:hover {background:red;}",
            false,
        );
        for ms in [0, 16, 32, 100, 1000] {
            h.advance(Duration::from_millis(ms));
            reference.advance(Duration::from_millis(ms));
            assert_eq!(h.pixel(70, 20), reference.pixel(70, 20), "{half} +{ms}ms");
            if ms == 0 {
                assert_ne!(h.pixel(70, 20), Some([255, 0, 0, 255]));
            }
        }
        assert_eq!(h.pixel(70, 20), Some([255, 0, 0, 255]));
    }
}

#[test]
fn a_raw_ink_alias_preserves_its_consumer_as_well_as_its_token_owner() {
    let mut h = mix_swatch(
        ":root { --accent:currentColor; --blend:color-mix(in srgb,var(--accent),currentColor);
                 background:var(--blend); }
         .fill { color:red; background:inherit; border-color:black; }
         .fill:hover { background:var(--blend); border-color:#800000; }",
        false,
    );
    for (x, endpoint) in [(15.0, 128), (130.0, 0)] {
        h.move_to(Point { x, y: 15.0 });
        h.frame();
        for ms in [0, 16, 32, 100, 1000] {
            h.advance(Duration::from_millis(ms));
            assert_eq!(h.pixel(70, 20), h.pixel(1, 20), "{x} +{ms}ms");
        }
        assert_eq!(h.pixel(70, 20), Some([endpoint, 0, 0, 255]));
    }
}

#[test]
fn only_contributing_mix_stops_connect_a_paint_to_moving_ink() {
    for (rule, moving) in [
        ("color:color-mix(in srgb,currentColor 0%,red);", false),
        ("color:color-mix(in srgb,red 100%,var(--accent));", false),
        (
            "--zero:0%; color:color-mix(in srgb,var(--missing,var(--accent)) var(--zero),red);",
            false,
        ),
        (
            "--stop:var(--accent) 0%; color:color-mix(in srgb,var(--stop),red);",
            false,
        ),
        (
            "--dead:color-mix(in srgb,var(--accent) 0%,red);
          color:color-mix(in srgb,var(--dead),red);",
            false,
        ),
        (
            "--amount:1e2%; color:color-mix(in srgb,var(--accent),red var(--amount));",
            false,
        ),
        (
            "color:color-mix(in srgb,var(--accent) /**/+0.0e2%,red);",
            false,
        ),
        ("color:color-mix(in srgb,var(--accent) 1e-24%,red);", false),
        (
            "--amount:0.125e2%; color:color-mix(in srgb,var(--accent) var(--amount),red);",
            true,
        ),
        (
            "--stops:var(--accent) 0%,red; color:color-mix(in srgb,var(--stops));",
            false,
        ),
        (
            "--stops:var(--accent),red; color:color-mix(in srgb,var(--stops) 100%);",
            false,
        ),
        (
            "--stops:var(--missing,var(--accent)) 0%,red; --args:in srgb,var(--stops);
             color:color-mix(var(--args));",
            false,
        ),
        (
            "--stops:var(--accent) 25%,red; color:color-mix(in srgb,var(--stops));",
            true,
        ),
        (
            "--stops:var(--accent) 100%,var(--accent) 0%; color:color-mix(in srgb,var(--stops));",
            true,
        ),
        (
            "--stops:color-mix(in srgb,var(--accent) 0%,red) 30%;
             color:color-mix(in srgb,var(--stops),red);",
            false,
        ),
        (
            "--stops:var(--accent) 0% /* ( */,red; color:color-mix(in srgb,var(--stops));",
            false,
        ),
        ("color:color-mix(in srgb,currentColor 10%,red);", true),
        (
            "--amount:25%; color:color-mix(in srgb,var(--missing,var(--accent)) var(--amount),red);",
            true,
        ),
        (
            "color:color-mix(in srgb,var(--accent) 100%,red 100%);",
            true,
        ),
    ] {
        let mut h = mix_swatch(
            &format!(
                ":root {{ --accent:currentColor; }} .fill {{ {rule} background:black; border-color:black; }}"
            ),
            true,
        );
        h.advance(Duration::from_millis(48));
        h.app().add_stylesheet(sheet(
            ".fill { background:currentColor; border-color:currentColor; }",
        ));
        h.frame();
        if moving {
            assert!(h.pixel(15, 15).expect("moving ink")[2] > 0, "{rule}");
            assert_linked(&h);
        } else {
            assert_eq!(h.pixel(15, 15), Some([255, 0, 0, 255]), "{rule}");
            for (ms, red) in [(0, 0), (48, 101), (1000, 255)] {
                h.advance(Duration::from_millis(ms));
                for x in [1, 70] {
                    assert_eq!(h.pixel(x, 20), Some([red, 0, 0, 255]), "{rule}, +{ms}ms");
                }
            }
        }
    }
}

#[test]
fn a_nested_ink_recipe_keeps_its_identity_across_both_color_passes() {
    let color = RwSignal::new(Color::BLACK);
    let read = color.clone();
    let mut h = Harness::new(120.0, 50.0, 1.0, move || {
        panel()
            .row()
            .text_color(move || read.get().into())
            .children(["nested", "direct"].map(|name| {
                Element::new(Ink)
                    .class(name)
                    .width(px(50.0))
                    .height(px(40.0))
                    .transition(Spring::SMOOTH)
            }))
    });
    h.frame();
    h.app().add_stylesheet(sheet(
        ".nested { --accent:currentColor; --deep:color-mix(in srgb,var(--accent),white);
                   color: color-mix(in srgb,var(--deep),var(--deep));
                   --accent-hover:currentColor; background:var(--accent-hover); }
         .direct { color: color-mix(in srgb,currentColor,white); background: currentColor; }",
    ));
    h.frame();
    for (ink, expected) in [(BLUE, [128, 128, 255, 255]), (RED, [255, 128, 128, 255])] {
        color.set(ink);
        h.frame();
        assert_eq!(h.pixel(70, 20), Some(expected));
        assert_eq!(h.pixel(20, 20), Some(expected));
    }
}

#[test]
fn an_unrelated_system_palette_change_does_not_detach_ink_from_its_mix() {
    for rule in [
        "background: color-mix(in srgb,currentColor,currentColor);",
        "background: color-mix(in srgb,currentColor,AccentColorText 0%);",
        "background: color-mix(in srgb,currentColor,var(--accent) 0%);",
        "background: color-mix(in srgb,var(--accent),currentColor 100%);",
        "background: color-mix(in srgb,currentColor,
                            color-mix(in srgb,var(--accent),var(--text)) 0%);",
        "--accent: currentColor; background: color-mix(in srgb,var(--accent),AccentColor 0%);",
        "--accent:currentColor; background:color-mix(in srgb,var(--accent),var(--text) 0%);",
        "--accent:currentColor; --stops:var(--accent),var(--text) 0%;
         background:color-mix(in srgb,var(--stops));",
        "--accent:currentColor; --stops:var(--text) 0%,var(--absent,var(--accent));
         --args:in srgb,var(--stops); background:color-mix(var(--args));",
        "--alias: currentColor; background: color-mix(in srgb,var(--alias),currentColor);",
        "--accent: currentColor; --via: var(--accent);
         background: color-mix(in srgb,var(--via),var(--accent));",
        "--accent: color-mix(in srgb,currentColor,currentColor);
         background: var(--accent);",
    ] {
        let mut h = mix_swatch(
            &format!(
                ":root {{ color: var(--text) !important; }}
                .fill {{ {rule} border-color: currentColor; }}"
            ),
            false,
        );
        for (scheme, level) in [(ColorScheme::Dark, 240), (ColorScheme::Light, 26)] {
            h.app().set_color_scheme(Some(scheme));
            h.frame();
            assert_eq!(h.pixel(15, 15), Some([level, level, level, 255]));
            assert_linked(&h);
        }
    }
}

fn check_inactive_change(light: &str, dark: &str) {
    let mut h = mix_swatch(
        &format!(
            ":root {{ color:var(--text) !important; }}
             .fill {{ --accent:currentColor; {light} border-color:currentColor; }}
             @media (prefers-color-scheme:dark) {{ .fill {{ {dark} }} }}"
        ),
        false,
    );
    for (scheme, level) in [(ColorScheme::Dark, 240), (ColorScheme::Light, 26)] {
        h.app().set_color_scheme(Some(scheme));
        h.frame();
        for ms in [0, 16, 48, 1000] {
            h.advance(Duration::from_millis(ms));
            assert_eq!(h.pixel(15, 15), Some([level, level, level, 255]));
            assert_linked(&h);
        }
    }
}

#[test]
fn an_inactive_stop_losing_its_ink_dependency_does_not_restart_the_spring() {
    check_inactive_change(
        "background:color-mix(in srgb,currentColor,var(--accent) 0%);",
        "--accent:white;",
    );
    check_inactive_change(
        "--stops:var(--missing,var(--accent)),currentColor 100%;
         background:color-mix(in srgb,var(--stops));",
        "--accent:white;",
    );
}

#[test]
fn an_inactive_literal_change_does_not_detach_a_live_token() {
    check_inactive_change(
        "background:color-mix(in srgb,var(--accent),red 0%);",
        "background:color-mix(in srgb,var(--accent),blue 0%);",
    );
    check_inactive_change(
        "--stops:var(--accent),red 0%; --args:in srgb,var(--stops);
         background:color-mix(var(--args));",
        "--stops:var(--accent),blue 0%;",
    );
}

#[test]
fn a_changed_contributing_literal_still_animates_next_to_a_live_token() {
    let mut h = mix_swatch(
        ".fill { --accent:currentColor;
                 background:color-mix(in srgb,var(--accent),red 50%); border-color:#800000; }
         @media (prefers-color-scheme:dark) {
             .fill { background:color-mix(in srgb,var(--accent),blue 50%); border-color:#000080; }
         }",
        false,
    );
    let red = [128, 0, 0, 255];
    let blue = [0, 0, 128, 255];
    h.app().set_color_scheme(Some(ColorScheme::Dark));
    follows_border(&mut h, red, blue);
    h.app().set_color_scheme(Some(ColorScheme::Light));
    follows_border(&mut h, blue, red);
}

#[test]
fn local_ink_tracks_its_own_text_across_inheritance_changes() {
    for base in ["", "color:inherit;", "color:var(--missing,inherit);"] {
        let mut h = mix_swatch(&format!(
            ".fill {{ {base} --accent:currentColor; background:var(--accent); border-color:currentColor; }}
             .fill:hover {{ color:red; }}"
        ),false);
        for (x, ink) in [(15.0, [255, 0, 0, 255]), (130.0, [0, 0, 0, 255])] {
            h.move_to(Point { x, y: 15.0 });
            h.frame();
            for ms in [0, 16, 48, 1000] {
                h.advance(Duration::from_millis(ms));
                assert_eq!(h.pixel(15, 15), Some(ink), "{base} {x} +{ms}ms");
                assert_linked(&h);
            }
        }
    }
}

#[test]
fn a_deferred_border_selects_only_its_winning_color_terms() {
    for shorthand in [
        "4px solid color-mix(in srgb,var(--accent),var(--text) 0%)",
        "color-mix(in srgb,var(--accent),var(--text) 0%) solid 4px",
        "var(--w) solid var(--accent)",
        "var(--frame)",
        "solid var(--pair)",
        "var(--mixed-frame)",
    ] {
        let mut h = mix_swatch(
            &format!(
                ":root {{ color:var(--text) !important; }}
             .fill {{ --accent:currentColor; --w:4px; background:currentColor;
                      --frame:var(--w) solid var(--accent); --pair:var(--accent) var(--w);
                      --mixed-frame:var(--w) solid color-mix(in srgb,var(--accent),var(--text) 0%);
                      border:{shorthand} !important; }}
             @media (prefers-color-scheme:dark) {{ .fill {{ --w:6px; }} }}"
            ),
            false,
        );
        for (scheme, level) in [(ColorScheme::Dark, 240), (ColorScheme::Light, 26)] {
            h.app().set_color_scheme(Some(scheme));
            let frame = h.frame();
            if shorthand.contains("--w")
                || shorthand.contains("--frame")
                || shorthand.contains("--pair")
            {
                assert!(frame.layout_ran, "{shorthand} changes the width");
            }
            assert_eq!(
                h.pixel(1, 20),
                Some([level, level, level, 255]),
                "{shorthand} {scheme:?}"
            );
            assert_linked(&h);
        }
    }
}

#[test]
fn deferred_border_width_changes_do_not_hide_a_real_color_transition() {
    let mut h = mix_swatch(
        ".fill { --accent:currentColor; --w:4px; --color:red;
                 border:var(--w) solid color-mix(in srgb,var(--accent),var(--color)) !important;
                 background:color-mix(in srgb,var(--accent),var(--color)); }
         .fill:hover { --color:white; --w:6px; border-color:blue; }",
        false,
    );
    let before = [128, 0, 0, 255];
    let after = [128, 128, 128, 255];
    follows_border(&mut h, before, after);
    h.move_to(Point { x: 130.0, y: 15.0 });
    follows_border(&mut h, after, before);
}

#[test]
fn projected_stop_lists_keep_their_active_terms_and_authored_shape() {
    let mut h = mix_swatch(
        ":root { color:var(--text) !important; }
         .fill { --accent:currentColor; --stops:var(--accent),var(--text) 50%;
                 background:color-mix(in srgb,var(--stops));
                 border-color:color-mix(in srgb,var(--accent),var(--text) 50%); }",
        false,
    );
    let light = [26, 26, 26, 255];
    let dark = [240, 240, 240, 255];
    h.app().set_color_scheme(Some(ColorScheme::Dark));
    follows_border(&mut h, light, dark);
    h.app().set_color_scheme(Some(ColorScheme::Light));
    follows_border(&mut h, dark, light);

    for (before, after) in [
        ("var(--accent),red", "var(--accent),white"),
        ("var(--accent) 100%,red", "var(--accent) 100%,red 100%"),
        ("var(--accent) 50%,red 0%", "var(--accent) 100%,red 0%"),
    ] {
        let mut h = mix_swatch(
            &format!(
                ".fill {{ --accent:currentColor; --stops:{before}; --args:in srgb,var(--stops);
                     background:color-mix(var(--args)); }}
             .fill:hover {{ --stops:{after}; }}"
            ),
            false,
        );
        let mut reference = mix_swatch(
            &format!(
                ".fill {{ --accent:currentColor; background:color-mix(in srgb,{before}); }}
             .fill:hover {{ background:color-mix(in srgb,{after}); }}"
            ),
            false,
        );
        for x in [15.0, 130.0] {
            for app in [&mut h, &mut reference] {
                app.move_to(Point { x, y: 15.0 });
                app.frame();
            }
            let start = reference.pixel(70, 20);
            for ms in [0, 16, 32, 100, 1000] {
                h.advance(Duration::from_millis(ms));
                reference.advance(Duration::from_millis(ms));
                assert_eq!(
                    h.pixel(70, 20),
                    reference.pixel(70, 20),
                    "{before} {x} +{ms}ms"
                );
            }
            assert_ne!(start, reference.pixel(70, 20));
        }
    }
}

#[test]
fn referenced_system_colors_in_direct_and_deferred_mixes_animate() {
    for sources in [
        "background: color-mix(in srgb,currentColor,var(--accent));
         border-color: color-mix(in srgb,currentColor,var(--accent-text));",
        "background: color-mix(in srgb,currentColor,AccentColor);
         border-color: color-mix(in srgb,currentColor,AccentColorText);",
        "--accent: currentColor; --alias: var(--accent);
         background: color-mix(in srgb,var(--alias),AccentColor);
         border-color: color-mix(in srgb,var(--accent),AccentColorText);",
        "--accent-hover: color-mix(in srgb,currentColor,AccentColor);
         --alias: color-mix(in srgb,currentColor,AccentColorText);
         background: var(--accent-hover); border-color: var(--alias);",
    ] {
        let mut h = mix_swatch(&format!(".fill {{ {sources} }}"), false);
        h.app().set_color_scheme(Some(ColorScheme::Dark));
        h.frame();
        assert_eq!(h.pixel(70, 20), Some([0, 48, 102, 255]));
        assert_eq!(h.pixel(1, 20), Some([128, 128, 128, 255]));
        h.advance(Duration::from_millis(48));
        assert!((1..39).contains(&h.pixel(70, 20).expect("fill")[0]));
        assert!((1..128).contains(&h.pixel(1, 20).expect("edge")[0]));
        h.advance(Duration::from_secs(2));
        assert_eq!(h.pixel(70, 20), Some([39, 82, 128, 255]));
        assert_eq!(h.pixel(1, 20), Some([0, 0, 0, 255]));
    }
}

#[test]
fn adding_an_ink_paint_fades_from_transparent_and_reverses_in_place() {
    for source in [
        "currentColor",
        "color-mix(in srgb,currentColor,currentColor)",
    ] {
        let mut h = mix_swatch(
            &format!(
                ".fill {{color:red}} .fill:hover {{background:{source}; border-color:{source}}}"
            ),
            false,
        );
        let mut reference = mix_swatch(".fill:hover {background:red; border-color:red}", false);
        for (x, ms) in [
            (15.0, 0),
            (15.0, 16),
            (15.0, 32),
            (130.0, 0),
            (130.0, 48),
            (15.0, 0),
            (15.0, 48),
            (15.0, 1000),
        ] {
            for app in [&mut h, &mut reference] {
                app.move_to(Point { x, y: 15.0 });
                app.frame();
                app.advance(Duration::from_millis(ms));
            }
            for sample in [1, 70] {
                assert_eq!(
                    h.pixel(sample, 20),
                    reference.pixel(sample, 20),
                    "{source}: {x}, +{ms}ms"
                );
            }
        }
        assert_linked(&h);
        h.move_to(Point { x: 130.0, y: 15.0 });
        h.frame();
        h.advance(Duration::from_secs(2));
        assert_eq!(h.pixel(70, 20), Some([255; 4]));
        h.app().set_reduced_motion(true);
        h.move_to(Point { x: 15.0, y: 15.0 });
        h.frame();
        assert_linked(&h);
    }
}

#[test]
fn an_appearing_fill_keeps_its_alpha_clock_while_its_ink_moves() {
    for source in [
        "currentColor",
        "color-mix(in srgb,currentColor,currentColor)",
    ] {
        let mut h = mix_swatch(&format!(".fill:hover {{background:{source};}}"), true);
        let mut alpha = mix_swatch(".fill:hover {background:black;}", false);
        for _ in 0..60 {
            h.advance(Duration::from_millis(16));
            alpha.advance(Duration::from_millis(16));
            let white = alpha.pixel(70, 20).expect("alpha reference")[0];
            let blue = h.pixel(15, 15).expect("live ink")[2];
            let tint = white + ((u16::from(blue) * u16::from(255 - white) + 127) / 255) as u8;
            assert_eq!(h.pixel(70, 20), Some([white, white, tint, 255]), "{source}");
        }
    }
}

#[test]
fn a_moving_ink_does_not_restart_an_independent_tint_or_its_retarget() {
    for background in [
        "--accent-hover: color-mix(in srgb,currentColor,var(--tint)); background: var(--accent-hover);",
        "--accent-hover: color-mix(in srgb,var(--accent),var(--tint));
         --alias: color-mix(in srgb,var(--accent-hover),var(--accent-hover));
         background: color-mix(in srgb,var(--alias),var(--alias));",
    ] {
        let mut h = mix_swatch(
            &format!(
                ":root {{ --accent: currentColor; }}
             .fill {{ --tint: lime; {background}
                 border-color: color-mix(in srgb,var(--accent),black); }}
             .fill:hover {{ --tint: red; }}"
            ),
            true,
        );
        let mut independent = mix_swatch(
            ".fill { background: #008000; } .fill:hover { background: #800000; }",
            false,
        );
        for frame in 0..80 {
            if frame == 6 {
                let before = h.pixel(70, 20);
                h.app()
                    .add_stylesheet(sheet(".fill:hover { --tint: lime; }"));
                independent
                    .app()
                    .add_stylesheet(sheet(".fill:hover { background: #008000; }"));
                h.frame();
                independent.frame();
                assert_eq!(h.pixel(70, 20), before);
            }
            h.advance(Duration::from_millis(16));
            independent.advance(Duration::from_millis(16));
            let [r, g, _, _] = independent.pixel(70, 20).expect("independent fill");
            let blue = h.pixel(15, 15).expect("unmixed parent ink")[2].div_ceil(2);
            assert_eq!(
                h.pixel(1, 20),
                Some([0, 0, blue, 255]),
                "border at frame {frame}"
            );
            assert_eq!(h.pixel(70, 20), Some([r, g, blue, 255]), "frame {frame}");
        }
        assert_eq!(h.pixel(70, 20), Some([0, 128, 128, 255]));
    }
}

#[test]
fn reduced_motion_settles_a_mix_and_its_ink_together() {
    let mut h = mix_swatch(
        ".fill { color: color-mix(in srgb,currentColor,white);
                 background: currentColor; border-color: currentColor; }
         .fill:hover { color: color-mix(in srgb,currentColor,red); }",
        true,
    );
    h.advance(Duration::from_millis(48));
    assert_ne!(h.pixel(70, 20), Some([128, 0, 128, 255]));
    h.app().set_reduced_motion(true);
    h.frame();
    assert_linked(&h);
    assert_eq!(h.pixel(70, 20), Some([128, 0, 128, 255]));
}

fn inherited_paints(css: &str) -> Harness {
    let mut h = Harness::new(140.0, 60.0, 1.0, || {
        panel()
            .text_color(RED)
            .hover(|p| p.text_color(BLUE))
            .transition(Spring::SMOOTH)
            .child(
                panel().class("middle").child(
                    panel()
                        .class("fill")
                        .width(px(120.0))
                        .height(px(50.0))
                        .border(4.0)
                        .transition(Spring::SMOOTH)
                        .child(Element::new(Ink).width(px(30.0)).height(px(30.0))),
                ),
            )
    });
    h.app().add_stylesheet(sheet(&format!(
        "{css}
         .middle {{ background: inherit; border-color: var(--absent,inherit); }}
         .fill {{ background: var(--absent,inherit); border-color: inherit; }}",
    )));
    h.frame();
    h.move_to(Point { x: 15.0, y: 15.0 });
    h.frame();
    h
}

#[test]
fn inherited_current_paint_survives_an_intermediate_without_a_spring() {
    let mut h = inherited_paints(":root { background: currentColor; border-color: currentColor; }");
    for _ in 0..60 {
        h.advance(Duration::from_millis(16));
        assert_linked(&h);
    }
    assert_eq!(h.pixel(70, 20), Some([0, 0, 255, 255]));
}

#[test]
fn inheritance_alone_does_not_disable_independent_paint_motion() {
    let mut h = inherited_paints(
        ":root { background: white; border-color: black; }
         :root:hover { background: black; border-color: white; }",
    );
    h.advance(Duration::from_millis(48));
    assert_independent(&h);
}

const MISSING: ColorToken = ColorToken("missing-in-author-scope");

fn missing_ink(spring: bool, override_child: bool) -> Harness {
    let mut harness = Harness::new(80.0, 50.0, 1.0, move || {
        let mut host = panel().text_color(MISSING);
        if spring {
            host = host.transition(Spring::SMOOTH);
        }
        let mut reader = Element::new(Ink)
            .class("reader")
            .width(px(40.0))
            .height(px(40.0));
        if override_child {
            reader = reader.text_color(BLUE);
        }
        panel().child(host.child(panel().child(reader)))
    });
    harness
        .app()
        .add_stylesheet(sheet(".reader { --missing-in-author-scope: red; }"));
    harness
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the theme defines no color token named \"missing-in-author-scope\"")]
fn reading_an_inherited_missing_token_checks_its_definition_scope() {
    let mut harness = missing_ink(false, false);
    harness.frame();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the theme defines no color token named \"missing-in-author-scope\"")]
fn an_explicit_current_color_still_checks_the_inherited_token_at_paint() {
    let mut harness = missing_ink(true, false);
    harness
        .app()
        .add_stylesheet(sheet(".reader { color: currentColor; }"));
    harness.frame();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the theme defines no color token named \"missing-in-author-scope\"")]
fn reading_a_missing_token_with_a_spring_still_checks_its_definition_scope() {
    let mut harness = missing_ink(true, false);
    harness.frame();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the theme defines no color token named \"missing-in-author-scope\"")]
fn a_style_reader_resolving_a_missing_token_still_checks_it_during_a_spring() {
    let mut harness = Harness::new(80.0, 50.0, 1.0, || {
        Element::new(StyleInk)
            .text_color(MISSING)
            .transition(Spring::SMOOTH)
    });
    harness.frame();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the theme defines no color token named \"missing-in-author-scope\"")]
fn an_inheriting_reader_checks_a_missing_token_even_when_magenta_has_not_changed() {
    let source = RwSignal::new(ColorValue::from(Color::rgb(255, 0, 255)));
    let input = source.clone();
    let mut harness = Harness::new(80.0, 50.0, 1.0, move || {
        panel()
            .text_color(move || input.get())
            .child(panel().child(Element::new(Ink).width(px(40.0)).height(px(40.0))))
    });
    harness.frame();
    assert_eq!(harness.pixel(10, 10), Some([255, 0, 255, 255]));
    source.set(MISSING.into());
    harness.frame();
}

#[test]
fn a_missing_token_is_provisional_until_an_inheriting_reader_paints() {
    for spring in [false, true] {
        let mut overridden = missing_ink(spring, true);
        overridden.frame();
        assert_eq!(overridden.pixel(10, 10), Some([0, 0, 255, 255]));
        let mut late = missing_ink(spring, false);
        late.app().bind_stylesheet(|| {
            Stylesheet::new().tokens(|tokens| {
                tokens.color(MISSING, BLUE);
            })
        });
        late.frame();
        assert_eq!(late.pixel(10, 10), Some([0, 0, 255, 255]));
    }
}

#[cfg(not(debug_assertions))]
#[test]
fn the_release_fallback_for_missing_text_tokens_is_magenta() {
    for spring in [false, true] {
        let mut harness = missing_ink(spring, false);
        harness.frame();
        assert_eq!(harness.pixel(10, 10), Some([255, 0, 255, 255]));
    }
}
