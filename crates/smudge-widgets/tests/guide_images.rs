//! Renders the images of the scrollbars in `docs/guide/widgets.md` with the
//! CPU renderer and the bundled fonts.
//!
//! The test is ignored, so the gates never rewrite the images. Run it on
//! purpose after a change to the look of a scrollbar, and review the new
//! images: `cargo test -p smudge-widgets --test guide_images -- --ignored`.

use std::time::Duration;

use smudge_core::geometry::Point;
use smudge_core::style::px;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::{column, scroll};

/// Writes what `harness` shows to `docs/public/<name>`.
fn save(harness: &Harness, name: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/public")
        .join(name);
    std::fs::write(path, harness.png()).expect("the image is written");
}

#[test]
#[ignore = "rewrites the guide's images"]
fn render_the_guide_images() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(200.0, 160.0, 2.0, || {
        let rows = (1..=20).map(|row| label(format!("Row {row}")));
        scroll(column().padding(px(16.0)).gap(px(12.0)).children(rows)).height(px(160.0))
    });
    harness.settle();
    save(&harness, "scrollbar-mouse.png");

    harness.touch_down(1, Point { x: 80.0, y: 140.0 });
    harness.touch_move(1, Point { x: 80.0, y: 40.0 });
    harness.advance(Duration::from_millis(200));
    save(&harness, "scrollbar-finger.png");

    harness.touch_up(1, Point { x: 80.0, y: 40.0 });
    harness.settle();
    harness.advance(Duration::from_millis(800));
    while harness.app().is_animating() {
        harness.advance(Duration::from_millis(16));
    }
    save(&harness, "scrollbar-rest.png");
}
