//! Mirrors docs/guide/layout.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use smudge::prelude::*;


#[test]
fn toolbar() {
    use smudge::prelude::*;
    
    let toolbar = row()
        .padding_xy(8.0)
        .gap(8.0)
        .align_items(Align::Center)
        .child(button("Open"))
        .child(button("Save").primary())
        .child(spacer())
        .child(label("Ready"));
}

#[test]
fn children() {
    let list = column().children(["Red", "Green", "Blue"].map(label));
}

#[test]
fn view_helpers() {
    use smudge::prelude::*;

    fn email_field(email: RwSignal<String>) -> Element<TextInput> {
        text_input(email)
            .accessible_label("Email")
            .placeholder("you@example.com")
    }

    fn form_actions(save: impl FnMut() + 'static) -> impl IntoElement {
        row().child(button("Save").primary().on_press(save))
    }

    let email = RwSignal::new(String::new());
    let form = column()
        .child(email_field(email).width(px(240.0)))
        .child(form_actions(|| {}));
}

#[test]
fn sidebar() {
    let sidebar = column()
        .width(px(240.0))
        .height(pct(100.0))
        .min_width(px(180.0))
        .padding(px(12.0));
}

#[test]
fn header() {
    let header = row()
        .justify_content(Justify::SpaceBetween)
        .align_items(Align::Center)
        .padding_xy(Size::new(16.0, 8.0))
        .child(label("Inbox"))
        .child(button("Compose").primary());
}

#[test]
fn grid_form() {
    use smudge::core::style::Track;
    
    let name = RwSignal::new(String::new());
    
    let form = grid([Track::Px(110.0), Track::Fr(1.0)])
        .gap(Size::new(12.0, 8.0))
        .child(label("Name"))
        .child(text_input(name));
}

#[test]
fn languages_of_the_app() {
    use smudge::commands;
    use smudge::prelude::*;

    fn greeting() -> String {
        match commands::language().as_deref() {
            Some("ar") => "مرحبا",
            Some("fr") => "Bonjour",
            _ => "Hello",
        }
        .into()
    }

    fn main() -> Result<(), PlatformError> {
        run(
            WindowOptions::new("Hello", Size::new(320.0, 160.0)).languages(["en", "ar", "fr"]),
            || column().padding(px(16.0)).child(label(greeting)),
        )
    }
}

#[test]
fn right_to_left_interfaces() {
    use smudge::prelude::*;

    fn main() -> Result<(), PlatformError> {
        run_with(
            WindowOptions::default(),
            || {
                column()
                    .padding(px(16.0))
                    .align_items(Align::Start)
                    .child(label("Email"))
                    .child(
                        text_input(RwSignal::new(String::new()))
                            .placeholder("you@example.test")
                            .width(px(220.0))
                            .writing_direction(WritingDirection::LeftToRight),
                    )
                    .child(row().child(button("Save").primary()).child(button("Cancel")))
            },
            |app| app.set_writing_direction(WritingDirection::RightToLeft),
        )
    }
}

#[test]
fn badge() {
    use smudge::core::style::Edges;
    
    let badge = panel()
        .absolute()
        .inset(Edges { top: px(-4.0), right: px(-4.0), bottom: Length::Auto, left: Length::Auto })
        .size(Size::new(12.0, 12.0))
        .corner_radius(6.0)
        .background(Color::rgb(255, 64, 64));
}

#[test]
fn pinned() {
    let anchor = RwSignal::new(Some((1, 100.0)));
    let pinned = anchor.clone();
    
    let rows = column()
        .pin_child(move || pinned.get())
        .child(label("Grows as it wraps"))
        .child(label("Stays 100 pixels down"));
}


#[test]
fn logical_edges_and_corners() {
    use smudge::prelude::*;

    let card = panel()
        .padding_edges(EdgeValues::Logical {
            top: 8.0,
            bottom: 8.0,
            start: 16.0,
            end: 6.0,
        })
        .corner_radii(CornerValues::Logical {
            start_start: 12.0.into(),
            start_end: 4.0.into(),
            end_start: 12.0.into(),
            end_end: 4.0.into(),
        })
        .child(label("Starts on the leading edge"));
    drop(card);
}

#[test]
fn sticky_column() {
    let table = scroll(
        row()
            .child(
                panel()
                    .background(ColorToken::SURFACE)
                    .sticky(Edge::Start)
                    .child(label("Name")),
            )
            .child(panel().width(px(900.0))),
    )
    .axis(ScrollAxis::Horizontal);
}
