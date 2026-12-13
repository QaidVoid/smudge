//! An image gallery with file and byte loading, SVG, GIF and Markdown.
//!
//! Run on desktop with
//! `cargo run -p smudge --example images --features image-gif,image-svg,markdown`.
//! Move the window between displays with different scales to see the compass
//! rasterize again. The missing file is intentional.

use smudge::core::theme::ColorScheme;
use std::path::{Path, PathBuf};

use smudge::image::{ImageSource, LoadState, load_image, load_image_bytes, load_svg_bytes};
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge::prelude::*;

const WINDOW_SIZE: Size = Size {
    width: 660.0,
    height: 760.0,
};
const CLEAR: Color = Color::rgb(16, 17, 21);
const MOUNTAINS: &[u8] = include_bytes!("images/mountains.png");
const ORBIT: &[u8] = include_bytes!("images/orbit.gif");
const COMPASS: &[u8] = include_bytes!("images/compass.svg");
const FIELD_NOTE: &str = r#"# Evening on the ridge

Start at the meadow and follow the **west trail** to the lookout. The last climb opens up a view of the whole valley.

![A mountain range at sunset](mountains)

> Last light over the western ridge.

| Trail details | |
| --- | --- |
| Distance | 3 km out and back |
| Terrain | Meadow path and rocky steps |
| Best light | The hour before sunset |
"#;

fn asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/images")
        .join(name)
}

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowOptions {
            title: String::from("Smudge images"),
            size: WINDOW_SIZE,
            clear_color: CLEAR.into(),
            ..WindowOptions::default()
        },
        gallery,
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}

fn gallery() -> impl IntoElement {
    scroll(
        column()
            .width(pct(100.0))
            .padding(px(16.0))
            .gap(Size {
                width: 0.0,
                height: 12.0,
            })
            .child(label("Image gallery").text_size(24.0))
            .child(label("The status below each picture follows the loader."))
            .child(
                row()
                    .wrap(true)
                    .gap(Size {
                        width: 12.0,
                        height: 12.0,
                    })
                    .child(card(
                        "PNG file",
                        load_image(asset("mountains.png")),
                        160.0,
                        100.0,
                    ))
                    .child(card("PNG bytes", load_image_bytes(MOUNTAINS), 160.0, 100.0))
                    .child(card(
                        "Scale-aware SVG",
                        load_svg_bytes(COMPASS, 96.0),
                        96.0,
                        96.0,
                    ))
                    .child(card("Animated GIF", load_image_bytes(ORBIT), 112.0, 112.0))
                    .child(card(
                        "Missing file",
                        load_image(asset("missing.png")),
                        160.0,
                        100.0,
                    )),
            )
            .child(label("Markdown field note").text_size(18.0))
            .child(field_note()),
    )
}

fn field_note() -> impl IntoElement {
    let document = MarkdownSource::new();
    document.push(FIELD_NOTE);
    document.finish();
    let options = MarkdownOptions::default().images(|destination| match destination {
        "mountains" => load_image_bytes(MOUNTAINS),
        _ => load_image_bytes(Vec::new()),
    });
    panel()
        .width(pct(100.0))
        .padding(px(16.0))
        .corner_radius(8.0)
        .background(ColorToken::SURFACE)
        .child(
            markdown(&document, options)
                .height(px(350.0))
                .width(pct(100.0)),
        )
}

fn card(title: &'static str, source: ImageSource, width: f32, height: f32) -> impl IntoElement {
    let status = source.clone();
    let placeholder = source.clone();
    column()
        .width(px(194.0))
        .padding(px(12.0))
        .gap(Size {
            width: 0.0,
            height: 6.0,
        })
        .align_items(Align::Start)
        .corner_radius(8.0)
        .background(ColorToken::SURFACE)
        .child(label(title).weight(FontWeight::SEMI_BOLD))
        .child(
            image(source)
                .width(px(width))
                .height(px(height))
                .corner_radius(6.0)
                .background(move || match placeholder.state() {
                    LoadState::Failed(_) => Color::rgb(92, 36, 43).into(),
                    _ => Color::rgb(48, 50, 56).into(),
                }),
        )
        .child(label(move || match status.state() {
            LoadState::Loading => String::from("Loading…"),
            LoadState::Ready(picture) => format!("{} × {} px", picture.width(), picture.height()),
            LoadState::Failed(error) => error.to_string(),
            _ => String::new(),
        }))
}

#[cfg(all(test, feature = "bundled-fonts", not(target_arch = "wasm32")))]
#[path = "images/images_tests.rs"]
mod tests;
