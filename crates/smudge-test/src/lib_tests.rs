//! Tests for what a harness holds on to.

use smudge_core::widget::panel;
use smudge_core::window::{SurfaceState, WindowAttributes};

use super::Harness;

#[test]
fn a_closed_surface_leaves_no_pixels_behind() {
    let mut harness = Harness::new(40.0, 20.0, 1.0, panel);
    for _ in 0..5 {
        let opened = harness.app().open_surface(WindowAttributes::new(), panel);
        harness.surface(opened.id()).frame();
        assert_eq!(harness.others.len(), 1);
        harness
            .app()
            .set_surface_state(opened.id(), SurfaceState::Closed);
    }
}
