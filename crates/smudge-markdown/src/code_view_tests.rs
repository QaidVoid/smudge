use std::rc::Rc;

use smudge_core::geometry::Color;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextStyle, TextSystem};

use super::{MEASURED_LINES, Source, Widths, code_view};

#[test]
fn width_updates_shape_only_the_changed_suffix_and_drop_stale_maxima() {
    TextSystem::bundled_only().install();
    let style = TextStyle::default();
    let mut widths = Widths::default();
    let initial = "narrow\n".repeat(1000);
    let baseline = widths.update(Rc::new(Source::new(initial.clone())), &style);
    MEASURED_LINES.set(0);
    let appended = format!("{initial}{}\n", "wide ".repeat(20));
    let wide = widths.update(Rc::new(Source::new(appended)), &style);
    assert_eq!(MEASURED_LINES.get(), 2);
    assert!(wide > baseline);
    MEASURED_LINES.set(0);
    let restored = widths.update(Rc::new(Source::new(initial)), &style);
    assert_eq!(MEASURED_LINES.get(), 1);
    assert_eq!(baseline, restored);
}

#[test]
fn recoloring_a_source_view_reuses_every_measured_line() {
    TextSystem::bundled_only().install();
    let ink = RwSignal::new(Color::BLACK);
    let read = ink.clone();
    MEASURED_LINES.set(0);
    let mut harness = Harness::new(200.0, 80.0, 1.0, move || {
        panel()
            .text_color(move || read.get().into())
            .child(code_view("line\n".repeat(100), ""))
    });
    harness.frame();
    harness.settle();
    assert_eq!(MEASURED_LINES.get(), 101);
    MEASURED_LINES.set(0);
    ink.set(Color::rgb(123, 45, 67));
    let changed = harness.frame();
    harness.settle();
    assert_eq!(MEASURED_LINES.get(), 0);
    assert!(changed.nodes_painted > 0 && !changed.layout_ran);
}
