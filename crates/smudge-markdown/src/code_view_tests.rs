use std::rc::Rc;

use smudge_text::{TextStyle, TextSystem};

use super::{MEASURED_LINES, Source, Widths};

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
