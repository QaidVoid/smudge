//! Behavior tests for the label's measure cache.
//!
//! Every test installs a bundled-only system first, so no layout depends on
//! the fonts installed on the machine running the tests.

use std::cell::RefCell;

use smudge_core::geometry::{Rect, Size};
use smudge_core::paint::PaintOp;
use smudge_core::paint::PositionedGlyph;
use smudge_core::style::{ComputedText, FontFamily, Style, TextAlign};
use smudge_core::theme::Theme;
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Widget};

use crate::label::{Label, set_max_lines, set_text};
use crate::layout::{SHAPES, TextLayout};
use crate::style::TextStyle;
use crate::system::TextSystem;

/// Text that wraps onto several lines at the widths the tests offer.
const TEXT: &str = "several words that wrap onto more than one line";

/// Returns a measure call that offers `width` and no fixed size.
fn offer(width: AvailableSpace) -> MeasureInput {
    MeasureInput {
        known_width: None,
        known_height: None,
        available_width: width,
        available_height: AvailableSpace::MaxContent,
        scale: 1.0,
    }
}

/// Returns the paint operations in a fixed synthetic content box.
fn painted_ops(label: &Label) -> Vec<PaintOp> {
    let style = Style::default();
    let theme = Theme::light();
    let rect = Rect::new(0.0, 0.0, 400.0, 200.0);
    let externals = RefCell::default();
    let cx = PaintCx::synthetic(rect, rect, &style, &theme, 0.0, false, &externals);
    let mut ops = Vec::new();
    label.paint(&cx, &mut ops);
    ops
}

/// Returns the glyph ids and positions `label` paints, in paint order.
fn painted_glyphs(label: &Label) -> Vec<(u32, f32, f32)> {
    painted_ops(label)
        .iter()
        .filter_map(|op| match op {
            PaintOp::Glyphs { origin, run, .. } => Some((origin, run)),
            _ => None,
        })
        .flat_map(|(origin, run)| {
            let placed =
                |glyph: &PositionedGlyph| (glyph.id, origin.x + glyph.x, origin.y + glyph.y);
            run.glyphs.iter().map(placed)
        })
        .collect()
}

#[test]
fn a_min_content_measure_leaves_the_painted_lines_alone() {
    TextSystem::bundled_only().install();
    let mut measured = Label::new(TEXT.to_owned());
    let size = measured.measure(offer(AvailableSpace::Definite(150.0)));
    measured.measure(offer(AvailableSpace::MinContent));
    let mut reference = Label::new(TEXT.to_owned());
    let reference_size = reference.measure(offer(AvailableSpace::Definite(150.0)));

    assert_eq!(size, reference_size);
    assert_eq!(painted_glyphs(&measured), painted_glyphs(&reference));
}

#[test]
fn measuring_at_several_widths_paints_the_last_one() {
    TextSystem::bundled_only().install();
    let mut measured = Label::new(TEXT.to_owned());
    for width in [
        AvailableSpace::MaxContent,
        AvailableSpace::Definite(60.0),
        AvailableSpace::MinContent,
        AvailableSpace::Definite(300.0),
        AvailableSpace::Definite(120.0),
    ] {
        measured.measure(offer(width));
    }
    let mut reference = Label::new(TEXT.to_owned());
    reference.measure(offer(AvailableSpace::Definite(120.0)));

    assert_eq!(painted_glyphs(&measured), painted_glyphs(&reference));
}

/// Measures `label` the way a layout pass does, at a definite width, at min
/// content and at the definite width again, and returns both answers.
fn measure_pass(label: &mut Label) -> (Option<Size>, Option<Size>) {
    label.measure(offer(AvailableSpace::Definite(150.0)));
    let min = label.measure(offer(AvailableSpace::MinContent));
    let size = label.measure(offer(AvailableSpace::Definite(150.0)));
    (size, min)
}

#[test]
fn a_text_change_measures_and_paints_the_new_text() {
    TextSystem::bundled_only().install();
    let mut changed = Label::new(TEXT.to_owned());
    measure_pass(&mut changed);
    set_text(
        &mut changed,
        String::from("a different and much shorter text"),
    );
    let answers = measure_pass(&mut changed);
    let mut fresh = Label::new(String::from("a different and much shorter text"));
    let fresh_answers = measure_pass(&mut fresh);

    assert_eq!(answers, fresh_answers);
    assert_eq!(painted_glyphs(&changed), painted_glyphs(&fresh));
}

#[test]
fn a_style_change_measures_and_paints_the_new_style() {
    TextSystem::bundled_only().install();
    let mut changed = Label::new(TEXT.to_owned());
    measure_pass(&mut changed);
    let text = ComputedText {
        size: 22.0,
        ..ComputedText::default()
    };
    changed.text_changed(&text);
    let answers = measure_pass(&mut changed);
    let mut fresh = Label::new(TEXT.to_owned());
    fresh.text_changed(&text);
    let fresh_answers = measure_pass(&mut fresh);

    assert_eq!(answers, fresh_answers);
    assert_eq!(painted_glyphs(&changed), painted_glyphs(&fresh));
}

/// The glyph identifier the font maps the horizontal ellipsis to, shaped
/// with the same default style the tests lay out with.
fn ellipsis_glyph_id() -> u32 {
    let style = TextStyle::default();
    let ellipsis = TextLayout::new("\u{2026}", &style, None);
    let runs = ellipsis.paint_runs();
    runs[0].glyphs[0].id
}

/// A label capped to one line paints the ellipsis after the kept glyphs,
/// reports a single line's height, and still fits the offered width.
#[test]
fn a_cap_of_one_line_paints_the_ellipsis_and_reports_one_line() {
    TextSystem::bundled_only().install();
    let mut capped = Label::new(TEXT.to_owned());
    set_max_lines(&mut capped, Some(1));
    let (size, _) = measure_pass(&mut capped);
    let size = size.expect("the label measures at a definite width");

    let glyphs = painted_glyphs(&capped);
    assert!(!glyphs.is_empty());
    assert_eq!(glyphs.last().unwrap().0, ellipsis_glyph_id());
    // A single line's height is exact: parley accumulates the height in f64
    // and this reports one line, so a fresh one-line layout matches bit for
    // bit.
    let one_line = TextLayout::new("one line", &TextStyle::default(), None).size();
    assert_eq!(size.height, one_line.height);
    assert!(size.width <= 150.0);
}

/// The accessible value keeps the full text when the label is capped.
#[test]
fn the_accessible_value_keeps_the_full_text_when_capped() {
    TextSystem::bundled_only().install();
    let mut capped = Label::new(TEXT.to_owned());
    set_max_lines(&mut capped, Some(1));
    measure_pass(&mut capped);

    let semantics = capped.semantics().expect("the label is accessible");
    assert_eq!(semantics.value.as_deref(), Some(TEXT));
}

/// A cap without a width limit leaves the single line whole, since nothing
/// is dropped and no ellipsis is cut.
#[test]
fn a_cap_without_a_width_limit_shows_the_whole_line() {
    TextSystem::bundled_only().install();
    let mut capped = Label::new(TEXT.to_owned());
    set_max_lines(&mut capped, Some(1));
    let size = capped
        .measure(offer(AvailableSpace::MaxContent))
        .expect("the label measures at max content");

    let mut whole = Label::new(TEXT.to_owned());
    let whole_size = whole
        .measure(offer(AvailableSpace::MaxContent))
        .expect("the label measures at max content");

    assert_eq!(size, whole_size);
    assert_eq!(painted_glyphs(&capped), painted_glyphs(&whole));
}

/// Raising the cap lays the dropped lines back in.
#[test]
fn raising_the_cap_relays_the_label_out() {
    TextSystem::bundled_only().install();
    let mut capped = Label::new(TEXT.to_owned());
    set_max_lines(&mut capped, Some(1));
    let (capped_size, _) = measure_pass(&mut capped);
    set_max_lines(&mut capped, None);
    let (raised_size, _) = measure_pass(&mut capped);
    let mut whole = Label::new(TEXT.to_owned());
    let (whole_size, _) = measure_pass(&mut whole);

    assert!(capped_size.unwrap().height < whole_size.unwrap().height);
    assert_eq!(raised_size, whole_size);
    assert_eq!(painted_glyphs(&capped), painted_glyphs(&whole));
}

/// A cap of zero measures nothing and paints nothing.
#[test]
fn a_cap_of_zero_reports_an_empty_label() {
    TextSystem::bundled_only().install();
    let mut capped = Label::new(TEXT.to_owned());
    set_max_lines(&mut capped, Some(0));
    let (size, _) = measure_pass(&mut capped);
    let size = size.expect("the label measures at a definite width");

    assert_eq!(size.height, 0.0);
    assert!(painted_glyphs(&capped).is_empty());
}

/// A cap of two or more keeps the full text's min-content height, since
/// min-content answers what the text needs rather than what the cap shows.
#[test]
fn a_capped_labels_min_content_keeps_the_full_height() {
    TextSystem::bundled_only().install();
    let mut capped = Label::new(TEXT.to_owned());
    set_max_lines(&mut capped, Some(2));
    let capped_min = capped.measure(offer(AvailableSpace::MinContent));
    let mut whole = Label::new(TEXT.to_owned());
    let whole_min = whole.measure(offer(AvailableSpace::MinContent));

    assert_eq!(capped_min, whole_min);
    let (shown, _) = measure_pass(&mut capped);
    assert!(shown.unwrap().height < whole_min.unwrap().height);
}

/// A label capped to one line can narrow to its ellipsis, so a row can
/// shrink it past its longest word, and reports one line of height.
#[test]
fn a_one_line_cap_narrows_to_about_one_ellipsis() {
    TextSystem::bundled_only().install();
    let mut capped = Label::new(String::from("extraordinarily wide words"));
    set_max_lines(&mut capped, Some(1));
    let min = capped
        .measure(offer(AvailableSpace::MinContent))
        .expect("the label measures at min content");

    let style = TextStyle::default();
    let ellipsis = TextLayout::new("\u{2026}", &style, None).size();
    assert!(min.width > 0.0);
    assert!(
        min.width <= ellipsis.width + 0.01,
        "min-content width {} is wider than one ellipsis, {}",
        min.width,
        ellipsis.width
    );
    assert_eq!(min.height, ellipsis.height);
}

/// Narrowing a capped label and changing its cap re-break the shaped text
/// and never shape it again.
#[test]
fn narrowing_or_recapping_a_label_never_reshapes_it() {
    TextSystem::bundled_only().install();
    let mut capped = Label::new(TEXT.to_owned());
    set_max_lines(&mut capped, Some(1));
    measure_pass(&mut capped);

    let shapes = SHAPES.with(|shapes| shapes.get());
    for width in [120.0, 90.0, 60.0] {
        capped.measure(offer(AvailableSpace::Definite(width)));
    }
    capped.measure(offer(AvailableSpace::MinContent));
    set_max_lines(&mut capped, Some(2));
    measure_pass(&mut capped);
    set_max_lines(&mut capped, None);
    measure_pass(&mut capped);
    set_max_lines(&mut capped, Some(1));
    let answers = measure_pass(&mut capped);
    assert_eq!(
        SHAPES.with(|shapes| shapes.get()),
        shapes,
        "nothing reshaped"
    );

    let mut fresh = Label::new(TEXT.to_owned());
    set_max_lines(&mut fresh, Some(1));
    let fresh_answers = measure_pass(&mut fresh);
    assert_eq!(answers, fresh_answers);
    assert_eq!(painted_glyphs(&capped), painted_glyphs(&fresh));
}

#[test]
fn a_selectable_label_hides_invalidated_geometry_until_measurement() {
    TextSystem::bundled_only().install();
    let mut label = Label::new(TEXT.to_owned());
    let shared = std::rc::Rc::new(std::cell::RefCell::default());
    super::share_layout(
        &mut label,
        (
            shared.clone(),
            crate::selection::BlockReveal::new(smudge_core::reactive::RwSignal::new(None)),
        ),
    );
    measure_pass(&mut label);
    assert!(shared.borrow().as_ref().is_some());
    assert!(!painted_glyphs(&label).is_empty());

    let replacement = "new words for a label that still wraps at this width";
    set_text(&mut label, replacement.to_owned());
    assert!(shared.borrow().as_ref().is_none());
    assert!(painted_glyphs(&label).is_empty());
    let semantics = label.semantics().expect("a label reports text semantics");
    assert_eq!(semantics.value.as_deref(), Some(replacement));
    assert!(semantics.text_runs.is_empty());

    let answers = measure_pass(&mut label);
    let mut fresh = Label::new(replacement.to_owned());
    assert_eq!(answers, measure_pass(&mut fresh));
    assert_eq!(painted_glyphs(&label), painted_glyphs(&fresh));
    let cache = shared.borrow();
    let layout = cache
        .as_ref()
        .expect("selection can read the measured text");
    assert_eq!(layout.layout.text_len(), replacement.len());
}

#[test]
fn shortening_text_releases_the_old_buffers() {
    TextSystem::bundled_only().install();
    let mut label = Label::new("word ".repeat(128));
    measure_pass(&mut label);

    set_text(&mut label, "read ".repeat(128));
    label
        .layout
        .with_mut(|cache| assert!(cache.storage.is_some()));
    measure_pass(&mut label);

    let shorter = "read ".repeat(127);
    set_text(&mut label, shorter.clone());
    label
        .layout
        .with_mut(|cache| assert!(cache.storage.is_none()));
    let mut fresh = Label::new(shorter);
    assert_eq!(measure_pass(&mut label), measure_pass(&mut fresh));
    assert_eq!(painted_glyphs(&label), painted_glyphs(&fresh));
}

const WORDS_ONLY: &[u8] = include_bytes!("../tests/assets/SmudgeWordsOnly.ttf");
const FULL_STOP_ONLY: &[u8] = include_bytes!("../tests/assets/SmudgeFullStopOnly.ttf");

/// Install only the sparse fixtures. No host or bundled font may make this
/// fallback pass by supplying an ellipsis or a full stop of its own.
fn install_sparse_marker_fonts(with_dots: bool) {
    let mut system = TextSystem::bundled_only();
    system.fonts.collection = fontique::Collection::new(fontique::CollectionOptions {
        shared: false,
        system_fonts: false,
    });
    system
        .register_font(WORDS_ONLY)
        .expect("the sparse main font registers");
    if with_dots {
        system
            .register_font(FULL_STOP_ONLY)
            .expect("the full-stop fallback registers");
    }
    system.install();
}

fn sparse_marker_label() -> Label {
    let mut label = Label::new(TEXT.to_owned());
    label.text_changed(&ComputedText {
        family: Some(FontFamily::named("Smudge Words Only").into()),
        ..ComputedText::default()
    });
    set_max_lines(&mut label, Some(1));
    measure_pass(&mut label);
    label
}

#[test]
fn a_truncated_label_searches_the_full_chain_for_three_full_stops() {
    use skrifa::MetadataProvider;
    install_sparse_marker_fonts(true);
    let label = sparse_marker_label();
    let ops = painted_ops(&label);
    let Some(PaintOp::Glyphs { run: marker, .. }) = ops
        .iter()
        .rev()
        .find(|op| matches!(op, PaintOp::Glyphs { .. }))
    else {
        panic!("the truncated label paints its text");
    };
    assert!(
        marker.font.data.as_ref().as_ref() == FULL_STOP_ONLY,
        "the marker comes from the full-stop fallback"
    );
    let font = skrifa::FontRef::new(FULL_STOP_ONLY).expect("the fallback face parses");
    let dot = font
        .charmap()
        .map('.')
        .expect("the fallback maps a full stop")
        .to_u32();
    assert_eq!(
        marker.glyphs.iter().map(|g| g.id).collect::<Vec<_>>(),
        [dot; 3]
    );
    assert!(marker.glyphs.windows(2).all(|pair| pair[0].x < pair[1].x));
}

#[test]
fn a_truncated_label_paints_no_marker_when_no_loaded_face_maps_either() {
    install_sparse_marker_fonts(false);
    let label = sparse_marker_label();
    let ops = painted_ops(&label);
    let mut glyph_count = 0;
    for op in ops {
        if let PaintOp::Glyphs { run, .. } = op {
            assert!(run.font.data.as_ref().as_ref() == WORDS_ONLY);
            assert!(
                run.glyphs.iter().all(|g| g.id != 0),
                "no missing-character marker"
            );
            glyph_count += run.glyphs.len();
        }
    }
    assert!(
        glyph_count > 0 && glyph_count < TEXT.len(),
        "visible text is still truncated"
    );
}

#[test]
fn a_late_registered_font_can_supply_a_previously_missing_marker() {
    install_sparse_marker_fonts(false);
    let _before = sparse_marker_label();
    TextSystem::with(|system| {
        system
            .register_font(FULL_STOP_ONLY)
            .expect("the fallback now registers")
    });
    let label = sparse_marker_label();
    let ops = painted_ops(&label);
    let Some(PaintOp::Glyphs { run: marker, .. }) = ops
        .iter()
        .rev()
        .find(|op| matches!(op, PaintOp::Glyphs { .. }))
    else {
        panic!("the measured label has a glyph run");
    };
    assert!(
        marker.font.data.as_ref().as_ref() == FULL_STOP_ONLY,
        "late registration supplies the marker"
    );
}

#[test]
fn a_non_default_face_can_supply_the_marker_when_its_family_default_lacks_it() {
    install_sparse_marker_fonts(false);
    let default = include_bytes!("../tests/assets/SmudgeStyledMarkRegular.ttf");
    let bold = include_bytes!("../tests/assets/SmudgeStyledMarkBold.ttf");
    TextSystem::with(|system| {
        system
            .register_font(default)
            .expect("regular face registers");
        system.register_font(bold).expect("bold face registers");
        let family = system
            .fonts
            .collection
            .family_by_name("Smudge Styled Mark")
            .expect("one family holds both faces");
        assert_eq!(family.fonts().len(), 2);
        assert_eq!(
            family
                .default_font()
                .expect("family has a default")
                .weight(),
            parley::FontWeight::NORMAL
        );
    });
    let mut label = sparse_marker_label();
    for italic in [false, true] {
        label.text_changed(&ComputedText {
            family: Some(FontFamily::named("Smudge Words Only").into()),
            italic,
            ..ComputedText::default()
        });
        measure_pass(&mut label);
        let ops = painted_ops(&label);
        let Some(PaintOp::Glyphs { run: marker, .. }) = ops
            .iter()
            .rev()
            .find(|op| matches!(op, PaintOp::Glyphs { .. }))
        else {
            panic!("the measured label has a glyph run");
        };
        assert!(
            marker.font.data.as_ref().as_ref() == bold,
            "the non-default face supplies the marker"
        );
        assert_eq!(marker.skew, if italic { 14.0 } else { 0.0 });
    }
}

/// Labels with `text` as cells differ: plain, narrow, centered, and cut to one
/// or two lines, with the width each is offered.
fn cells(text: &str) -> Vec<(Label, f32)> {
    [
        (400.0, TextAlign::Start, None),
        (60.0, TextAlign::Start, None),
        (400.0, TextAlign::Center, None),
        (60.0, TextAlign::Start, Some(1)),
        (400.0, TextAlign::End, Some(1)),
        (120.0, TextAlign::Start, Some(2)),
    ]
    .into_iter()
    .map(|(width, align, max_lines)| {
        let mut label = Label::new(text.to_owned());
        label.align = align;
        set_max_lines(&mut label, max_lines);
        (label, width)
    })
    .collect()
}

/// The sizes a layout asks a cell for, at its width and at min content.
fn cell_sizes((label, width): &mut (Label, f32)) -> [Option<Size>; 3] {
    [
        AvailableSpace::MaxContent,
        AvailableSpace::MinContent,
        AvailableSpace::Definite(*width),
    ]
    .map(|space| label.measure(offer(space)))
}

#[test]
fn labels_with_one_text_measure_and_paint_as_each_does_alone() {
    for text in [TEXT, "a line\nand another"] {
        let alone: Vec<_> = (0..cells(text).len())
            .map(|at| {
                TextSystem::bundled_only().install();
                let mut cell = cells(text).swap_remove(at);
                (cell_sizes(&mut cell), painted_glyphs(&cell.0))
            })
            .collect();
        TextSystem::bundled_only().install();
        let mut together: Vec<_> = (0..4).flat_map(|_| cells(text)).collect();
        let sizes: Vec<_> = together.iter_mut().map(cell_sizes).collect();
        for (at, (label, _)) in together.iter().enumerate() {
            let (alone_sizes, alone_glyphs) = &alone[at % alone.len()];
            assert_eq!(sizes[at], *alone_sizes, "cell {at} of {text:?}");
            assert_eq!(
                painted_glyphs(label),
                *alone_glyphs,
                "cell {at} of {text:?}"
            );
        }
    }
}

#[test]
fn a_text_that_repeats_is_shaped_no_more() {
    TextSystem::bundled_only().install();
    let mut labels: Vec<_> = (0..6).map(|_| Label::new("42".to_owned())).collect();
    let mut shapes = Vec::new();
    for label in &mut labels {
        let before = SHAPES.with(|shapes| shapes.get());
        measure_pass(label);
        shapes.push(SHAPES.with(|shapes| shapes.get()) - before);
    }
    assert_eq!(shapes, [1, 1, 0, 0, 0, 0]);

    set_text(&mut labels[5], "43".to_owned());
    measure_pass(&mut labels[5]);
    let mut other = Label::new("43".to_owned());
    measure_pass(&mut other);
    assert_eq!(painted_glyphs(&labels[5]), painted_glyphs(&other));
    assert_ne!(painted_glyphs(&labels[4]), painted_glyphs(&other));
}
