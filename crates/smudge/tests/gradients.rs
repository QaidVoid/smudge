//! What the gradients of a stylesheet and of a builder look like in a page.

use std::rc::Rc;

use insta::assert_binary_snapshot;
use smudge::core::stylesheet::Stylesheet;
use smudge::core::theme::ColorScheme;
use smudge::prelude::*;
use smudge_test::Harness;

const SHEET: &str = "
.hero { background: linear-gradient(160deg, var(--accent), #7846dc 70%, #e65a8c); }
.ring { border: 3px solid conic-gradient(from 90deg, #40b0ff, #8040ff, #40b0ff); }
.title { color: linear-gradient(to right, var(--accent), #e65a8c); }
.stripes { background: repeating-linear-gradient(45deg, #222 0 6px, #333 6px 12px); }
.disc { background: radial-gradient(circle at 30% 30%, white, var(--accent)); }
";

fn page() -> Element<Panel> {
    let block = |class: &'static str| {
        let block = panel().class(class).width(px(64.0)).height(px(40.0));
        block.shrink(0.0).corner_radius(8.0)
    };
    let shade = BoxGradient::linear(180.0)
        .with_color(ColorToken::SURFACE)
        .with_color(ColorToken::SURFACE_HOVER);
    let plain = SpanStyle::default;
    let (bold, green) = (
        Some(smudge::text::FontWeight::BOLD),
        Color::rgb(20, 150, 80),
    );
    let spans: Rc<[Span]> = Rc::new([
        Span::new("One gradient runs through ", plain()),
        Span::new(
            "bold",
            SpanStyle {
                weight: bold,
                ..plain()
            },
        ),
        Span::new(" and ", plain()),
        Span::new(
            "around a color",
            SpanStyle {
                color: Some(green.into()),
                ..plain()
            },
        ),
        Span::new(" across every line.", plain()),
    ]);
    let spans = rich_text(spans);
    panel()
        .column()
        .width(pct(100.0))
        .height(pct(100.0))
        .padding(px(14.0))
        .gap(px(10.0))
        .background_gradient(shade)
        .child(label("Gradients").class("title").font_size(30.0))
        .child(spans.class("title"))
        .child(
            panel()
                .gap(px(10.0))
                .child(block("hero"))
                .child(block("ring"))
                .child(block("stripes"))
                .child(block("disc")),
        )
}

fn picture(scheme: ColorScheme) -> Vec<u8> {
    let sheet = Stylesheet::parse("gradients.css", SHEET);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(320.0, 170.0, 2.0, page);
    harness.app().add_stylesheet(sheet);
    harness.app().set_color_scheme(Some(scheme));
    harness.frame();
    harness.png()
}

#[test]
fn a_page_with_gradients_in_the_light_theme() {
    assert_binary_snapshot!(".png", picture(ColorScheme::Light));
}

#[test]
fn a_page_with_gradients_in_the_dark_theme() {
    assert_binary_snapshot!(".png", picture(ColorScheme::Dark));
}
