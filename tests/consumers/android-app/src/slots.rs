//! Views of Android between the buttons of the app, for a keyboard and a screen
//! reader that go through both. Some of them take the focus, one does not, one
//! goes away, one scrolls out of sight, one stands in a list and one in a dialog.
//! One hides when something covers it.
//! Three elements in a row show no view, because their handler makes none, because
//! they are round and because another one has their view.

use consumer_android_bridge::hosted::sized;
use smudge::android::bridge::{bridge, hosted_view};
use smudge::core::style::{Edges, Length};
use smudge::prelude::*;
use smudge::widgets::{scroll, virtual_list};

/// Builds the scene.
pub(crate) fn view() -> impl IntoElement + 'static {
    let (stays, open) = (RwSignal::new(true), RwSignal::new(false));
    let (shown, close) = (stays.clone(), open.clone());
    let opens = open.clone();
    let views = bridge("dev.smudge.echo.Views");
    let (note, field) = (views.view("note").hide_when_covered(), views.view("field"));
    let covered = RwSignal::new(false);
    let covers = covered.clone();
    let asked = open.clone();
    views.on_event(move |event| asked.set(event == b"dialog"));
    let small = |name| {
        hosted_view(&views.view(name))
            .width(px(20.0))
            .height(px(20.0))
    };
    let after = row()
        .child(small("none"))
        .child(small("row 3").corner_radius(4.0))
        .child(hosted_view(&note).width(px(20.0)).height(px(20.0)))
        .child(show(move || shown.get(), || sized("row 5", 40.0, 30.0)))
        .child(button("Remove").on_press(move || stays.set(false)))
        .child(button("Ask").on_press(move || opens.set(true)))
        .child(button("Cover").on_press(move || covers.update(|covers| *covers = !*covers)));
    let area = scroll(
        column()
            .child(hosted_view(&field).height(px(40.0)).shrink(0.0))
            .child(panel().height(px(200.0)).shrink(0.0)),
    );
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .safe_area_padding()
        .background(ColorToken::SURFACE)
        .child(button("Before"))
        .child(sized("pair", 240.0, 60.0))
        .child(button("Between"))
        .child(
            panel()
                .child(hosted_view(&note).width(px(240.0)).height(px(70.0)))
                .child(corner().hidden(move || !covered.get())),
        )
        .child(sized("row 1", 40.0, 30.0))
        .child(button("After"))
        .child(after)
        .child(area.height(px(40.0)).accessible_label("Area"))
        .child(rows())
        .child(modal(open, move || {
            let close = close.clone();
            column()
                .padding(px(20.0))
                .background(ColorToken::SURFACE)
                .accessible_label("Dialog")
                .child(sized("row 2", 40.0, 40.0))
                .child(button("Close").on_press(move || close.set(false)))
        }))
}

/// Lies over a part of the view beside it.
fn corner() -> Element<Panel> {
    panel()
        .absolute()
        .inset(Edges {
            left: px(0.0),
            top: px(0.0),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .width(px(20.0))
        .height(px(20.0))
        .background(ColorToken::ACCENT)
}

fn rows() -> Element<ScrollView> {
    virtual_list(
        || 40,
        60.0,
        |row| match row {
            1 => sized("row 7", 240.0, 60.0).into_any(),
            _ => label(format!("Line {row}")).into_any(),
        },
    )
    .grow(1.0)
    .accessible_label("Lines")
}
