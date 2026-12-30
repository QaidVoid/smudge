use smudge_core::geometry::{Color, Point};
use smudge_core::path::{LineCap, LineJoin};
use smudge_core::style::{Align, Edges, Length, Style};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorToken, CornerRadii, SpaceToken, Spacing};
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::style_lines;

#[test]
fn only_the_properties_that_differ_from_the_default_are_listed() {
    assert!(style_lines(&Style::default()).is_empty());

    let mut style = Style::default();
    style.layout.width = Length::Px(120.0);
    style.layout.height = Length::Percent(50.0);
    style.layout.padding = Edges {
        top: Length::Px(4.0).into(),
        right: Length::Px(8.0).into(),
        bottom: Length::Px(4.0).into(),
        left: Length::Px(8.0).into(),
    }
    .into();
    style.layout.gap = Spacing {
        width: Length::Px(6.0).into(),
        height: Length::Px(2.0).into(),
    };
    style.layout.border_width = Edges::all(1.0).into();
    style.layout.align_self = Some(Align::Center);
    style.paint.background = Some(Color::rgba(16, 32, 48, 128).into());
    style.text.color = Some(ColorToken::ACCENT.into());
    style.paint.underline = true;
    style.paint.stroke_cap = Some(LineCap::Butt);
    style.paint.stroke_join = Some(LineJoin::Bevel);
    style.paint.stroke_width = Some(2.5);
    style.paint.corner_radius = CornerRadii::all(6.0).into();
    assert_eq!(
        style_lines(&style),
        [
            ("width", String::from("120px")),
            ("height", String::from("50%")),
            ("padding", String::from("4px 8px")),
            ("gap", String::from("2px 6px")),
            ("align self", String::from("Center")),
            ("border", String::from("1px")),
            ("background", String::from("#10203080")),
            ("text color", String::from("theme accent")),
            ("stroke cap", String::from("Butt")),
            ("stroke join", String::from("Bevel")),
            ("stroke width", String::from("2.5px")),
            ("underline", String::from("on")),
            ("radius", String::from("6px")),
        ]
    );
}

#[test]
fn spacing_lines_show_the_token_name_alongside_literal_values() {
    let mut style = Style::default();
    let small = SpaceToken::SMALL;
    let medium = SpaceToken::MEDIUM;
    style.layout.padding = Edges::all(small.into()).into();
    style.layout.margin = Edges {
        top: medium.into(),
        right: Length::Percent(5.0).into(),
        bottom: medium.into(),
        left: Length::Percent(5.0).into(),
    }
    .into();
    style.layout.gap = Spacing {
        width: small.into(),
        height: Length::Px(4.0).into(),
    };
    assert_eq!(
        style_lines(&style),
        [
            ("padding", format!("theme {}", small.0)),
            ("margin", format!("theme {} 5%", medium.0)),
            ("gap", format!("4px theme {}", small.0)),
        ]
    );
}

#[test]
fn the_motion_that_a_sheet_sets_is_listed() {
    let mut window = Harness::new(40.0, 40.0, 1.0, || panel().style_name("page"));
    let css = "page { animation-duration: 1500ms; fade: spring(200 20 1); }";
    window
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", css));
    window.frame();
    let middle = Point { x: 20.0, y: 20.0 };
    let page = window.app().node_at(middle).expect("the page is there");
    let details = window.app().node_details(page).expect("the page is live");
    let lines = style_lines(&details.resolved);
    for line in [
        ("animation duration", String::from("1.5s")),
        ("fade", String::from("spring(200 20 1)")),
    ] {
        assert!(lines.contains(&line), "{lines:?}");
    }
}
