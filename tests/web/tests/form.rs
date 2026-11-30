//! Exercises the form through browser input and the presented canvas.

#![cfg(target_arch = "wasm32")]

use std::{cell::Cell, rc::Rc};

use js_sys::{Object, Promise, Reflect};
use smudge::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{
    CanvasRenderingContext2d, ClipboardEvent, ClipboardEventInit, DataTransfer, EventTarget,
    HtmlCanvasElement, KeyboardEvent, KeyboardEventInit, PointerEvent, PointerEventInit, Window,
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

fn key(canvas: &HtmlCanvasElement, letter: &str, code: &str, ctrl: bool) -> bool {
    let event = KeyboardEventInit::new();
    event.set_key(letter);
    event.set_code(code);
    event.set_ctrl_key(ctrl);
    event.set_bubbles(true);
    event.set_cancelable(true);
    let send = |kind| {
        canvas
            .dispatch_event(
                &KeyboardEvent::new_with_keyboard_event_init_dict(kind, &event).expect(kind),
            )
            .expect("dispatch the key event")
    };
    let allowed = send("keydown");
    send("keyup");
    allowed
}

fn clipboard(target: &EventTarget, kind: &str, data: Option<&DataTransfer>) -> ClipboardEvent {
    let init = ClipboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_clipboard_data(data);
    let event = ClipboardEvent::new_with_event_init_dict(kind, &init).expect(kind);
    if kind == "paste"
        && let Some(data) = data
    {
        // Some browsers discard the supplied contents when constructing a synthetic paste.
        let descriptor = Object::new();
        assert!(
            Reflect::set(&descriptor, &JsValue::from_str("value"), data.as_ref())
                .expect("fixture descriptor")
        );
        assert!(
            Reflect::define_property(
                event.as_ref(),
                &JsValue::from_str("clipboardData"),
                &descriptor
            )
            .expect("attach synthetic paste data")
        );
    }
    target
        .dispatch_event(&event)
        .expect("dispatch a synthetic clipboard event");
    event
}

#[wasm_bindgen_test]
async fn form_draws_edits_and_uses_browser_clipboard_events() {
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
        assert!(!key(&canvas, "w", "KeyW", false));
    }
    assert_eq!(name.get(), "wwwwwwwwwwwwwwww");
    wait_for_present(&window, &frames, previous).await;
    assert!(
        strips.into_iter().all(has_text_ink),
        "typing updated the signal but did not paint text across the name field"
    );

    key(&canvas, "Control", "ControlLeft", true);
    assert!(
        !key(&canvas, "a", "KeyA", true),
        "select all still reaches the editor"
    );
    assert!(
        key(&canvas, "c", "KeyC", true),
        "allow the browser's copy action"
    );
    let data = DataTransfer::new().expect("synthetic clipboard data");
    let copy = clipboard(canvas.as_ref(), "copy", Some(&data));
    assert!(copy.default_prevented());
    let copy = copy.clipboard_data().expect("copy event data");
    assert_eq!(
        copy.get_data("text/plain").expect("copied text"),
        name.get()
    );
    assert!(
        key(&canvas, "x", "KeyX", true),
        "allow the browser's cut action"
    );
    let inert_cut = ClipboardEvent::new("cut").expect("noncancelable cut event");
    canvas
        .dispatch_event(&inert_cut)
        .expect("dispatch an inert cut");
    assert_eq!(
        name.get(),
        "wwwwwwwwwwwwwwww",
        "an inert cut cannot delete the selection"
    );
    let data = DataTransfer::new().expect("synthetic clipboard data");
    let cut = clipboard(canvas.as_ref(), "cut", Some(&data));
    assert!(cut.default_prevented());
    let cut = cut.clipboard_data().expect("cut event data");
    assert_eq!(
        cut.get_data("text/plain").expect("cut text"),
        "wwwwwwwwwwwwwwww"
    );
    assert!(name.get().is_empty());

    assert!(
        key(&canvas, "v", "KeyV", true),
        "allow the browser's paste action"
    );
    assert!(
        name.get().is_empty(),
        "the shortcut cannot paste stale text"
    );
    let paste = DataTransfer::new().expect("synthetic clipboard data");
    paste
        .set_data("text/plain", "external\r\ntext")
        .expect("seed synthetic paste text");
    let other = document
        .create_element("input")
        .expect("make an unrelated page field")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("page field can take focus");
    let body = document.body().expect("document body");
    body.append_child(&other).expect("attach the page field");
    assert!(!clipboard(other.as_ref(), "paste", Some(&paste)).default_prevented());
    assert!(
        name.get().is_empty(),
        "another field's paste does not reach the canvas"
    );
    assert!(clipboard(canvas.as_ref(), "paste", Some(&paste)).default_prevented());
    assert_eq!(name.get(), "external text");

    assert!(
        clipboard(body.as_ref(), "paste", Some(&paste)).default_prevented(),
        "a body-targeted paste reaches the focused canvas"
    );
    assert_eq!(name.get(), "external textexternal text");

    other.focus().expect("focus the unrelated page field");
    assert!(!clipboard(body.as_ref(), "paste", Some(&paste)).default_prevented());
    assert!(!clipboard(canvas.as_ref(), "paste", Some(&paste)).default_prevented());
    assert_eq!(name.get(), "external textexternal text");
}
