use smudge::core::theme::ColorScheme;
use smudge::text::{FontFamily, GenericFamily};
use smudge_test::Harness;

use super::*;

fn form_png(direction: WritingDirection) -> Vec<u8> {
    let mut system = TextSystem::bundled_only();
    let names = system
        .register_font(
            include_bytes!("../../../smudge-test/assets/fonts/SmudgeHebrewTest-Regular.ttf")
                .as_slice(),
        )
        .expect("the Hebrew fixture registers");
    system
        .prefer_family(GenericFamily::SansSerif, &names[0])
        .expect("the registered family can be selected");
    system.install();

    let mut harness =
        Harness::with_clear_color(WINDOW_SIZE.width, WINDOW_SIZE.height, 1.0, CLEAR, || {
            provide_text_style(TextStyle {
                family: FontFamily::from(GenericFamily::SansSerif),
                ..TextStyle::default()
            });
            form(
                RwSignal::new("נועה לוי".into()),
                RwSignal::new("noa@example.test".into()),
            )
        });
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.app().set_writing_direction(direction);
    harness.settle();
    harness.png()
}

#[test]
fn the_form_in_left_to_right_layout() {
    insta::assert_binary_snapshot!(".png", form_png(WritingDirection::LeftToRight));
}

#[test]
fn the_form_in_right_to_left_layout() {
    insta::assert_binary_snapshot!(".png", form_png(WritingDirection::RightToLeft));
}
