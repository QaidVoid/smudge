//! Exercises the form through browser input and the presented canvas.

#![cfg(target_arch = "wasm32")]

use std::{cell::Cell, rc::Rc};

use js_sys::Promise;
use smudge::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{
    CanvasRenderingContext2d, HtmlCanvasElement, KeyboardEvent, KeyboardEventInit, PointerEvent,
    PointerEventInit, Window,
};

#[path = "../../../crates/smudge/examples/form/view.rs"]
mod view;

wasm_bindgen_test_configure!(run_in_browser);

async fn next_frame(window: &Window) {
    JsFuture::from(Promise::new(&mut |resolve, _| {
        window
            .request_animation_frame(&resolve)
            .expect("request an animation frame");
    }))
    .await
    .expect("receive an animation frame");
}

async fn wait_for_present(window: &Window, frames: &Cell<u32>, previous: u32) {
    for _ in 0..120 {
        next_frame(window).await;
        if frames.get() > previous {
            return;
        }
    }
    panic!("the form did not present a new frame");
}

fn region(
    canvas: &HtmlCanvasElement,
    context: &CanvasRenderingContext2d,
    [x, y, width, height]: [f64; 4],
) -> Vec<u8> {
    let sx = f64::from(canvas.width()) / f64::from(view::WINDOW_SIZE.width);
    let sy = f64::from(canvas.height()) / f64::from(view::WINDOW_SIZE.height);
    context
        .get_image_data(x * sx, y * sy, width * sx, height * sy)
        .expect("read the canvas pixels")
        .data()
        .0
}

fn click(canvas: &HtmlCanvasElement, x: i32, y: i32) {
    let bounds = canvas.get_bounding_client_rect();
    let event = PointerEventInit::new();
    event.set_client_x(bounds.left() as i32 + x);
    event.set_client_y(bounds.top() as i32 + y);
    event.set_pointer_id(1);
    event.set_pointer_type("mouse");
    event.set_is_primary(true);
    event.set_button(0);
    event.set_bubbles(true);
    event.set_cancelable(true);
    for (kind, buttons) in [("pointerdown", 1), ("pointerup", 0)] {
        event.set_buttons(buttons);
        canvas
            .dispatch_event(&PointerEvent::new_with_event_init_dict(kind, &event).expect(kind))
            .expect("dispatch the pointer event");
    }
}

fn type_w(canvas: &HtmlCanvasElement) {
    let event = KeyboardEventInit::new();
    event.set_key("w");
    event.set_code("KeyW");
    event.set_bubbles(true);
    event.set_cancelable(true);
    for kind in ["keydown", "keyup"] {
        canvas
            .dispatch_event(
                &KeyboardEvent::new_with_keyboard_event_init_dict(kind, &event).expect(kind),
            )
            .expect("dispatch the key event");
    }
}

#[wasm_bindgen_test]
async fn form_draws_and_repaints_typed_text() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let name = RwSignal::new(String::new());
    let bound_name = name.clone();
    let frames = Rc::new(Cell::new(0));
    let presented = Rc::clone(&frames);
    run_with(
        WindowOptions {
            size: view::WINDOW_SIZE,
            clear_color: view::CLEAR,
            on_frame: Some(Rc::new(move |_, _| presented.set(presented.get() + 1))),
            ..WindowOptions::default()
        },
        move || view::form(bound_name, RwSignal::new(String::new())),
        |app| app.set_theme(Theme::dark()),
    )
    .expect("spawn the form");

    wait_for_present(&window, &frames, 0).await;
    let canvas = document
        .query_selector("canvas")
        .expect("query canvas")
        .expect("the form attached its canvas to the page")
        .dyn_into::<HtmlCanvasElement>()
        .expect("form canvas");
    let context = canvas
        .get_context("2d")
        .expect("get the presentation context")
        .expect("the canvas has a 2D context")
        .dyn_into::<CanvasRenderingContext2d>()
        .expect("2D canvas context");

    let button = [30.0, 188.0, 28.0, 20.0];
    let accent = [77, 163, 255, 255];
    assert!(
        region(&canvas, &context, button)
            .as_chunks::<4>()
            .0
            .contains(&accent),
        "the primary button did not paint near its expected position"
    );

    let previous = frames.get();
    click(&canvas, 145, 40);
    wait_for_present(&window, &frames, previous).await;
    // The strips start beyond the placeholder, and one caret cannot span them.
    let strips = [185.0, 197.0, 209.0];
    let has_text_ink = |x| {
        region(&canvas, &context, [x, 31.0, 8.0, 16.0])
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&[r, g, b, a]| r >= 180 && g >= 180 && b >= 180 && a == 255)
    };
    assert!(
        !strips.into_iter().any(has_text_ink),
        "name field ink before typing"
    );
    let previous = frames.get();
    for _ in 0..16 {
        type_w(&canvas);
    }
    assert_eq!(name.get(), "wwwwwwwwwwwwwwww");
    wait_for_present(&window, &frames, previous).await;
    assert!(
        strips.into_iter().all(has_text_ink),
        "typing updated the signal but did not paint text across the name field"
    );
}
