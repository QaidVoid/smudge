//! Pixel and damage behavior through the app's stylesheet registration APIs.

use smudge_core::element::Element;
use smudge_core::element::Placement;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{InputEvent, PointerButton};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Checked;
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const INSIDE: Point = Point { x: 16.0, y: 16.0 };

fn square() -> Element<Panel> {
    panel().width(px(40.0)).height(px(40.0)).style_name("tile")
}

fn pixel(harness: &Harness, point: Point) -> [u8; 4] {
    harness
        .pixel(point.x as u32, point.y as u32)
        .expect("inside the test surface")
}

fn sheet(source: &str, css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse(source, css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

#[test]
fn default_desktop_app_inline_and_important_origins_are_ordered() {
    let defaults = sheet("tiles.css", "tile { background: red; }");
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel()
            .row()
            .child(square().default_stylesheet(defaults))
            .child(square().class("inline").background(Color::rgb(255, 0, 0)))
    });
    let second = Point { x: 50.0, y: 16.0 };
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    harness
        .app()
        .set_desktop_stylesheets(vec![sheet("desktop.css", "tile { background: green; }")]);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
    assert_eq!(pixel(&harness, second), RED);
    harness
        .app()
        .add_stylesheet(sheet("app.css", "tile { background: blue; }"));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), BLUE);
    assert_eq!(pixel(&harness, second), RED);
    harness.app().add_stylesheet(sheet(
        "important.css",
        "tile { background: blue !important; }",
    ));
    harness.frame();
    assert_eq!(pixel(&harness, second), BLUE);
    harness.app().set_desktop_stylesheets(vec![sheet(
        "desktop.css",
        "tile { background: green !important; }",
    )]);
    harness.frame();
    assert_eq!(pixel(&harness, second), GREEN);
}

#[test]
fn higher_interaction_layers_override_base_inline_and_require_all_states() {
    let mut harness = Harness::new(120.0, 120.0, 1.0, || {
        panel().child(square().background(Color::rgb(255, 0, 0)))
    });
    harness.app().add_stylesheet(sheet(
        "states.css",
        "tile:hover { background: green; } tile:hover:active { background: blue; }",
    ));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
    harness.event(InputEvent::pointer_down(INSIDE, PointerButton::Primary));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), BLUE);
    harness.event(InputEvent::pointer_left());
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
}

#[test]
fn default_scope_is_deterministic_in_both_registration_orders() {
    for reverse in [false, true] {
        let a = sheet("tile.css", "tile { background: red; }");
        let b = sheet(
            "composite.css",
            "outer { opacity: 1; } outer tile { background: green; } stray { opacity: 1; } unrelated tile { background: blue; }",
        );
        let (first, second) = if reverse { (b, a) } else { (a, b) };
        let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
            panel()
                .row()
                .default_stylesheet(first)
                .default_stylesheet(second)
                .child(panel().style_name("outer").child(square()))
                .child(panel().style_name("unrelated").child(square()))
        });
        harness.frame();
        assert_eq!(pixel(&harness, INSIDE), GREEN);
        assert_eq!(pixel(&harness, Point { x: 56.0, y: 16.0 }), RED);
    }
}

#[test]
fn duplicate_default_owners_use_source_names_not_mount_order() {
    for reverse in [false, true] {
        let a = sheet("a.css", "tile { background: red; }");
        let b = sheet("b.css", "tile { background: blue; }");
        let (first, second) = if reverse { (b, a) } else { (a, b) };
        let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
            square()
                .default_stylesheet(first)
                .default_stylesheet(second)
        });
        harness.frame();
        assert_eq!(pixel(&harness, INSIDE), BLUE);
    }
}

#[test]
fn same_source_defaults_order_by_text_not_storage_or_registration() {
    const SOURCE: &str = "tie.css";
    const COOL: &str = "tile { background: blue; }";
    const WARM: &str = "tile { background: red; }";
    let cool = sheet(SOURCE, COOL);
    let warm = sheet(SOURCE, WARM);
    let embedded_cool = Stylesheet::parse_default(SOURCE, COOL);
    let embedded_warm = Stylesheet::parse_default(SOURCE, WARM);
    for (a, b) in [
        (&cool, &warm),
        (&embedded_cool, &warm),
        (&cool, &embedded_warm),
        (&embedded_cool, &embedded_warm),
    ] {
        for (first, second) in [(a, b), (b, a)] {
            let first = first.clone();
            let second = second.clone();
            let mut h = Harness::new(80.0, 80.0, 1.0, move || {
                square()
                    .default_stylesheet(first)
                    .default_stylesheet(second)
            });
            h.frame();
            assert_eq!(pixel(&h, INSIDE), RED);
        }
    }
}

#[test]
fn specificity_then_source_order_and_unset_inline_fields() {
    let mut harness = Harness::new(120.0, 120.0, 1.0, || {
        panel().child(
            square()
                .style_name("replaced")
                .style_name("tile")
                .class("special"),
        )
    });
    harness.app().add_stylesheet(sheet("order.css", "tile.special { background: red; } tile { background: blue; } replaced.special { background: green; }"));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    harness
        .app()
        .add_stylesheet(sheet("tie.css", "tile.special { background: green; }"));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
}

#[test]
fn name_and_class_rules_keep_source_order_and_skip_nonmatching_neighbors() {
    let mut h = Harness::new(100.0, 50.0, 1.0, || {
        panel().row().child(square()).child(square().class("hot"))
    });
    h.app().add_stylesheet(sheet(
        "order.css",
        "tile { background: red; }
         tile { background: green; }
         tile.cold { background: white; }
         .hot { background: white; }
         .hot { background: blue; }
         .hot.cold { background: red; }",
    ));
    h.frame();
    assert_eq!(pixel(&h, INSIDE), GREEN);
    assert_eq!(pixel(&h, Point { x: 56.0, y: 16.0 }), BLUE);
}

#[test]
fn bound_sheet_keeps_source_order_and_restyles_pixels() {
    let signal = RwSignal::new(sheet("first.css", "tile { background: red; }"));
    let binding = signal.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, || panel().child(square()));
    harness.app().bind_stylesheet(move || binding.get());
    harness
        .app()
        .add_stylesheet(sheet("later.css", "tile:hover { background: blue; }"));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    signal.set(sheet(
        "first.css",
        "tile { background: green; } tile:hover { background: red; }",
    ));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), BLUE);
}

#[test]
fn class_membership_uses_or_and_rematches_only_affected_paint() {
    let a = RwSignal::new(true);
    let b = RwSignal::new(true);
    let bindings = (a.clone(), b.clone());
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel()
            .row()
            .child(
                panel()
                    .style_name("branch")
                    .class_if("armed", move || bindings.0.get())
                    .class_if("armed", move || bindings.1.get())
                    .child(square()),
            )
            .child(square().class("other"))
    });
    harness.app().add_stylesheet(sheet(
        "classes.css",
        "tile { background: red; } .armed tile { background: green; } .other { background: blue; }",
    ));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
    a.set(false);
    assert!(harness.frame().damage.is_empty());
    b.set(false);
    let next = harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    assert_eq!(next.nodes_painted, 1);
    assert!(next.damage.iter().all(|rect| rect.x + rect.width <= 41));
    assert_eq!(pixel(&harness, Point { x: 56.0, y: 16.0 }), BLUE);
}

#[test]
fn ancestor_hover_and_conditions_reach_an_overlay_host_chain() {
    let enabled = RwSignal::new(true);
    let checked = RwSignal::new(Checked::True);
    let bindings = (enabled, checked.clone());
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel().child(
            square()
                .style_name("host")
                .accessible_checked(move || bindings.1.get())
                .overlay(bindings.0, Placement::Below, || {
                    panel().style_name("flyout").child(square())
                }),
        )
    });
    harness.app().add_stylesheet(sheet("overlay.css",
        "host > flyout > tile { background: red; } host:checked tile { background: green; } host:checked:hover tile { background: blue; }"
    ));
    let popup = Point { x: 16.0, y: 56.0 };
    harness.frame();
    assert_eq!(pixel(&harness, popup), GREEN);
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(pixel(&harness, popup), BLUE);
    checked.set(Checked::Mixed);
    harness.frame();
    assert_eq!(pixel(&harness, popup), RED);
}

#[test]
fn descendant_matching_can_skip_a_nearer_ancestor_that_fails_a_child_link() {
    let mut harness = Harness::new(120.0, 120.0, 1.0, || {
        panel().style_name("outer").child(
            panel()
                .style_name("branch")
                .child(panel().style_name("branch").child(square())),
        )
    });
    harness.app().add_stylesheet(sheet(
        "chain.css",
        "outer > branch tile { background: blue; }",
    ));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), BLUE);
}

#[test]
fn inherit_initial_and_current_color_use_the_correct_computed_values() {
    let color = RwSignal::new(Color::rgb(255, 0, 0));
    let target = color.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel()
            .row()
            .text_color(move || target.get().into())
            .child(square().class("fill"))
            .child(square().class("initial").background(Color::rgb(255, 0, 0)))
    });
    harness.app().add_stylesheet(sheet("computed.css", 
        ".fill { background: currentColor; color: inherit; } .initial { background: initial !important; }"
    ));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    assert_eq!(pixel(&harness, Point { x: 56.0, y: 16.0 }), WHITE);
    color.set(Color::rgb(0, 128, 0));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
}

#[test]
fn duplicate_default_source_names_still_resolve_independently_of_mount_order() {
    let color = |reverse| {
        let a = sheet("shared.css", "tile { background: red; }");
        let b = sheet("shared.css", "tile { background: blue; }");
        let (first, second) = if reverse { (b, a) } else { (a, b) };
        let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
            square()
                .default_stylesheet(first)
                .default_stylesheet(second)
        });
        harness.frame();
        pixel(&harness, INSIDE)
    };
    let ordered = color(false);
    assert!(ordered == RED || ordered == BLUE);
    assert_eq!(ordered, color(true));
}

#[test]
fn a_direction_override_still_inherits_the_parents_new_physical_edge() {
    use smudge_core::style::{EdgeValues, WritingDirection};
    let mut harness = Harness::new(120.0, 120.0, 1.0, || {
        panel()
            .padding_edges(EdgeValues::Logical {
                top: 0.0,
                end: 4.0,
                bottom: 0.0,
                start: 20.0,
            })
            .child(
                square()
                    .class("inherit-padding")
                    .writing_direction(WritingDirection::LeftToRight)
                    .child(
                        panel()
                            .width(px(10.0))
                            .height(px(10.0))
                            .background(Color::BLACK),
                    ),
            )
    });
    harness.app().add_stylesheet(sheet(
        "edges.css",
        ".inherit-padding { padding-left: inherit; }",
    ));
    let inset = |harness: &mut Harness| {
        let mut x = [None; 3];
        harness
            .app()
            .visit_nodes(|depth, _, rect| x[depth] = Some(rect.x0));
        x[2].expect("inner panel") - x[1].expect("panel with inherited padding")
    };
    harness.frame();
    assert_eq!(inset(&mut harness), 20.0);
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    assert_eq!(inset(&mut harness), 4.0);
}

#[test]
fn a_border_side_in_reading_order_follows_the_writing_direction() {
    use smudge_core::style::WritingDirection;
    let mut harness = Harness::new(120.0, 120.0, 1.0, || panel().child(square().class("side")));
    harness.app().add_stylesheet(sheet(
        "side.css",
        ".side { border-width: 4px; border-inline-start-width: 0; border-color: blue; }",
    ));
    let blue = |harness: &mut Harness| {
        let mut edges = Rect::default();
        harness.app().visit_nodes(|_, _, rect| edges = rect);
        [edges.x0 + 1.0, edges.x1 - 1.0].map(|x| {
            let y = (edges.y0 + edges.y1) / 2.0;
            pixel(harness, Point { x, y }) == BLUE
        })
    };
    harness.frame();
    assert_eq!(blue(&mut harness), [false, true]);
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    assert_eq!(blue(&mut harness), [true, false]);

    harness.app().add_stylesheet(sheet(
        "later.css",
        ".side { border-left-width: 0; border-inline-start-width: 4px; }",
    ));
    harness.frame();
    assert_eq!(blue(&mut harness), [false, true], "the later rule wins");
}

#[test]
fn sides_and_corners_in_reading_order_are_those_of_the_physical_names() {
    use smudge_core::style::WritingDirection;
    let drawn = |css: &str, direction| {
        let mut harness = Harness::new(120.0, 120.0, 1.0, || {
            panel().child(panel().style_name("outer").child(square().class("side")))
        });
        harness.app().set_writing_direction(direction);
        let css = format!(
            "outer {{ position: relative; width: 100px; height: 60px; background: blue; }}
                .side {{ background: red; }} {css}"
        );
        harness.app().add_stylesheet(sheet("side.css", &css));
        harness.frame();
        harness.png()
    };
    for (logical, left, right) in [
        (
            "outer { padding-inline-start: 9px; }",
            "outer { padding-left: 9px; }",
            "outer { padding-right: 9px; }",
        ),
        (
            ".side { margin-inline-start: 7px; margin-inline-end: -3px; }",
            ".side { margin-left: 7px; margin-right: -3px; }",
            ".side { margin-right: 7px; margin-left: -3px; }",
        ),
        (
            ".side { position: absolute; inset-inline-end: 20px; }",
            ".side { position: absolute; right: 20px; }",
            ".side { position: absolute; left: 20px; }",
        ),
        (
            "outer { border-start-start-radius: 9px; border-start-end-radius: 20px;
                border-end-end-radius: 14px; border-end-start-radius: 4px; }",
            "outer { border-radius: 9px 20px 14px 4px; }",
            "outer { border-radius: 20px 9px 4px 14px; }",
        ),
    ] {
        for (direction, physical) in [
            (WritingDirection::LeftToRight, left),
            (WritingDirection::RightToLeft, right),
        ] {
            let same = drawn(logical, direction) == drawn(physical, direction);
            assert!(same, "{logical} {direction:?}");
            let plain = drawn(logical, direction) == drawn("", direction);
            assert!(!plain, "{logical} {direction:?} changes nothing");
        }
    }
}

#[test]
fn a_sheet_sets_the_cursor_unless_the_element_does() {
    use smudge_core::window::{Cursor, ResizeEdge};
    let mut harness = Harness::new(120.0, 120.0, 1.0, || {
        panel()
            .child(panel().style_name("link").child(square()))
            .child(square().class("own").cursor(Cursor::Text))
    });
    let css = RwSignal::new(String::from(
        "link { cursor: pointer; } .own { cursor: none; }",
    ));
    let read = css.clone();
    harness
        .app()
        .bind_stylesheet(move || sheet("cursor.css", &read.get()));
    harness.frame();
    let mut own = Rect::default();
    harness.app().visit_nodes(|_, _, rect| own = rect);
    harness.move_to(Point { x: 5.0, y: 5.0 });
    assert_eq!(harness.app().cursor(), Cursor::Pointer);
    harness.move_to(Point {
        x: own.x0 + 2.0,
        y: own.y0 + 2.0,
    });
    assert_eq!(harness.app().cursor(), Cursor::Text);
    harness.move_to(Point { x: 5.0, y: 5.0 });
    css.set("link { cursor: nw-resize; }".into());
    harness.frame();
    let corner = Cursor::Resize(ResizeEdge::NorthWest);
    assert_eq!(harness.app().cursor(), corner);
    css.set("link { cursor: auto; }".into());
    harness.frame();
    assert_eq!(harness.app().cursor(), Cursor::Default);
}

#[test]
fn the_app_root_keeps_the_viewport_despite_a_stylesheet_size() {
    let mut harness = Harness::new(120.0, 120.0, 1.0, panel);
    harness.app().add_stylesheet(sheet(
        "root.css",
        ":root { width: 20px; height: 20px; background: blue; }",
    ));
    harness.frame();
    assert_eq!(pixel(&harness, Point { x: 105.0, y: 105.0 }), BLUE);
}

#[test]
fn important_sizes_only_shrink_the_child_when_inline_sizes_match_the_viewport() {
    use std::cell::Cell;
    use std::rc::Rc;

    for late in [false, true] {
        let clicks = Rc::new(Cell::new(0));
        let callback = clicks.clone();
        let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
            let sized = || panel().width(px(120.0)).height(px(120.0));
            sized()
                .on_press(move || callback.set(callback.get() + 1))
                .child(sized().style_name("tile"))
        });
        if late {
            harness.frame();
        }
        harness.app().add_stylesheet(sheet(
            "sizes.css",
            ":root, tile { width: 20px !important; height: 20px !important; }
             :root { background: blue; } tile { background: red; }",
        ));
        let sizes = [(120.0, 120.0), (160.0, 90.0), (120.0, 120.0)];
        for (index, (width, height)) in sizes.into_iter().enumerate() {
            if index > 0 {
                harness.app().set_viewport(Size { width, height }, 1.0);
            }
            harness.frame();
            let edge = Point {
                x: width - 2.0,
                y: height - 2.0,
            };
            assert_eq!(pixel(&harness, edge), BLUE);
            assert_eq!(pixel(&harness, INSIDE), RED);
            let mut boxes = Vec::new();
            harness.app().visit_nodes(|_, _, rect| boxes.push(rect));
            assert_eq!(
                boxes,
                [
                    Rect::new(0.0, 0.0, width, height),
                    Rect::new(0.0, 0.0, 20.0, 20.0)
                ]
            );
            harness.click(edge);
            assert_eq!(clicks.get(), index + 1);
            assert!(!harness.frame().layout_ran);
        }
    }
}

#[test]
fn a_resize_takes_effect_when_a_binding_or_remount_already_set_the_new_size() {
    let width = RwSignal::new(60.0);
    let binding = width.clone();
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel().width(move || px(binding.get())).height(px(60.0))
    });
    harness.app().add_stylesheet(sheet(
        "sizes.css",
        ":root { width: 20px !important; height: 20px !important; background: blue; }",
    ));
    harness.frame();
    assert_eq!(pixel(&harness, Point { x: 78.0, y: 58.0 }), BLUE);
    width.set(120.0);
    harness.app().set_viewport(
        Size {
            width: 120.0,
            height: 60.0,
        },
        1.0,
    );
    harness.frame();
    assert_eq!(pixel(&harness, Point { x: 118.0, y: 58.0 }), BLUE);

    let larger = Size {
        width: 120.0,
        height: 90.0,
    };
    harness.app().set_viewport(larger, 1.0);
    harness.app().remount(|| panel().size(larger));
    harness.frame();
    assert_eq!(pixel(&harness, Point { x: 118.0, y: 88.0 }), BLUE);
}

#[test]
fn an_invalid_default_root_rule_cannot_claim_another_librarys_type() {
    let default = sheet(
        "leak.css",
        "tile:root { opacity: 1; } outer tile { background: blue; }",
    );
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel()
            .style_name("outer")
            .default_stylesheet(default)
            .child(square())
    });
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
}

#[test]
fn ancestor_hover_can_enable_a_spring_without_snapping_the_previously_painted_color() {
    use std::time::Duration;
    let mut harness = Harness::new(120.0, 120.0, 1.0, || {
        panel().child(panel().style_name("host").child(square()))
    });
    harness.app().add_stylesheet(sheet("spring.css", 
        "tile { background: red; } host:hover tile { background: blue; transition: spring(smooth); }",
    ));
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    assert!(harness.app().wants_system_reduced_motion());
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    harness.advance(Duration::from_millis(80));
    let moving = pixel(&harness, INSIDE);
    assert_ne!(moving, RED);
    assert_ne!(moving, BLUE);
    harness.advance(Duration::from_secs(3));
    assert_eq!(pixel(&harness, INSIDE), BLUE);
}

#[test]
fn classes_are_tracked_before_the_first_sheet_and_after_the_last_is_removed() {
    let active = RwSignal::new(false);
    let class = active.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel().child(square().class_if("ready", move || class.get()))
    });
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
    active.set(true);
    harness.frame();
    let desktop = sheet("late.css", "tile.ready { background: green; }");
    harness.app().set_desktop_stylesheets(vec![desktop.clone()]);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
    harness.app().set_desktop_stylesheets(Vec::new());
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
    active.set(false);
    harness.frame();
    harness.app().set_desktop_stylesheets(vec![desktop]);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
    active.set(true);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
}

#[test]
fn a_stationary_pointer_retargets_after_sheet_and_class_changes() {
    let active = RwSignal::new(false);
    let class = active.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel().child(square().class_if("ready", move || class.get()))
    });
    harness.frame();
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
    harness
        .app()
        .set_desktop_stylesheets(vec![sheet("hover.css", "tile:hover { background: red; }")]);
    assert!(harness.app().needs_frame());
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), RED);
    harness.app().set_desktop_stylesheets(vec![sheet(
        "ready.css",
        "tile.ready:hover { background: green; }",
    )]);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
    active.set(true);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
    active.set(false);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
}

#[test]
fn a_stylesheet_hover_layout_stays_until_the_pointer_moves() {
    let mut harness = Harness::new(120.0, 120.0, 1.0, || {
        panel().child(panel().style_name("tile"))
    });
    harness.app().add_stylesheet(sheet(
        "shrink.css",
        "tile { width: 80px; height: 30px; background: red; } tile:hover { width: 20px; background: green; }",
    ));
    harness.frame();
    let pointer = Point { x: 50.0, y: 16.0 };
    harness.move_to(pointer);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
    assert_eq!(pixel(&harness, pointer), WHITE);
    harness.move_to(Point { x: 100.0, y: 16.0 });
    harness.frame();
    assert_eq!(pixel(&harness, pointer), RED);
}

#[test]
fn a_stylesheet_active_decoration_does_not_steal_the_parents_click() {
    use std::cell::Cell;
    use std::rc::Rc;
    let clicks = Rc::new(Cell::new(0));
    let callback = clicks.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel()
            .on_press(move || callback.set(callback.get() + 1))
            .child(square())
    });
    harness
        .app()
        .add_stylesheet(sheet("decoration.css", "tile:active { background: red; }"));
    harness.frame();
    harness.move_to(INSIDE);
    harness.event(InputEvent::pointer_down(INSIDE, PointerButton::Primary));
    harness.event(InputEvent::pointer_up(INSIDE, PointerButton::Primary));
    harness.frame();
    assert_eq!(clicks.get(), 1);
}

#[test]
fn duplicate_default_diagnostics_are_once_and_important_defaults_are_ignored() {
    const CHILD: &str = "SMUDGE_CASCADE_DIAGNOSTIC_CHILD";
    if let Ok(mode) = std::env::var(CHILD) {
        let a = sheet(
            "diagnostic-a.css",
            "tile { background: red; } badge { background: green; }",
        );
        const CSS: &str = "@import 'unused.css';
             tile { background: red; background: green !important; }
             wrapper badge { background: blue; }
             @media (prefers-color-scheme: dark) { tile { background: white; } }";
        let b = if mode == "embedded" {
            Stylesheet::parse_default("diagnostic-b.css", CSS)
        } else {
            Stylesheet::parse("diagnostic-b.css", CSS)
        };
        eprintln!("registering defaults");
        for edit in [false, true, false] {
            let (first, second) = if edit {
                let edited = a.clone().tokens(|tokens| {
                    tokens.space(smudge_core::theme::SpaceToken::SMALL, 10.0);
                });
                (b.clone(), edited)
            } else {
                (a.clone(), b.clone())
            };
            let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
                panel()
                    .style_name("wrapper")
                    .row()
                    .child(
                        square()
                            .default_stylesheet(first.clone())
                            .default_stylesheet(second.clone()),
                    )
                    .child(
                        square()
                            .style_name("badge")
                            .default_stylesheet(first)
                            .default_stylesheet(second),
                    )
            });
            let badge = Point { x: 56.0, y: 16.0 };
            harness.frame();
            assert_eq!(pixel(&harness, INSIDE), RED);
            assert_eq!(pixel(&harness, badge), GREEN);
            harness
                .app()
                .set_system_color_scheme(Some(smudge_core::theme::ColorScheme::Dark));
            harness.frame();
            assert_eq!(pixel(&harness, INSIDE), WHITE);
            harness.app().set_desktop_stylesheets(vec![b.clone()]);
            harness.frame();
            assert_eq!(pixel(&harness, badge), BLUE);
            harness.app().set_desktop_stylesheets(Vec::new());
            harness.frame();
            assert_eq!(pixel(&harness, badge), GREEN);
            harness.app().add_stylesheet(b.clone());
            harness.frame();
            assert_eq!(pixel(&harness, badge), BLUE);
        }
        return;
    }
    for mode in ["loaded", "embedded"] {
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "duplicate_default_diagnostics_are_once_and_important_defaults_are_ignored",
                "--nocapture",
            ])
            .env(CHILD, mode)
            .output()
            .expect("run the default-sheet diagnostic fixture");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        let (before, stderr) = stderr
            .split_once("registering defaults")
            .expect("the child reached registration");
        assert!(!before.contains("diagnostic-b.css"), "{before}");
        assert_eq!(
            stderr
                .matches("an import requires a stylesheet loader")
                .count(),
            3,
            "{stderr}"
        );
        assert_eq!(
            stderr
                .matches("diagnostic-a.css and diagnostic-b.css both own the style name tile")
                .count(),
            3,
            "{stderr}"
        );
        assert_eq!(
            stderr
                .matches("default stylesheets may not set !important")
                .count(),
            3,
            "{stderr}"
        );
        assert_eq!(
            stderr
                .matches("default selector must use an owned style name or its own ancestor")
                .count(),
            4,
            "{stderr}"
        );
    }
}

#[test]
fn removing_a_matching_class_releases_a_stationary_stylesheet_hover_pin() {
    let ready = RwSignal::new(true);
    let class = ready.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel()
            .row()
            .child(
                panel()
                    .style_name("first")
                    .class_if("ready", move || class.get()),
            )
            .child(panel().style_name("second"))
    });
    harness.app().add_stylesheet(sheet(
        "transfer.css",
        concat!(
            "first { width: 20px; height: 30px; background: red; }",
            "first.ready { width: 80px; } first.ready:hover { width: 20px; }",
            "second { width: 40px; height: 30px; background: blue; }",
            "second:hover { background: green; }",
        ),
    ));
    let pointer = Point { x: 50.0, y: 16.0 };
    harness.frame();
    harness.move_to(pointer);
    harness.frame();
    assert_eq!(pixel(&harness, pointer), BLUE);
    ready.set(false);
    harness.frame();
    assert_eq!(pixel(&harness, pointer), GREEN);
}

#[test]
fn a_stationary_pointer_retargets_when_an_ancestor_state_enables_css_hover() {
    let invalid = RwSignal::new(false);
    let app_invalid = invalid.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel().child(
            panel()
                .style_name("shell")
                .invalid(move || app_invalid.get())
                .child(square()),
        )
    });
    harness.app().add_stylesheet(sheet(
        "state.css",
        "shell:invalid tile:hover { background: green; }",
    ));
    harness.frame();
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
    invalid.set(true);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), GREEN);
    invalid.set(false);
    harness.frame();
    assert_eq!(pixel(&harness, INSIDE), WHITE);
}

#[test]
fn a_paint_only_state_change_keeps_the_still_effective_geometry_hover() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let invalid = RwSignal::new(false);
    let app_invalid = invalid.clone();
    let changes = Rc::new(RefCell::new(Vec::new()));
    let observed = changes.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel().child(
            panel()
                .style_name("tile")
                .invalid(move || app_invalid.get())
                .on_hover(move |hover| observed.borrow_mut().push(hover)),
        )
    });
    harness.app().add_stylesheet(sheet(
        "geometry.css",
        concat!(
            "tile { width: 80px; height: 30px; background: red; }",
            "tile:hover { width: 20px; background: green; }",
            "tile:invalid { color: blue; }",
        ),
    ));
    harness.frame();
    let pointer = Point { x: 50.0, y: 16.0 };
    harness.move_to(pointer);
    harness.frame();
    assert_eq!(&*changes.borrow(), &[true]);
    invalid.set(true);
    harness.frame();
    assert_eq!(&*changes.borrow(), &[true]);
    assert_eq!(pixel(&harness, INSIDE), GREEN);
}

#[test]
fn a_stylesheet_hover_child_does_not_swallow_an_uncaptured_release() {
    use std::cell::Cell;
    use std::rc::Rc;
    let releases = Rc::new(Cell::new(0));
    let callback = releases.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.0, move || {
        panel()
            .on_pointer_up(move |_| callback.set(callback.get() + 1))
            .child(square())
    });
    harness
        .app()
        .add_stylesheet(sheet("hover.css", "tile:hover { background: red; }"));
    harness.frame();
    harness.event(InputEvent::pointer_up(INSIDE, PointerButton::Primary));
    assert_eq!(releases.get(), 1);
}

#[test]
fn a_deferred_spring_keeps_the_previously_painted_value() {
    assert_spring_from_red(false);
}

#[test]
fn a_media_gated_spring_keeps_the_previously_painted_value() {
    assert_spring_from_red(true);
}

fn assert_spring_from_red(media: bool) {
    use smudge_core::theme::ColorScheme;
    use std::time::Duration;
    let mut h = Harness::new(80.0, 80.0, 1.0, || {
        panel().child(panel().style_name("host").child(square()))
    });
    h.app().add_stylesheet(sheet(
        "spring.css",
        if media {
            "tile { background: red; } @media (prefers-color-scheme: dark) {
                    tile { background: blue; transition: spring(smooth); }
                }"
        } else {
            ":root { --motion: spring(smooth); } tile { background: red; }
                 host:hover tile { background: blue; transition: var(--motion); }"
        },
    ));
    h.frame();
    assert_eq!(pixel(&h, INSIDE), RED);
    let tracks_motion = h.app().wants_system_reduced_motion();
    if media {
        h.app().set_system_color_scheme(Some(ColorScheme::Dark));
    } else {
        h.move_to(INSIDE);
    }
    h.frame();
    assert_eq!(pixel(&h, INSIDE), RED);
    h.advance(Duration::from_millis(80));
    let moving = pixel(&h, INSIDE);
    assert_ne!(moving, RED);
    assert_ne!(moving, BLUE);
    h.advance(Duration::from_secs(3));
    assert_eq!(pixel(&h, INSIDE), BLUE);
    assert!(tracks_motion);
}

#[test]
fn a_style_slot_and_the_primary_name_share_one_cascade_in_either_registration_order() {
    for first in [false, true] {
        let defaults = sheet(
            "tiles.css",
            "face { background: red; } tool { background: green; }",
        );
        let mut h = Harness::new(120.0, 80.0, 1.0, move || {
            let body = square().style_slot("old").class("armed");
            let body = if first {
                body.default_stylesheet(defaults).style_slot("tool")
            } else {
                body.style_slot("tool").default_stylesheet(defaults)
            };
            panel().child(body.style_name("face"))
        });
        h.frame();
        assert_eq!(pixel(&h, INSIDE), GREEN);
        h.app().add_stylesheet(sheet(
            "order.css",
            "tool { background: green; }
             face { background: blue; }
             tile, old, tool face, face tool { background: red !important; }",
        ));
        h.frame();
        assert_eq!(pixel(&h, INSIDE), BLUE);
        h.app().add_stylesheet(sheet(
            "specificity.css",
            "face, tool.armed { background: red; }
             face { background: blue; }
             face:hover, tool { background: green; }",
        ));
        h.frame();
        assert_eq!(pixel(&h, INSIDE), RED);
        h.move_to(INSIDE);
        h.frame();
        assert_eq!(pixel(&h, INSIDE), GREEN);
        h.assert_matches_full_repaint();
    }
}

#[test]
fn a_late_style_slot_rule_tracks_ancestor_class_condition_hover_and_remount() {
    let active = RwSignal::new(false);
    let checked = RwSignal::new(Checked::False);
    let visible = RwSignal::new(true);
    let slotted = RwSignal::new(true);
    let (ready, state, shown, use_slot) = (
        active.clone(),
        checked.clone(),
        visible.clone(),
        slotted.clone(),
    );
    let mut h = Harness::new(120.0, 80.0, 1.0, move || {
        panel().child(smudge_core::element::show(
            move || shown.get(),
            move || {
                let (ready, state) = (ready.clone(), state.clone());
                let body = panel()
                    .style_name("frame")
                    .class_if("ready", move || ready.get())
                    .accessible_checked(move || state.get())
                    .child(square());
                if use_slot.get() {
                    body.style_slot("dialog")
                } else {
                    body
                }
            },
        ))
    });
    h.frame();
    assert_eq!(pixel(&h, INSIDE), WHITE);
    let rules = sheet(
        "slot.css",
        "frame > tile { background: red; }
         dialog.ready:checked > tile { background: green; }
         dialog.ready:checked:hover > tile { background: blue; }",
    );
    h.app().set_desktop_stylesheets(vec![rules.clone()]);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), RED);
    active.set(true);
    checked.set(Checked::True);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), GREEN);
    h.move_to(INSIDE);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), BLUE);
    active.set(false);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), RED);
    h.app().set_desktop_stylesheets(Vec::new());
    active.set(true);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), WHITE);
    h.app().set_desktop_stylesheets(vec![rules]);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), BLUE);
    checked.set(Checked::False);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), RED);
    visible.set(false);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), WHITE);
    slotted.set(false);
    checked.set(Checked::True);
    visible.set(true);
    h.frame();
    assert_eq!(pixel(&h, INSIDE), RED);
    h.assert_matches_full_repaint();
}

#[test]
fn a_style_slot_can_start_a_transition_on_a_dynamic_class() {
    use std::time::Duration;
    let active = RwSignal::new(false);
    let binding = active.clone();
    let mut h = Harness::new(120.0, 80.0, 1.0, move || {
        panel().row().child(square().style_slot("tile")).child(
            square()
                .style_slot("alert")
                .class_if("active", move || binding.get()),
        )
    });
    h.app().add_stylesheet(sheet(
        "spring.css",
        "tile { background: red; }
         alert.active { background: blue; transition: spring(smooth); }",
    ));
    let alert = Point { x: 56.0, y: 16.0 };
    h.frame();
    assert_eq!(pixel(&h, alert), RED);
    active.set(true);
    h.frame();
    assert_eq!(pixel(&h, alert), RED);
    h.advance(Duration::from_millis(80));
    assert_ne!(pixel(&h, alert), RED);
    assert_ne!(pixel(&h, alert), BLUE);
    h.advance(Duration::from_secs(3));
    assert_eq!(pixel(&h, alert), BLUE);
    assert_eq!(pixel(&h, INSIDE), RED);
}
