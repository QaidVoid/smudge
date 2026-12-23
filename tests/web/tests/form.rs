//! Exercises the form through browser input and the presented canvas.

#![cfg(target_arch = "wasm32")]

use smudge::core::{
    clipboard,
    input::{ClipboardAction, Handled},
    style::Edges,
    theme::ColorScheme,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use js_sys::{Function, Object, Promise, Reflect};
use smudge::prelude::*;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{
    CanvasRenderingContext2d, ClipboardEvent, ClipboardEventInit, DataTransfer, EventTarget,
    HtmlCanvasElement, KeyboardEvent, KeyboardEventInit, PointerEvent, PointerEventInit,
};

#[path = "../../../crates/smudge/examples/form/view.rs"]
mod view;

mod support;
use support::wait_for_present;

wasm_bindgen_test_configure!(run_in_browser);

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

fn click_inside(canvas: &HtmlCanvasElement, rect: Rect) {
    let x = (rect.x0 + rect.x1) * 0.5;
    let y = (rect.y0 + rect.y1) * 0.5;
    click(canvas, x as i32, y as i32);
}

fn send_key(
    canvas: &HtmlCanvasElement,
    kind: &str,
    letter: &str,
    code: &str,
    ctrl: bool,
    shift: bool,
) -> bool {
    let event = KeyboardEventInit::new();
    event.set_key(letter);
    event.set_code(code);
    event.set_ctrl_key(ctrl);
    event.set_shift_key(shift);
    event.set_bubbles(true);
    event.set_cancelable(true);
    canvas
        .dispatch_event(
            &KeyboardEvent::new_with_keyboard_event_init_dict(kind, &event).expect(kind),
        )
        .expect("dispatch the key event")
}

fn key(canvas: &HtmlCanvasElement, letter: &str, code: &str, ctrl: bool) -> bool {
    let allowed = send_key(canvas, "keydown", letter, code, ctrl, false);
    send_key(canvas, "keyup", letter, code, ctrl, false);
    allowed
}

fn define_value(target: &Object, key: &str, value: &JsValue) {
    let property = Object::new();
    Reflect::set(
        &property,
        &JsValue::from_str("configurable"),
        &JsValue::TRUE,
    )
    .expect("fixture configurable flag");
    Reflect::set(&property, &JsValue::from_str("value"), value).expect("fixture property value");
    assert!(
        Reflect::define_property(target, &JsValue::from_str(key), &property)
            .expect("define the fixture property")
    );
}

fn clipboard_event(kind: &str, data: Option<&DataTransfer>) -> ClipboardEvent {
    let init = ClipboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_clipboard_data(data);
    let event = ClipboardEvent::new_with_event_init_dict(kind, &init).expect(kind);
    let absent = JsValue::NULL;
    let data = data.map_or(&absent, DataTransfer::as_ref);
    define_value(event.unchecked_ref(), "clipboardData", data);
    event
}

fn clipboard(target: &EventTarget, kind: &str, data: Option<&DataTransfer>) -> ClipboardEvent {
    let event = clipboard_event(kind, data);
    target
        .dispatch_event(&event)
        .expect("dispatch a synthetic clipboard event");
    event
}

fn accept_cut(canvas: &HtmlCanvasElement, expected: &str) {
    let data = DataTransfer::new().expect("synthetic clipboard data");
    let setter = Reflect::get(data.as_ref(), &JsValue::from_str("setData"))
        .expect("get the browser's setData")
        .dyn_into::<Function>()
        .expect("setData method");
    let target = data.clone();
    let calls = Rc::new(Cell::new(0));
    let recorded = calls.clone();
    let count_write = Closure::<dyn FnMut(JsValue, JsValue)>::new(move |kind, text| {
        recorded.set(recorded.get() + 1);
        setter
            .call2(target.as_ref(), &kind, &text)
            .expect("write to the transfer");
    });
    define_value(data.unchecked_ref(), "setData", count_write.as_ref());

    assert!(clipboard(canvas.as_ref(), "cut", Some(&data)).default_prevented());
    assert_eq!(calls.get(), 1, "a cut writes only once");
    assert_eq!(data.get_data("text/plain").expect("cut text"), expected);
}

#[wasm_bindgen_test]
async fn form_draws_edits_and_uses_browser_clipboard_events() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let name = RwSignal::new(String::new());
    let bound_name = name.clone();
    let lines = RwSignal::new("line one\nline two".into());
    let bound_lines = lines.clone();
    let copy_rect = Rc::new(Cell::new(None));
    let copy_layout = copy_rect.clone();
    let area_rect = Rc::new(Cell::new(None));
    let area_layout = area_rect.clone();
    let navigator = window.navigator();
    let writes = Rc::new(RefCell::new(Vec::new()));
    let captured = writes.clone();
    let write = Closure::<dyn FnMut(String) -> Promise>::new(move |text| {
        let rejected = Promise::reject(&JsValue::from_str("clipboard refused"));
        captured
            .borrow_mut()
            .push((text, JsFuture::from(rejected.clone())));
        rejected
    });
    let fake = Object::new();
    define_value(&fake, "writeText", write.as_ref());
    define_value(navigator.unchecked_ref(), "clipboard", fake.as_ref());
    let focused = Rc::new(Cell::new(false));
    let observed_focus = focused.clone();
    let pasteable = Rc::new(Cell::new(None));
    let found = pasteable.clone();
    let page = document.clone();
    let frames = Rc::new(Cell::new(0));
    let presented = Rc::clone(&frames);
    run_with(
        WindowOptions {
            window: WindowAttributes::new()
                .size(view::WINDOW_SIZE)
                .clear_color(view::CLEAR),
            on_frame: Some(Rc::new(move |_, _| presented.set(presented.get() + 1))),
            ..WindowOptions::default()
        },
        move || {
            RenderEffect::new(move || observed_focus.set(smudge::core::window::focused()));
            view::form(bound_name, RwSignal::new(String::new()))
                .child(
                    button("Copy fixture")
                        .absolute()
                        .inset(Edges {
                            left: px(220.0),
                            top: px(270.0),
                            right: Length::Auto,
                            bottom: Length::Auto,
                        })
                        .size(Size::new(135.0, 32.0))
                        .on_layout(move |rect| copy_layout.set(Some(rect)))
                        .on_press(|| {
                            clipboard::with(|slot| slot.try_set("from button".into()));
                        })
                        .on_clipboard(move |action| {
                            if action == ClipboardAction::Paste {
                                found.set(clipboard::with(|slot| slot.has_text()));
                                return Handled::Yes;
                            }
                            assert_eq!(action, ClipboardAction::Copy);
                            page.get_element_by_id("page-field")
                                .expect("page field")
                                .unchecked_into::<web_sys::HtmlElement>()
                                .focus()
                                .expect("focus the page field");
                            clipboard::with(|slot| slot.try_set("after focus".into()));
                            Handled::Yes
                        }),
                )
                .child(
                    text_area(bound_lines)
                        .absolute()
                        .inset(Edges {
                            left: px(16.0),
                            top: px(385.0),
                            right: Length::Auto,
                            bottom: Length::Auto,
                        })
                        .size(Size::new(220.0, 65.0))
                        .on_layout(move |rect| area_layout.set(Some(rect))),
                )
        },
        |app| {
            use smudge::core::stylesheet::Stylesheet;

            let fallback = clipboard::with(|slot| {
                let cut = slot.try_set_for_cut("before browser events".into());
                (cut, slot.get())
            });
            assert_eq!(
                fallback,
                Some((true, Some("before browser events".into()))),
                "the browser's in-memory fallback accepts cuts before listeners attach"
            );

            app.set_color_scheme(Some(ColorScheme::Dark));
            app.add_stylesheet(Stylesheet::new().tokens(|tokens| {
                tokens.color(ColorToken::ACCENT, Color::rgb(77, 163, 255));
            }));
        },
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

    let button = [30.0, 290.0, 28.0, 20.0];
    let accent = [77, 163, 255, 255];
    assert!(
        region(&canvas, &context, button)
            .as_chunks::<4>()
            .0
            .contains(&accent),
        "the primary button did not paint near its expected position"
    );

    let previous = frames.get();
    click(&canvas, 60, 62);
    wait_for_present(&window, &frames, previous).await;
    // The strips sample the text line, and one caret cannot span them.
    let strips = [85.0, 97.0, 109.0];
    let has_text_ink = |x| {
        region(&canvas, &context, [x, 53.0, 8.0, 16.0])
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

    send_key(&canvas, "keydown", "Control", "ControlLeft", true, false);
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
    send_key(&canvas, "keydown", "Shift", "ShiftLeft", true, true);
    send_key(&canvas, "keydown", "X", "KeyX", true, true);
    send_key(&canvas, "keyup", "X", "KeyX", true, true);
    send_key(&canvas, "keyup", "Shift", "ShiftLeft", true, false);
    assert_eq!(
        name.get(),
        "wwwwwwwwwwwwwwww",
        "a shifted cut without a browser transfer preserves the selected text"
    );
    assert!(
        writes.borrow().is_empty(),
        "a cut never starts an async write"
    );

    assert!(!clipboard(canvas.as_ref(), "cut", None).default_prevented());
    let canceled_data = DataTransfer::new().expect("synthetic clipboard data");
    let canceled = clipboard_event("cut", Some(&canceled_data));
    canceled.prevent_default();
    canvas
        .dispatch_event(&canceled)
        .expect("dispatch canceled cut");
    assert_eq!(canceled_data.get_data("text/plain").unwrap(), "");
    assert_eq!(name.get(), "wwwwwwwwwwwwwwww");

    let refused = DataTransfer::new().expect("synthetic clipboard data");
    let drop_write = Closure::<dyn FnMut(JsValue, JsValue)>::new(|_, _| {});
    define_value(refused.unchecked_ref(), "setData", drop_write.as_ref());
    for kind in ["copy", "cut"] {
        assert!(
            !clipboard(canvas.as_ref(), kind, Some(&refused)).default_prevented(),
            "refused {kind} must not consume the browser default"
        );
        assert_eq!(refused.get_data("text/plain").unwrap(), "");
    }
    assert_eq!(name.get(), "wwwwwwwwwwwwwwww");

    let inert_cut = ClipboardEvent::new("cut").expect("noncancelable cut event");
    canvas
        .dispatch_event(&inert_cut)
        .expect("dispatch an inert cut");
    assert_eq!(
        name.get(),
        "wwwwwwwwwwwwwwww",
        "an inert cut cannot delete the selection"
    );
    accept_cut(&canvas, "wwwwwwwwwwwwwwww");
    assert!(name.get().is_empty());
    assert!(writes.borrow().is_empty());
    assert!(
        !clipboard(canvas.as_ref(), "cut", Some(&DataTransfer::new().unwrap())).default_prevented()
    );
    key(&canvas, "z", "KeyZ", true);
    assert_eq!(
        name.get(),
        "wwwwwwwwwwwwwwww",
        "one undo restores the cut text"
    );
    key(&canvas, "z", "KeyZ", true);
    assert_eq!(name.get(), "", "refused cuts created no undo entries");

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
    other.set_id("page-field");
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

    send_key(&canvas, "keyup", "Control", "ControlLeft", false, false);
    click_inside(&canvas, area_rect.get().expect("text area layout"));
    send_key(&canvas, "keydown", "Control", "ControlLeft", true, false);
    key(&canvas, "a", "KeyA", true);
    assert!(
        key(&canvas, "x", "KeyX", true),
        "allow the browser's cut action"
    );
    let wrong_target = DataTransfer::new().expect("synthetic clipboard data");
    assert!(!clipboard(other.as_ref(), "cut", Some(&wrong_target)).default_prevented());
    assert_eq!(wrong_target.get_data("text/plain").unwrap(), "");
    assert_eq!(lines.get(), "line one\nline two");
    accept_cut(&canvas, "line one\nline two");
    assert_eq!(lines.get(), "");

    send_key(&canvas, "keyup", "Control", "ControlLeft", false, false);
    click_inside(&canvas, copy_rect.get().expect("copy button layout"));
    let (text, request) = writes
        .borrow_mut()
        .pop()
        .expect("the button's write request");
    assert_eq!(text, "from button");
    assert!(
        writes.borrow().is_empty(),
        "only one write request was made"
    );
    assert_eq!(
        request
            .await
            .expect_err("the fake rejects writes")
            .as_string()
            .as_deref(),
        Some("clipboard refused")
    );
    let previous = frames.get();
    wait_for_present(&window, &frames, previous).await;
    assert!(focused.get(), "the button press left the focus on the app");
    for (kind, text) in [("text/plain", true), ("text/html", false)] {
        let data = DataTransfer::new().expect("synthetic clipboard data");
        data.set_data(kind, "asked for").expect("seed the paste");
        assert!(
            !clipboard(canvas.as_ref(), "paste", Some(&data)).default_prevented(),
            "asking whether there is text leaves the paste to the browser"
        );
        assert_eq!(pasteable.take(), Some(text));
    }
    let previous = frames.get();
    let data = DataTransfer::new().expect("synthetic clipboard data");
    assert!(clipboard(canvas.as_ref(), "copy", Some(&data)).default_prevented());
    assert_eq!(
        data.get_data("text/plain").expect("copied text"),
        "after focus",
        "the transfer stays usable after the handler moves the focus"
    );
    assert!(writes.borrow().is_empty(), "the event took the copied text");
    wait_for_present(&window, &frames, previous).await;
    assert!(!focused.get(), "the app hears the focus its handler moved");

    assert!(
        Reflect::delete_property(
            navigator.unchecked_ref::<Object>(),
            &JsValue::from_str("clipboard")
        )
        .expect("remove the synthetic clipboard")
    );
}
