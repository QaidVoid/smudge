//! Rows at places of their own draw as if their coordinates held the places.

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, PixelRect, Point};
use smudge_core::paint::{DisplayList, ExternalTable};
use smudge_cpu::CpuRenderer;
use smudge_test::drawn::glyph_ops;
use smudge_test::places::{line_at, placed_rows, without_places};
use smudge_text::{TextLayout, TextStyle, TextSystem};

/// Draws `list` over white, and then `areas` again over that.
fn draw(list: &DisplayList, scale: f32, areas: &[PixelRect]) -> Vec<u8> {
    let (width, height) = ((130.0 * scale) as u32, (90.0 * scale) as u32);
    let full = [PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }];
    let mut renderer = CpuRenderer::new(width, height);
    for (damage, full) in [(&full[..], true), (areas, false)] {
        renderer.render(&FrameOutput {
            list,
            externals: &ExternalTable::default(),
            damage,
            full,
            clear_color: Color::WHITE,
            scale,
        });
    }
    renderer.pixels().to_vec()
}

/// The edge of a path may differ in a few pixels, because its points take the
/// place and the scroll in one sum, which rounds in another last bit.
#[test]
fn a_place_draws_like_coordinates_that_hold_it() {
    TextSystem::bundled_only().install();
    let runs = TextLayout::new("Row gy", &TextStyle::default(), None).paint_runs();
    let text = glyph_ops(runs, Point { x: 5.0, y: 4.0 }, Color::BLACK).remove(0);
    let areas = [PixelRect {
        x: 9,
        y: 21,
        width: 70,
        height: 33,
    }];
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for scroll in (0..100).map(|step| step as f32 * 0.4) {
            let list = placed_rows(&text, Point { x: 0.0, y: scroll });
            let drawn = draw(&list, scale, &areas);
            assert!(drawn.iter().any(|byte| *byte < 200), "the rows show");
            let flat = draw(&without_places(&list), scale, &areas);
            let apart = drawn.iter().zip(&flat);
            let apart = apart.map(|(one, other)| one.abs_diff(*other));
            assert!(
                apart.clone().all(|by| by <= 8) && apart.filter(|by| *by > 0).count() <= 16,
                "scale {scale}, scrolled by {scroll}"
            );
        }
    }
}

#[test]
fn a_row_at_a_far_place_draws_where_the_scroll_brings_it() {
    let [near, far] = [0.0, 16_777_216.0].map(|place| draw(&line_at(place), 1.0, &[]));
    assert!(near.iter().any(|byte| *byte < 200), "the line shows");
    assert!(near == far);
}
