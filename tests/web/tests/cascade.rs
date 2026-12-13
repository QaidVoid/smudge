//! Exercises initial and reactive stylesheet application in a real canvas.

#![cfg(target_arch = "wasm32")]

use std::{cell::Cell, rc::Rc};

use smudge::core::stylesheet::Stylesheet;
use smudge::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, Window};

mod support;
use support::wait_for_present;

wasm_bindgen_test_configure!(run_in_browser);

fn canvas_color(window: &Window) -> Color {
    let canvas = window
        .document()
        .expect("browser document")
        .query_selector("canvas")
        .expect("query canvas")
        .expect("app canvas")
        .dyn_into::<HtmlCanvasElement>()
        .expect("HTML canvas");
    let context = canvas
        .get_context("2d")
        .expect("get presentation context")
        .expect("2D canvas")
        .dyn_into::<CanvasRenderingContext2d>()
        .expect("2D context");
    let pixel = context
        .get_image_data(
            f64::from(canvas.width() / 2),
            f64::from(canvas.height() / 2),
            1.0,
            1.0,
        )
        .expect("read an interior pixel")
        .data()
        .0;
    Color::rgba(pixel[0], pixel[1], pixel[2], pixel[3])
}

#[wasm_bindgen_test]
async fn a_sheet_styles_the_first_frame_and_updates_live() {
    let window = web_sys::window().expect("browser window");
    let frames = Rc::new(Cell::new(0));
    let first = Rc::new(Cell::new(None));
    let (presented, first_sample, page) = (frames.clone(), first.clone(), window.clone());
    let accent = RwSignal::new(false);
    let binding = accent.clone();
    run_with(
        WindowOptions {
            size: Size {
                width: 96.0,
                height: 64.0,
            },
            on_frame: Some(Rc::new(move |_, _| {
                if presented.get() == 0 {
                    first_sample.set(Some(canvas_color(&page)));
                }
                presented.set(presented.get() + 1);
            })),
            ..WindowOptions::default()
        },
        || {
            panel().child(
                panel()
                    .width(pct(100.0))
                    .height(pct(100.0))
                    .style_name("canvas-demo")
                    .default_stylesheet(Stylesheet::parse(
                        "default.css",
                        "canvas-demo { background: #215457; }",
                    )),
            )
        },
        move |app| {
            app.bind_stylesheet(move || {
                Stylesheet::parse(
                    "demo.css",
                    if binding.get() {
                        "canvas-demo { background: #7e2e52; }"
                    } else {
                        ""
                    },
                )
            });
        },
    )
    .expect("mount the stylesheet fixture");
    wait_for_present(&window, &frames, 0).await;
    assert_eq!(first.get(), Some(Color::rgb(0x21, 0x54, 0x57)));
    let previous = frames.get();
    accent.set(true);
    wait_for_present(&window, &frames, previous).await;
    assert_eq!(canvas_color(&window), Color::rgb(0x7e, 0x2e, 0x52));
}
