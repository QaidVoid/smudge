//! Whole-frame behavior of mounted text when the thread's fonts change.
//!
//! Every test installs a bundled-only text system first, so the layout never
//! depends on the fonts installed on the machine running the tests.

use std::rc::Rc;

use smudge_core::element::IntoElement;
use smudge_core::geometry::Rect;
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::RwSignal;
use smudge_core::style::Align;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{
    FontFamily, GenericFamily, LabelExt, RichTextExt, Span, SpanStyle, TextStyle, TextSystem,
    label, provide_text_style, rich_text, text_area, text_input,
};

/// The bundled monospace font, whose advances differ from the sans serif's.
const MONO: &[u8] = include_bytes!("../assets/fonts/NotoSansMono-Regular.ttf");

/// The generic family the tests move to another font.
fn sans() -> FontFamily<'static> {
    FontFamily::from(GenericFamily::SansSerif)
}

/// The absolute rectangles of every visible node, in paint order.
fn node_rects(harness: &mut Harness) -> Vec<Rect> {
    let mut rects = Vec::new();
    harness
        .app()
        .visit_nodes(|_depth, _name, rect| rects.push(rect));
    rects
}

/// Registers the monospace font again and makes it the first choice of sans
/// serif text.
fn switch_sans_to_mono() {
    TextSystem::with(|system| {
        let families = system.register_font(MONO).expect("the font registers");
        system
            .prefer_family(GenericFamily::SansSerif, &families[0])
            .expect("the family is known");
    });
}

#[test]
fn mounted_label_relays_out_with_a_registered_font() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 100.0, 1.0, || {
        panel()
            .align_items(Align::Start)
            .child(label("iiiiiiii").family(sans()))
    });
    harness.frame();
    let before = node_rects(&mut harness)[1];

    switch_sans_to_mono();

    assert!(harness.woken(), "a font change asks for a frame");
    let report = harness.frame();
    assert!(report.layout_ran, "a font change runs the layout pass");
    let after = node_rects(&mut harness)[1];
    assert!(
        after.width() > before.width() + 1.0,
        "narrow letters widen in the monospace font: {before:?} then {after:?}"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn mounted_rich_text_relays_out_with_a_registered_font() {
    TextSystem::bundled_only().install();
    let spans: Rc<[Span]> = Rc::from([Span::new("iiiiiiii", SpanStyle::default())]);
    let mut harness = Harness::new(400.0, 100.0, 1.0, move || {
        panel()
            .align_items(Align::Start)
            .child(rich_text(Rc::clone(&spans)).family(sans()))
    });
    harness.frame();
    let before = node_rects(&mut harness)[1];

    switch_sans_to_mono();
    harness.frame();

    let after = node_rects(&mut harness)[1];
    assert!(
        after.width() > before.width() + 1.0,
        "narrow letters widen in the monospace font: {before:?} then {after:?}"
    );
}

#[test]
fn frames_without_a_font_change_run_no_layout() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 100.0, 1.0, || {
        panel().align_items(Align::Start).child(label("Hello"))
    });
    harness.frame();

    for _ in 0..3 {
        assert!(!harness.woken(), "nothing asks for a frame");
        assert!(!harness.frame().layout_ran, "no frame runs the layout pass");
    }
}

#[test]
fn preferring_the_family_already_first_runs_no_layout() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 100.0, 1.0, || {
        panel()
            .align_items(Align::Start)
            .child(label("iiiiiiii").family(sans()))
    });
    switch_sans_to_mono();
    harness.frame();
    let first = TextSystem::with(|system| system.register_font(MONO).expect("the font registers"))
        .remove(0);
    harness.frame();

    TextSystem::with(|system| {
        system
            .prefer_family(GenericFamily::SansSerif, &first)
            .expect("the family is known");
    });

    assert!(!harness.woken(), "nothing asks for a frame");
    assert!(!harness.frame().layout_ran, "no frame runs the layout pass");
}

/// Mounts `build` under an ambient style of generic sans serif text.
fn sans_harness<E: IntoElement>(build: impl Fn() -> E + 'static) -> Harness {
    TextSystem::bundled_only().install();
    Harness::new(400.0, 200.0, 1.0, move || {
        provide_text_style(TextStyle {
            family: sans(),
            ..TextStyle::default()
        });
        build()
    })
}

/// Runs a frame and answers how far apart the first and last glyph it
/// painted lie.
fn glyph_span(harness: &mut Harness) -> f32 {
    let xs: Vec<f32> = harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs(run)) => Some(run.glyphs.iter().map(|glyph| glyph.x)),
            _ => None,
        })
        .flatten()
        .collect();
    let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
    let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    max - min
}

/// Checks that the field `harness` mounted draws its text wider once sans
/// serif moves to the monospace font, in the frame the change asks for.
fn assert_widens_after_font_change(mut harness: Harness) {
    let before = glyph_span(&mut harness);

    switch_sans_to_mono();

    assert!(harness.woken(), "a font change asks for a frame");
    let after = glyph_span(&mut harness);
    assert!(
        after > before + 1.0,
        "narrow letters widen in the monospace font: {before} then {after}"
    );
}

#[test]
fn mounted_text_input_relays_out_with_a_registered_font() {
    assert_widens_after_font_change(sans_harness(|| {
        text_input(RwSignal::new("iiiiiiii".to_owned()))
    }));
}

#[test]
fn mounted_text_area_relays_out_with_a_registered_font() {
    assert_widens_after_font_change(sans_harness(|| {
        text_area(RwSignal::new("iiiiiiii".to_owned()))
    }));
}
