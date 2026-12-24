//! Exercises the initial and the changed languages of the browser through the
//! canvas.

#![cfg(target_arch = "wasm32")]

use std::{cell::Cell, rc::Rc};

use js_sys::Function;
use smudge::commands;
use smudge::core::reactive::RenderEffect;
use smudge::prelude::*;
use wasm_bindgen::{JsCast, prelude::wasm_bindgen};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, Window};

mod support;
use support::wait_for_present;

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r#"
export function speakArabic() {
    let languages = ["fr-FR", "ar-EG", "en-US"];
    Object.defineProperty(navigator, "languages", { get: () => languages });
    return () => {
        languages = ["en-US", "ar-EG"];
        window.dispatchEvent(new Event("languagechange"));
    };
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = speakArabic)]
    fn speak_arabic() -> Function;
}

const START: Color = Color::rgb(200, 30, 30);
const WINDOW: Color = Color::rgb(220, 230, 240);

/// The colors near the left and the right edge.
fn edges(window: &Window) -> [Color; 2] {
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
    [canvas.width() / 8, canvas.width() * 7 / 8].map(|x| {
        let image = context
            .get_image_data(f64::from(x), f64::from(canvas.height() / 2), 1.0, 1.0)
            .expect("read a canvas pixel")
            .data()
            .0;
        Color::rgba(image[0], image[1], image[2], image[3])
    })
}

#[wasm_bindgen_test]
async fn the_languages_of_the_browser_decide_the_first_frame_and_change_live() {
    let speak_english = speak_arabic();
    let window = web_sys::window().expect("browser window");
    let frames = Rc::new(Cell::new(0));
    let first = Rc::new(Cell::new(None));
    let shown = RwSignal::new(None);
    let (presented, first_sample, page) = (frames.clone(), first.clone(), window.clone());
    let told = shown.clone();
    run(
        WindowOptions {
            window: WindowAttributes::new()
                .size(Size::new(96.0, 64.0))
                .clear_color(WINDOW),
            languages: vec!["en".into(), "ar".into()],
            on_frame: Some(Rc::new(move |_, _| {
                if presented.get() == 0 {
                    first_sample.set(Some(edges(&page)));
                }
                presented.set(presented.get() + 1);
            })),
            ..WindowOptions::default()
        },
        move || {
            RenderEffect::new(move || told.set(commands::language()));
            row().child(
                panel()
                    .width(pct(25.0))
                    .height(pct(100.0))
                    .background(START),
            )
        },
    )
    .expect("spawn the language fixture");

    wait_for_present(&window, &frames, 0).await;
    assert_eq!(
        first.get(),
        Some([WINDOW, START]),
        "Arabic starts on the right"
    );
    assert_eq!(shown.get().as_deref(), Some("ar"));

    let previous = frames.get();
    speak_english
        .call0(&wasm_bindgen::JsValue::UNDEFINED)
        .expect("change the languages");
    wait_for_present(&window, &frames, previous).await;
    assert_eq!(
        edges(&window),
        [START, WINDOW],
        "English starts on the left"
    );
    assert_eq!(shown.get().as_deref(), Some("en"));
}
