//! How long the pointer rests before a tooltip shows, for the app and for one
//! node.

use std::time::Duration;

use smudge_core::element::{Element, TOOLTIP_DELAY};
use smudge_core::geometry::Point;
use smudge_core::semantics::Role;
use smudge_core::style::px;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const MS: Duration = Duration::from_millis(1);

fn scene(node: impl Fn(Element<Panel>) -> Element<Panel> + 'static) -> Harness {
    let mut window = Harness::new(100.0, 100.0, 1.0, move || {
        let host = panel().width(px(20.0)).height(px(20.0));
        panel().child(node(host))
    });
    window.frame();
    window
}

fn tip() -> Element<Panel> {
    panel().width(px(10.0)).height(px(10.0)).role(Role::Tooltip)
}

/// Moves the pointer onto the node, and returns whether its tooltip shows
/// after `delay` and not a millisecond before.
fn shows_after(window: &mut Harness, delay: Duration) -> bool {
    let shows = |window: &mut Harness| {
        window.settle();
        let nodes = window.app().semantics_nodes();
        nodes.iter().any(|node| node.role == Role::Tooltip)
    };
    window.move_to(Point { x: 90.0, y: 90.0 });
    assert!(!shows(window));
    window.move_to(Point { x: 10.0, y: 10.0 });
    window.advance(delay.saturating_sub(MS));
    if !delay.is_zero() && shows(window) {
        return false;
    }
    window.advance(MS);
    shows(window)
}

#[test]
fn the_app_sets_how_long_the_pointer_rests() {
    let mut window = scene(|node| node.tooltip(tip));
    assert!(shows_after(&mut window, TOOLTIP_DELAY));
    window.app().set_tooltip_delay(MS * 200);
    assert!(shows_after(&mut window, MS * 200));
    window.app().set_tooltip_delay(Duration::ZERO);
    assert!(shows_after(&mut window, Duration::ZERO));
}

#[test]
fn a_node_goes_before_the_app_in_either_order() {
    let mut first = scene(|node| node.tooltip_delay(MS * 50).tooltip(tip));
    let mut last = scene(|node| node.tooltip(tip).tooltip_delay(MS * 50));
    for window in [&mut first, &mut last] {
        assert!(shows_after(window, MS * 50));
        window.app().set_tooltip_delay(MS * 900);
        assert!(shows_after(window, MS * 50));
    }
}
