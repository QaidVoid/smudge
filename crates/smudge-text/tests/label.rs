//! Whole-frame behavior of the label widget, driven through the headless
//! harness.
//!
//! Every test installs a bundled-only text system first, so the layout never
//! depends on the fonts installed on the machine running the tests.

use smudge_core::element::show;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*, signal_local};
use smudge_core::style::{Align, Length, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorScheme;
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{LabelExt, TextSystem, label};

/// The absolute rectangles of every visible node, in paint order.
fn node_rects(harness: &mut Harness) -> Vec<Rect> {
    let mut rects = Vec::new();
    harness
        .app()
        .visit_nodes(|_depth, _name, rect| rects.push(rect));
    rects
}

#[test]
fn text_color_change_repaints_without_layout() {
    TextSystem::bundled_only().install();
    let (color, set_color) = signal_local(Color::BLACK);
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        label("Hello").text_color(move || color.get().into())
    });
    harness.frame();

    set_color.set(Color::rgb(180, 30, 30));
    let report = harness.frame();

    assert!(
        !report.layout_ran,
        "a color change must not run the layout pass"
    );
    assert_eq!(report.nodes_painted, 1, "only the label repaints");
    harness.assert_matches_full_repaint();
}

#[test]
fn longer_text_relays_out_and_moves_following_sibling() {
    TextSystem::bundled_only().install();
    let (text, set_text) = signal_local("Hi".to_owned());
    let mut harness = Harness::new(320.0, 100.0, 1.0, move || {
        panel().child(label(move || text.get())).child(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .background(Color::BLACK),
        )
    });
    harness.frame();
    let before = node_rects(&mut harness);

    set_text.set("Hello, longer world".to_owned());
    let report = harness.frame();
    let after = node_rects(&mut harness);

    assert!(report.layout_ran, "a longer text must run the layout pass");
    assert!(
        after[1].width() > before[1].width(),
        "the label grows wider, found {} then {}",
        before[1].width(),
        after[1].width()
    );
    assert_eq!(
        after[2].x0, after[1].x1,
        "the sibling starts where the label ends"
    );
    assert!(
        after[2].x0 > before[2].x0,
        "the sibling moves right, found {} then {}",
        before[2].x0,
        after[2].x0
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn equal_text_write_changes_nothing() {
    TextSystem::bundled_only().install();
    let (text, set_text) = signal_local("Same".to_owned());
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || label(move || text.get()));
    harness.frame();

    set_text.set("Same".to_owned());
    let report = harness.frame();

    assert!(
        !report.layout_ran,
        "an equal text must not run the layout pass"
    );
    assert_eq!(report.nodes_painted, 0, "an equal text repaints nothing");
    assert!(report.damage.is_empty(), "an equal text damages nothing");
}

#[test]
fn label_wraps_in_narrow_column_and_grows_taller() {
    TextSystem::bundled_only().install();
    let long = "the quick brown fox jumps over the lazy dog again and again";
    // The root is sized to the viewport, so the narrow column is a child of it.
    let (width, set_width) = signal_local(100.0);
    let mut narrow = Harness::new(320.0, 240.0, 1.0, move || {
        panel().child(
            panel()
                .column()
                .width(move || px(width.get()))
                .child(label(long)),
        )
    });
    let mut wide = Harness::new(320.0, 240.0, 1.0, || {
        panel().child(panel().column().child(label("Hi")))
    });
    narrow.frame();
    wide.frame();

    let narrow_rects = node_rects(&mut narrow);
    let wide_rects = node_rects(&mut wide);
    let one_line = wide_rects[2].height();
    let wrapped = narrow_rects[2].height();

    assert_eq!(
        narrow_rects[2].width(),
        100.0,
        "the column stretches the label to its own width"
    );
    assert!(
        wrapped >= 2.0 * one_line,
        "the text wraps onto several lines, found height {wrapped} against \
         one line of height {one_line}"
    );

    set_width.set(60.0);
    narrow.frame();
    let tighter = node_rects(&mut narrow)[2].height();

    assert!(
        tighter > wrapped,
        "a narrower column wraps onto more lines, found height {tighter} \
         against {wrapped}"
    );
    narrow.assert_matches_full_repaint();
}

#[test]
fn label_repaints_at_its_new_position_when_a_sibling_grows() {
    TextSystem::bundled_only().install();
    let (width, set_width) = signal_local(20.0);
    let mut harness = Harness::new(320.0, 100.0, 1.0, move || {
        panel()
            .child(
                panel()
                    .width(move || px(width.get()))
                    .height(px(20.0))
                    .background(Color::BLACK),
            )
            .child(label("moved"))
    });
    harness.frame();

    set_width.set(80.0);
    harness.frame();

    let rects = node_rects(&mut harness);
    assert_eq!(rects[2].x0, 80.0, "the label sits after the grown sibling");
    harness.assert_matches_full_repaint();
}

#[test]
fn label_inherits_unless_it_sets_its_own_size() {
    TextSystem::bundled_only().install();
    let mut big = Harness::new(320.0, 240.0, 1.0, || {
        panel().column().font_size(30.0).child(label("Hi"))
    });
    let mut small = Harness::new(320.0, 240.0, 1.0, || {
        panel()
            .column()
            .font_size(30.0)
            .child(label("Hi").font_size(10.0))
    });
    let mut plain = Harness::new(320.0, 240.0, 1.0, || panel().column().child(label("Hi")));
    big.frame();
    small.frame();
    plain.frame();

    let big_height = node_rects(&mut big)[1].height();
    let small_height = node_rects(&mut small)[1].height();
    let plain_height = node_rects(&mut plain)[1].height();

    assert!(
        big_height > plain_height,
        "the inherited size applies when no builder sets one, found {big_height} \
         against {plain_height}"
    );
    assert!(
        small_height < plain_height,
        "an explicit size wins over the inherited one, found {small_height} \
         against {plain_height}"
    );
}

#[test]
fn a_label_in_a_row_too_narrow_for_it_wraps_and_leaves_its_sibling_room() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 200.0, 1.0, || {
        panel().align_items(Align::Start).child(
            panel()
                .row()
                .width(px(120.0))
                .child(panel().width(px(30.0)).height(px(10.0)))
                .child(label("several words of text here")),
        )
    });
    harness.frame();

    let rects = node_rects(&mut harness);
    let (row, sibling, text) = (rects[1], rects[2], rects[3]);
    assert!(
        text.x1 <= row.x1,
        "the label stays inside its row, not {text:?} in {row:?}"
    );
    assert!(
        text.height() > 20.0,
        "the label wraps onto more than one line, not {text:?}"
    );
    assert!(
        sibling.width() > 0.0,
        "the sibling keeps part of its width, not {sibling:?}"
    );
}

#[test]
fn a_theme_switch_repaints_a_label_whose_text_color_is_a_token() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(200.0, 100.0, 1.0, || {
        label("Hello").text_color(ColorToken::TEXT)
    });
    harness.frame();

    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    let report = harness.frame();

    assert_eq!(
        report.nodes_painted, 1,
        "the token-using label repaints on a theme switch"
    );
    assert!(!report.layout_ran, "a color change never lays out again");

    let mut expected = Harness::new(200.0, 100.0, 1.0, || {
        label("Hello").text_color(Theme::dark().color(ColorToken::TEXT))
    });
    expected.frame();
    harness.assert_matches(&expected);
}

#[test]
fn a_default_label_paints_with_the_theme_s_text_color() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(200.0, 100.0, 1.0, || label("Hello"));
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.frame();

    let mut expected = Harness::new(200.0, 100.0, 1.0, || {
        label("Hello").text_color(Theme::dark().color(ColorToken::TEXT))
    });
    expected.frame();
    harness.assert_matches(&expected);
}

#[test]
fn a_theme_switch_repaints_a_default_label_and_damages_it() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(200.0, 100.0, 1.0, || label("Hello"));
    harness.frame();

    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    let report = harness.frame();

    assert_eq!(
        report.nodes_painted, 1,
        "the default label follows the theme's text token, so it repaints"
    );
    assert!(!report.layout_ran, "a color change never lays out again");
    assert!(
        !report.damage.is_empty(),
        "the switch damages the label's area"
    );

    let mut expected = Harness::new(200.0, 100.0, 1.0, || {
        label("Hello").text_color(Theme::dark().color(ColorToken::TEXT))
    });
    expected.frame();
    harness.assert_matches(&expected);
}

#[test]
fn a_label_with_a_literal_text_color_ignores_a_theme_switch() {
    TextSystem::bundled_only().install();
    const LITERAL: Color = Color::rgb(10, 20, 30);
    let mut harness = Harness::new(200.0, 100.0, 1.0, || label("Hello").text_color(LITERAL));
    harness.frame();

    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    let report = harness.frame();

    assert_eq!(
        report.nodes_painted, 0,
        "a literal color consults no token, so nothing repaints"
    );
    assert!(
        report.damage.is_empty(),
        "a theme switch that the label ignores damages nothing"
    );

    let mut expected = Harness::new(200.0, 100.0, 1.0, || label("Hello").text_color(LITERAL));
    expected.frame();
    harness.assert_matches(&expected);
}

#[test]
fn a_fixed_font_size_after_a_bound_one_wins() {
    TextSystem::bundled_only().install();
    let (size, set_size) = signal_local(40.0f32);
    let mut replaced = Harness::new(320.0, 240.0, 1.0, move || {
        panel()
            .column()
            .child(label("Hi").font_size(move || size.get()).font_size(10.0))
    });
    let mut fixed = Harness::new(320.0, 240.0, 1.0, || {
        panel().column().child(label("Hi").font_size(10.0))
    });
    replaced.frame();
    fixed.frame();
    set_size.set(60.0);
    replaced.frame();

    assert_eq!(
        node_rects(&mut replaced)[1].height(),
        node_rects(&mut fixed)[1].height(),
        "the later fixed size replaced the earlier binding"
    );
}

#[test]
fn padding_places_the_text_inside_the_label() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(240.0, 100.0, 1.0, || {
        panel().child(label("Padded").padding_xy(Size {
            width: 40.0,
            height: 20.0,
        }))
    });
    harness.frame();

    let ink = harness.ink_bounds().expect("the label draws its text");
    assert!(
        ink.x0 >= 40.0 && ink.y0 >= 20.0,
        "the text starts inside the padding, at {ink:?}"
    );
}

#[test]
fn a_label_reports_its_wrapped_lines_where_it_draws_them() {
    TextSystem::bundled_only().install();
    let text = "several words that wrap onto more than one line";
    let mut harness = Harness::new(400.0, 200.0, 1.0, move || {
        panel()
            .padding(px(12.0))
            .child(label(text).width(px(120.0)))
    });
    harness.frame();
    let node = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::Label)
        .expect("the label projects");
    assert!(node.text_runs.len() > 1, "a run per wrapped line");
    let joined: String = node.text_runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(joined, text);
    for run in &node.text_runs {
        assert!(
            node.bounds.x0 == 12.0
                && run.bounds.x0 >= node.bounds.x0 - 0.01
                && run.bounds.y0 >= node.bounds.y0 - 0.01
                && run.bounds.x1 <= node.bounds.x1 + 0.01
                && run.bounds.y1 <= node.bounds.y1 + 0.01,
            "{:?} sits in the label's box {:?}",
            run.bounds,
            node.bounds
        );
    }
}

/// Mounts a row of a bound label and a box, and draws it.
fn row_of_label(text: &'static str) -> (Harness, smudge_core::reactive::WriteSignal<String>) {
    TextSystem::bundled_only().install();
    let (text, set_text) = signal_local(text.to_owned());
    let mut harness = Harness::new(320.0, 100.0, 1.0, move || {
        panel()
            .child(label(move || text.get()))
            .child(panel().width(px(40.0)).height(px(20.0)))
    });
    harness.frame();
    (harness, set_text)
}

#[test]
fn a_text_of_the_same_size_skips_layout_and_shows() {
    let (mut harness, set_text) = row_of_label("12");
    set_text.set("34".to_owned());
    let report = harness.frame();
    assert!(!report.layout_ran, "the digits are all as wide");
    let (mut fresh, _) = row_of_label("34");
    harness.assert_matches(&fresh);
    harness.assert_matches_full_repaint();
    assert_eq!(
        harness.app().semantics_nodes(),
        fresh.app().semantics_nodes()
    );
}

#[test]
fn a_text_of_another_size_lays_its_siblings_out() {
    let (mut harness, set_text) = row_of_label("1");
    let before = node_rects(&mut harness);
    set_text.set("111".to_owned());
    assert!(harness.frame().layout_ran);
    let after = node_rects(&mut harness);
    assert!(after[2].x0 > before[2].x0, "the box moves right");
    harness.assert_matches(&row_of_label("111").0);
}

#[test]
fn a_label_wraps_like_a_new_one_after_the_window_changes_its_width_in_steps() {
    TextSystem::bundled_only().install();
    let row = |width: f32, long: &'static str| {
        Harness::new(width, 140.0, 1.0, || {
            let row = panel()
                .child(label("1 234 567"))
                .child(panel().width(px(30.0)))
                .child(label(long))
                .child(panel().width(px(30.0)));
            panel().column().child(row)
        })
    };
    let lines = |harness: &mut Harness| -> Vec<String> {
        let nodes = harness.app().semantics_nodes().into_iter();
        let runs = nodes.flat_map(|node| node.text_runs);
        runs.map(|run| run.text).collect()
    };
    for long in ["111 111 111 111 111", "7 654 321"] {
        let mut resized = row(200.0, long);
        resized.frame();
        let jumps = [60, 199, 45, 198];
        for width in jumps.into_iter().chain((40..200).rev()).chain(41..=200) {
            let width = width as f32;
            let app = resized.app();
            app.set_viewport(Size::new(width, 140.0), 1.0);
            resized.frame();
            let mut fresh = row(width, long);
            fresh.frame();
            assert_eq!(lines(&mut resized), lines(&mut fresh), "at {width}");
        }
    }
}

#[test]
fn a_label_that_fits_one_line_again_repaints_in_the_same_rectangle() {
    let scene = |crowded: bool| {
        TextSystem::bundled_only().install();
        let crowded = RwSignal::new(crowded);
        let shown = crowded.clone();
        let harness = Harness::new(120.0, 60.0, 1.0, move || {
            let shown = shown.clone();
            let row = panel()
                .row()
                .width(px(96.8))
                .height(px(12.0))
                .child(label("a longer one"))
                .child(show(
                    move || shown.get(),
                    || panel().width(px(14.0)).height(px(10.0)).shrink(0.0),
                ));
            panel().child(row)
        });
        (harness, crowded)
    };
    let (mut harness, crowded) = scene(true);
    harness.frame();
    for now in [false, true, false] {
        let before = node_rects(&mut harness);
        crowded.set(now);
        harness.frame();
        assert_eq!(node_rects(&mut harness)[2], before[2]);
        let (mut fresh, _) = scene(now);
        fresh.frame();
        harness.assert_matches(&fresh);
    }
}

/// The filled rectangles of a frame with their colors.
fn lines(harness: &mut Harness) -> Vec<(Rect, Color)> {
    let list = harness.app().frame().list;
    let line = |item: &DisplayItem| match item {
        DisplayItem::Op(PaintOp::FillRect { rect, brush, .. }) => Some((*rect, brush.color()?)),
        _ => None,
    };
    list.items().iter().filter_map(line).collect()
}

#[test]
fn lines_under_and_through_a_label_repaint_it_without_layout() {
    TextSystem::bundled_only().install();
    let css = RwSignal::new(String::new());
    let read = css.clone();
    let mut harness = Harness::new(200.0, 60.0, 1.0, || {
        panel().child(
            label("xxxx")
                .font_size(20.0)
                .text_color(Color::rgb(200, 0, 0)),
        )
    });
    harness
        .app()
        .bind_stylesheet(move || Stylesheet::parse("lines.css", &read.get()));
    harness.frame();
    let ink = harness.ink_bounds().expect("the letters");
    for (decoration, through, under) in [
        ("line-through", 1, 0),
        ("underline line-through", 1, 1),
        ("LINE-THROUGH underline", 1, 1),
        ("underline", 0, 1),
        ("none", 0, 0),
    ] {
        css.set(format!("label {{ text-decoration: {decoration}; }}"));
        let report = harness.frame();
        assert!(!report.layout_ran, "{decoration}");
        harness.assert_matches_full_repaint();
        let lines = lines(&mut harness);
        let inside = |rect: &Rect| rect.y0 > ink.y0 && rect.y1 < ink.y1;
        let crossing = lines.iter().filter(|(rect, _)| inside(rect)).count();
        assert_eq!(
            (crossing, lines.len() - crossing),
            (through, under),
            "{decoration}"
        );
        for (rect, color) in lines {
            assert_eq!(color, Color::rgb(200, 0, 0));
            assert!((rect.x0 - ink.x0).abs() < 2.0 && (rect.x1 - ink.x1).abs() < 2.0);
        }
    }
}

#[test]
fn a_strikethrough_set_in_code_wins_over_the_sheet_and_ends_before_the_ellipsis() {
    TextSystem::bundled_only().install();
    let done = RwSignal::new(true);
    let struck = done.clone();
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        let struck = struck.clone();
        let text = label("a long line of text").max_lines(Some(1));
        panel()
            .width(px(60.0))
            .child(text.strikethrough(move || struck.get()))
    });
    let sheet = Stylesheet::parse("lines.css", "label { text-decoration: underline; }");
    harness.app().add_stylesheet(sheet);
    harness.frame();
    let ink = harness.ink_bounds().expect("the letters");
    let shown = lines(&mut harness);
    assert!(!shown.is_empty());
    assert!(
        shown
            .iter()
            .all(|(rect, _)| rect.y1 < ink.y1 && rect.x1 < ink.x1 - 3.0)
    );
    done.set(false);
    harness.frame();
    assert_eq!(lines(&mut harness), []);
}

#[test]
fn letter_spacing_widens_text_by_its_letters_and_descendants_inherit_it_in_pixels() {
    TextSystem::bundled_only().install();
    let widths = |css: &str, code: Option<Length>| {
        let mut harness = Harness::new(400.0, 200.0, 1.0, move || {
            let outer = panel().column().align_items(Align::Start).class("outer");
            let outer = match code {
                Some(space) => outer.letter_spacing(space),
                None => outer,
            };
            outer
                .child(label("office").font_size(20.0))
                .child(label("office").font_size(20.0).class("tight"))
        });
        let sheet = Stylesheet::parse("letters.css", css);
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        harness.app().add_stylesheet(sheet);
        harness.frame();
        harness.assert_matches_full_repaint();
        let rects = node_rects(&mut harness);
        [rects[1].width(), rects[2].width()]
    };
    let plain = widths("", None);
    let near = |found: [f32; 2], added: [f32; 2]| {
        for side in 0..2 {
            let apart = found[side] - plain[side] - added[side];
            assert!(apart.abs() < 1.5, "{found:?} from {plain:?} by {added:?}");
        }
    };
    near(
        widths(".outer { letter-spacing: 3px; }", None),
        [18.0, 18.0],
    );
    near(
        widths(".outer { font-size: 10px; letter-spacing: 0.3em; }", None),
        [18.0, 18.0],
    );
    near(
        widths(
            ".outer { letter-spacing: 3px; } .tight { letter-spacing: -1px; }",
            None,
        ),
        [18.0, -6.0],
    );
    near(
        widths(
            ".outer { letter-spacing: 3px; } .tight { letter-spacing: normal; }",
            None,
        ),
        [18.0, 0.0],
    );
    near(widths("", Some(Length::Px(2.0))), [12.0, 12.0]);
}

#[test]
fn a_new_letter_spacing_lays_the_text_out_again() {
    TextSystem::bundled_only().install();
    let space = RwSignal::new(Length::Px(0.0));
    let read = space.clone();
    let mut harness = Harness::new(200.0, 60.0, 1.0, move || {
        let read = read.clone();
        label("Hello").letter_spacing(move || read.get())
    });
    harness.frame();
    let before = harness.ink_bounds().expect("the letters");
    space.set(Length::Px(6.0));
    assert!(harness.frame().layout_ran);
    let after = harness.ink_bounds().expect("the letters");
    assert!(
        (after.x1 - before.x1 - 24.0).abs() < 2.0,
        "{before:?} {after:?}"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_hover_that_spaces_the_letters_out_moves_them_and_goes_back() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(200.0, 60.0, 1.0, || {
        panel()
            .width(px(200.0))
            .height(px(60.0))
            .hover(|style| style.letter_spacing(Length::Px(6.0)))
            .child(label("Hello"))
    });
    harness.frame();
    let right = |harness: &mut Harness| harness.ink_bounds().expect("the letters").x1;
    let before = right(&mut harness);
    harness.move_to(Point { x: 100.0, y: 40.0 });
    harness.frame();
    assert!((right(&mut harness) - before - 24.0).abs() < 2.0);
    harness.assert_matches_full_repaint();
    harness.move_to(Point { x: 300.0, y: 40.0 });
    harness.frame();
    assert_eq!(right(&mut harness), before);
}
