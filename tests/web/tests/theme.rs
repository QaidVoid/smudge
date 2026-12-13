//! Exercises initial and live browser color scheme reports through the canvas.

#![cfg(target_arch = "wasm32")]

use std::{cell::Cell, rc::Rc};

use js_sys::Function;
use smudge::prelude::*;
use wasm_bindgen::{JsCast, prelude::wasm_bindgen};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, Window};

mod support;
use support::wait_for_present;

wasm_bindgen_test_configure!(run_in_browser);

// Only the color scheme query is controlled. Both window.theme() and the
// event listener read the same real MediaQueryList with a test-owned match.
#[wasm_bindgen(inline_js = r#"
export function startDarkScheme() {
    const query = "(prefers-color-scheme: dark)";
    const original = window.matchMedia;
    const own = Object.getOwnPropertyDescriptor(window, "matchMedia");
    const list = original.call(window, query);
    let dark = true;
    Object.defineProperty(list, "matches", { get: () => dark });
    window.matchMedia = (rule) => rule === query ? list : original.call(window, rule);
    return () => {
        dark = false;
        list.dispatchEvent(new Event("change"));
        if (own) Object.defineProperty(window, "matchMedia", own);
        else delete window.matchMedia;
    };
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = startDarkScheme)]
    fn start_dark_scheme() -> Function;
}

const LIGHT_CLEAR: Color = Color::rgb(220, 230, 240);
const DARK_CLEAR: Color = Color::rgb(10, 20, 30);

fn canvas_colors(window: &Window) -> [Color; 2] {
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
        .expect("get the presentation context")
        .expect("the canvas has a 2D context")
        .dyn_into::<CanvasRenderingContext2d>()
        .expect("2D canvas context");
    [canvas.width() / 4, canvas.width() * 3 / 4].map(|x| {
        let image = context
            .get_image_data(f64::from(x), f64::from(canvas.height() / 2), 1.0, 1.0)
            .expect("read a canvas pixel")
            .data()
            .0;
        Color::rgba(image[0], image[1], image[2], image[3])
    })
}

#[wasm_bindgen_test]
async fn browser_preference_sets_the_first_frame_and_updates_live() {
    let switch_to_light = start_dark_scheme();
    let window = web_sys::window().expect("browser window");
    let frames = Rc::new(Cell::new(0));
    let first = Rc::new(Cell::new(None));
    let (presented, first_sample, page) = (frames.clone(), first.clone(), window.clone());
    run_with(
        WindowOptions {
            size: Size {
                width: 96.0,
                height: 64.0,
            },
            on_frame: Some(Rc::new(move |_, _| {
                if presented.get() == 0 {
                    first_sample.set(Some(canvas_colors(&page)));
                }
                presented.set(presented.get() + 1);
            })),
            ..WindowOptions::default()
        },
        || {
            panel().child(
                panel()
                    .width(pct(50.0))
                    .height(pct(100.0))
                    .background(ColorToken::SURFACE),
            )
        },
        |app| {
            use smudge::core::stylesheet::Stylesheet;
            use smudge::core::theme::ColorScheme;
            app.add_stylesheet(
                Stylesheet::new()
                    .tokens(|t| {
                        t.color(ColorToken::WINDOW, LIGHT_CLEAR);
                    })
                    .tokens_for(ColorScheme::Dark, |t| {
                        t.color(ColorToken::WINDOW, DARK_CLEAR);
                    }),
            );
        },
    )
    .expect("spawn the theme fixture");

    wait_for_present(&window, &frames, 0).await;
    assert_eq!(
        first.get(),
        Some([Theme::dark().color(ColorToken::SURFACE), DARK_CLEAR]),
        "the very first frame uses the browser's dark theme and clear color"
    );

    let previous = frames.get();
    switch_to_light
        .call0(&wasm_bindgen::JsValue::UNDEFINED)
        .expect("dispatch a light preference change");
    wait_for_present(&window, &frames, previous).await;
    assert_eq!(
        canvas_colors(&window),
        [Theme::light().color(ColorToken::SURFACE), LIGHT_CLEAR],
        "a browser preference change repaints the theme and clear color"
    );
}
