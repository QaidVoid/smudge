//! Style provenance through the same read-only snapshots the inspector uses.

#![cfg(feature = "devtools")]

use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{InputEvent, PointerButton};
use smudge_core::inspect::{NodeStyles, StyleRule};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Length, em, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorToken;
use smudge_core::tree::WidgetId;
use smudge_core::widget::panel;
use smudge_test::Harness;

const INSIDE: Point = Point { x: 14.0, y: 14.0 };

fn styles(h: &mut Harness, id: WidgetId) -> NodeStyles {
    h.app().node_details(id).expect("mounted node").styles
}

fn sheet(css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("app.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

#[test]
fn imported_rules_follow_filtering_and_state_priority_without_losing_their_locations() {
    let mut h = Harness::new(80.0, 80.0, 1.0, || {
        panel().child(
            panel()
                .style_name("tile")
                .style_slot("dialog")
                .class("on")
                .height(px(40.0))
                .opacity(1.0)
                .hover(|p| p.opacity(0.5))
                .on_press(|| {}),
        )
    });
    let shared = Stylesheet::parse_with_imports(
        "outer.css",
        "@import 'other.css';\n  tile:hover { opacity: 0.4; }",
        &mut |_, _| {
            Ok((
                "inside.css".into(),
                "\n/*é*/ tile, dialog.on {\n width: 35px; opacity: 0.7; color: red !important; }"
                    .into(),
            ))
        },
    );
    assert!(
        shared.diagnostics().is_empty(),
        "{:?}",
        shared.diagnostics()
    );
    h.app().set_desktop_stylesheets(vec![shared.clone()]);
    h.app().add_stylesheet(shared);
    h.app().add_stylesheet(sheet(
        "tile { &:hover:active { opacity: 0.2; color: blue !important; } }
         tile::link { color: blue; }",
    ));
    h.frame();
    let id = h.app().node_at(INSIDE).expect("tile");
    h.move_to(INSIDE);
    h.frame();
    let view = styles(&mut h, id);
    assert_eq!((view.name, view.slot), (Some("tile"), Some("dialog")));
    assert_eq!(view.classes, ["on"]);
    let order: Vec<_> = view
        .rules
        .iter()
        .map(|r| (r.layer, r.origin, r.important))
        .collect();
    assert_eq!(
        order,
        [
            ("base", "desktop", false),
            ("base", "app", false),
            ("base", "inline", false),
            ("hover", "desktop", false),
            ("hover", "app", false),
            ("hover", "inline", false),
            ("base", "app", true),
            ("base", "desktop", true),
        ]
    );
    let first = &view.rules[0];
    assert_eq!(&*first.selector, "tile, dialog.on");
    let source = first.source.as_ref().expect("import");
    assert_eq!(
        (&*source.source, source.line, source.column),
        ("inside.css", 2, 7)
    );
    assert_eq!(first.declarations.len(), 1);
    assert_eq!(first.declarations[0].property, "opacity");
    assert_eq!(view.rules[1].declarations[0].value, "35px");
    let outer = view.rules[3].source.as_ref().expect("importer");
    assert_eq!(
        (&*outer.source, outer.line, outer.column),
        ("outer.css", 2, 3)
    );
    let opacity: Vec<_> = view
        .rules
        .iter()
        .flat_map(|r| &r.declarations)
        .filter(|d| d.property == "opacity")
        .map(|d| (d.value.as_str(), d.overridden))
        .collect();
    assert_eq!(
        opacity,
        [
            ("0.7", true),
            ("0.7", true),
            ("1", true),
            ("0.4", true),
            ("0.4", true),
            ("0.5", false),
        ]
    );
    h.event(InputEvent::pointer_down(INSIDE, PointerButton::Primary));
    h.frame();
    let down = styles(&mut h, id);
    let active = down
        .rules
        .iter()
        .find(|r| r.layer == "active" && r.important)
        .expect("pressed rule");
    assert_eq!(&*active.selector, "&:hover:active");
    assert!(active.declarations[0].overridden);
    assert_eq!(down.text.color, Color::rgb(255, 0, 0));
    assert_eq!(
        h.app()
            .node_details(id)
            .expect("pressed tile")
            .resolved
            .paint
            .opacity,
        0.2
    );
}

#[test]
fn root_bindings_and_builders_stay_distinct_from_the_resized_viewport() {
    let width = RwSignal::new(px(40.0));
    let read = width.clone();
    let mut h = Harness::new(80.0, 80.0, 1.0, move || {
        panel()
            .width(move || read.get())
            .height(px(30.0))
            .background(Color::BLACK)
    });
    let check = |h: &mut Harness, width, height, viewport: (u32, u32), inline: &[(&str, &str)]| {
        let root = h.app().node_at(INSIDE).expect("root");
        let details = h.app().node_details(root).expect("root details");
        let actual: Vec<_> = details
            .styles
            .rules
            .iter()
            .filter(|rule| rule.origin == "inline")
            .flat_map(|rule| &rule.declarations)
            .filter(|d| matches!(d.property.as_str(), "width" | "height"))
            .map(|d| (d.property.as_str(), d.value.as_str()))
            .collect();
        assert_eq!(actual, inline);
        let base = &details.base.layout;
        assert_eq!((base.width, base.height), (width, height));
        let resolved = &details.resolved.layout;
        assert_eq!(resolved.width, px(viewport.0 as f32));
        assert_eq!(resolved.height, px(viewport.1 as f32));
        assert_eq!(
            h.pixel(viewport.0 - 1, viewport.1 - 1),
            Some([0, 0, 0, 255])
        );
    };
    h.frame();
    check(
        &mut h,
        px(40.0),
        px(30.0),
        (80, 80),
        &[("width", "40px"), ("height", "30px")],
    );
    let before = h.app().style_revision();
    width.set(px(80.0));
    assert!(h.frame().damage.is_empty());
    let changed = h.app().style_revision();
    assert_ne!(before, changed);
    h.frame();
    assert_eq!(h.app().style_revision(), changed);
    check(
        &mut h,
        px(80.0),
        px(30.0),
        (80, 80),
        &[("width", "80px"), ("height", "30px")],
    );
    h.app().set_viewport(
        Size {
            width: 95.0,
            height: 85.0,
        },
        1.0,
    );
    h.frame();
    check(
        &mut h,
        px(80.0),
        px(30.0),
        (95, 85),
        &[("width", "80px"), ("height", "30px")],
    );
    width.set(em(2.0));
    h.frame();
    check(
        &mut h,
        em(2.0),
        px(30.0),
        (95, 85),
        &[("width", "2em"), ("height", "30px")],
    );
    h.app()
        .remount(|| panel().height(px(18.0)).background(Color::BLACK));
    h.frame();
    check(
        &mut h,
        Length::Auto,
        px(18.0),
        (95, 85),
        &[("height", "18px")],
    );
}

#[test]
fn a_border_side_in_reading_order_marks_the_named_side_it_overrides() {
    let mut h = Harness::new(80.0, 80.0, 1.0, || panel().style_name("tile"));
    h.app().add_stylesheet(sheet(
        "tile { border-right-width: 2px; border-left-width: 3px; border-inline-end-width: 5px; }",
    ));
    h.frame();
    let root = h.app().node_at(INSIDE).expect("root");
    let view = styles(&mut h, root);
    let rule = view.rules.iter().find(|r| r.origin == "app").expect("app");
    let marks: Vec<_> = rule.declarations.iter().map(|d| d.overridden).collect();
    assert_eq!(marks, [true, false, false]);
}

#[test]
fn a_later_border_color_overrides_those_of_the_sides() {
    let mut h = Harness::new(80.0, 80.0, 1.0, || panel().style_name("tile"));
    h.app().add_stylesheet(sheet(
        "tile { border-top-color: red; border-color: blue; border-left: 2px solid lime; }",
    ));
    h.frame();
    let root = h.app().node_at(INSIDE).expect("root");
    let view = styles(&mut h, root);
    let rule = view.rules.iter().find(|r| r.origin == "app").expect("app");
    let marks: Vec<_> = rule.declarations.iter().map(|d| d.overridden).collect();
    assert_eq!(marks, [true, false, false]);
    assert_eq!(
        rule.declarations[1].overridden_longhands,
        ["border-left-color"]
    );
}

#[test]
fn override_marks_cover_just_the_longhands_that_lost_after_substitution() {
    let mut h = Harness::new(80.0, 80.0, 1.0, || {
        panel().style_name("tile").margin(px(1.0))
    });
    h.app().add_stylesheet(sheet(
        "tile {
            --inset: 2px 3px; --line: solid;
            padding: var(--inset); padding-left: 5px;
            border-width: 2px; border-style: var(--line);
            margin: 12px; background: red; background-color: red;
            color: blue; color: blue;
        }",
    ));
    h.frame();
    let root = h.app().node_at(INSIDE).expect("root");
    let view = styles(&mut h, root);
    let rule = view.rules.iter().find(|r| r.origin == "app").expect("app");
    let declaration = |name: &str| {
        rule.declarations
            .iter()
            .find(|d| d.property == name)
            .expect("property")
    };
    let padding = declaration("padding");
    assert_eq!(padding.value, "var(--inset)");
    assert!(!padding.overridden);
    assert_eq!(padding.overridden_longhands, ["padding-left"]);
    let widths = declaration("border-width");
    assert!(!widths.overridden);
    assert!(
        widths.overridden_longhands.is_empty(),
        "solid changes only the dash"
    );
    assert!(declaration("margin").overridden);
    assert!(declaration("background").overridden);
    assert!(!declaration("background-color").overridden);
    assert!(declaration("color").overridden);
    assert!(
        !rule
            .declarations
            .last()
            .expect("later equal color")
            .overridden
    );
}

#[test]
fn custom_owners_survive_equal_values_inheritance_invalid_tokens_and_desktop_fallback() {
    let local = RwSignal::new(true);
    let read = local.clone();
    let brand = ColorToken("brand");
    let mut h = Harness::new(80.0, 80.0, 1.0, move || {
        panel().child(
            panel().class_if("local", move || read.get()).child(
                panel()
                    .style_name("leaf")
                    .width(px(40.0))
                    .height(px(40.0))
                    .background(brand),
            ),
        )
    });
    h.app().add_stylesheet(sheet(
        ":root { --same: red; --keep: blue; --gone: green; --accent: red; }
         .local { --same: red; --accent: red; }
         leaf { --keep: inherit; --same: unset; --gone: initial; --accent: invalid; color: var(--accent); }",
    ).tokens(|tokens| { tokens.color(brand, Color::BLACK); }));
    h.app()
        .set_desktop_stylesheets(vec![sheet("leaf { --brand: 4px !important; }")]);
    h.frame();
    let mut ids = Vec::new();
    h.app().visit_tree(|entry| ids.push(entry.id));
    let [root, branch, leaf] = ids[..] else {
        panic!("root, branch and leaf");
    };
    let root_info = styles(&mut h, root);
    assert!(root_info.rules.iter().any(|r: &StyleRule| r.origin == "app"
        && r.source.is_none()
        && &*r.selector == ":root"
        && r.declarations[0].property == "--brand"
        && r.declarations[0].value == "#000000ff"));
    let status = h.app().desktop_theme_status();
    for (condition, owner) in [(true, branch), (false, root), (true, branch)] {
        local.set(condition);
        h.frame();
        let view = styles(&mut h, leaf);
        let entry = |name: &str| {
            view.custom
                .iter()
                .find(|p| p.name == name)
                .expect("present")
        };
        assert_eq!(entry("--same").node, owner);
        assert_eq!(entry("--keep").node, root);
        assert_eq!(entry("--accent").node, owner);
        assert_eq!(view.text.color, Color::rgb(255, 0, 0));
        assert!(!view.custom.iter().any(|p| p.name == "--gone"));
        assert_eq!(entry("--brand").node, leaf);
        assert_eq!(entry("--brand").value, "4px");
        assert_eq!(
            h.pixel(14, 14),
            Some([0, 0, 0, 255]),
            "Rust keeps the typed color"
        );
        assert_eq!(h.app().desktop_theme_status(), status);
    }
}

#[test]
fn inspected_text_tracks_the_painted_sample_and_inherited_metrics() {
    let mut h = Harness::new(80.0, 80.0, 1.0, || {
        panel().child(
            panel()
                .font_size(16.0)
                .font_weight(600)
                .italic(true)
                .transition(Spring::SMOOTH)
                .text_color(Color::rgb(255, 0, 0))
                .hover(|p| p.text_color(Color::rgb(0, 0, 255)))
                .child(
                    panel()
                        .style_name("sample")
                        .font_size(em(1.5))
                        .width(px(40.0))
                        .height(px(40.0)),
                ),
        )
    });
    h.app()
        .add_stylesheet(sheet("sample { background: currentColor; }"));
    h.frame();
    let leaf = h.app().node_at(INSIDE).expect("sample");
    h.move_to(INSIDE);
    h.frame();
    h.advance(Duration::from_millis(48));
    let view = styles(&mut h, leaf);
    let color = view.text.color;
    assert!(color.r > 0 && color.b > 0, "the spring is moving");
    assert_eq!(h.pixel(14, 14), Some([color.r, color.g, color.b, color.a]));
    assert_eq!(
        (view.text.size, view.text.weight, view.text.italic),
        (24.0, 600, true)
    );
    assert!(view.rules.iter().any(|r| {
        r.origin == "inline"
            && r.declarations
                .iter()
                .any(|d| d.property == "font-size" && d.value == "1.5em")
    }));
}
