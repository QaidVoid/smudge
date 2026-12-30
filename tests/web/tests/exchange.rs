//! Checks images on the clipboard and dropped text in a real headless browser, without
//! the system clipboard.

#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::{Array, Function, Object, Promise, Reflect};
use smudge::core::image::Image;
use smudge::core::input::{ClipboardAction, Handled};
use smudge::image::{copy_image_with_text, paste_image};
use smudge::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{
    Blob, ClipboardEvent, ClipboardEventInit, DataTransfer, DragEvent, DragEventInit, File,
    HtmlCanvasElement, Window,
};

mod support;
use support::{wait_for, wait_for_present};

wasm_bindgen_test_configure!(run_in_browser);

/// Gives `target` the property `key` with this `value`.
fn define(target: &JsValue, key: &str, value: &JsValue) {
    let property = Object::new();
    Reflect::set(&property, &"value".into(), value).expect("set a field");
    Reflect::set(&property, &"configurable".into(), &JsValue::TRUE).expect("set a field");
    let is_defined =
        Reflect::define_property(target.unchecked_ref::<Object>(), &key.into(), &property);
    assert!(is_defined.expect("define a property"));
}

/// Firefox leaves the data out of an event that a page makes, but not out of its own.
fn clipboard(canvas: &HtmlCanvasElement, kind: &str, data: &DataTransfer) -> bool {
    let init = ClipboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_clipboard_data(Some(data));
    let event = ClipboardEvent::new_with_event_init_dict(kind, &init).expect(kind);
    define(&event, "clipboardData", data);
    canvas.dispatch_event(&event).expect("dispatch the event");
    event.default_prevented()
}

fn drag(canvas: &HtmlCanvasElement, kind: &str, data: &DataTransfer) -> bool {
    let rect = canvas.get_bounding_client_rect();
    let init = DragEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_client_x(rect.left() as i32 + 20);
    init.set_client_y(rect.top() as i32 + 30);
    init.set_data_transfer(Some(data));
    let event = DragEvent::new_with_event_init_dict(kind, &init).expect(kind);
    canvas.dispatch_event(&event).expect("dispatch the event");
    event.default_prevented()
}

/// Puts a clipboard into the page that keeps what an app writes, and returns where.
fn keep_writes(window: &Window) -> Array {
    let kept = Array::new();
    let write = Function::new_with_args(
        "items",
        "this.kept.push(items[0]); return Promise.resolve();",
    );
    let clipboard = Object::new();
    Reflect::set(&clipboard, &"kept".into(), &kept).expect("set a field");
    Reflect::set(&clipboard, &"write".into(), &write).expect("set a field");
    define(&window.navigator(), "clipboard", &clipboard);
    kept
}

/// Returns what `item` of a clipboard has under `kind`.
async fn content(item: &JsValue, kind: &str) -> Blob {
    let get = Reflect::get(item, &"getType".into()).expect("a method");
    let get: Function = get.dyn_into().expect("a method");
    let blob: Promise = get
        .call1(item, &kind.into())
        .expect("an answer")
        .unchecked_into();
    JsFuture::from(blob).await.expect("a type").unchecked_into()
}

#[wasm_bindgen_test]
async fn images_and_dropped_text_reach_the_app() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .expect("create a canvas")
        .unchecked_into();
    canvas.set_id("exchange");
    let body = document.body().expect("document body");
    body.append_child(&canvas).expect("mount the canvas");
    let kept = keep_writes(&window);

    let sample = Image::from_premultiplied_rgba(2, 1, vec![255, 0, 10, 255, 128, 64, 0, 128]);
    let sample = sample.expect("an image");
    let frames = Rc::new(Cell::new(0));
    let pasted = Rc::new(RefCell::new(Vec::new()));
    let said = Rc::new(RefCell::new(Vec::new()));
    let (rendered, copied) = (Rc::clone(&frames), sample.clone());
    let (takes, hears, falls) = (Rc::clone(&pasted), Rc::clone(&said), Rc::clone(&said));
    run(
        WindowOptions {
            window: WindowAttributes::new().size(Size::new(200.0, 120.0)),
            web_canvas: Some("exchange".into()),
            on_frame: Some(Rc::new(move |_, _| rendered.set(rendered.get() + 1))),
            ..WindowOptions::default()
        },
        move || {
            panel()
                .size(Size::new(200.0, 120.0))
                .focusable()
                .autofocus()
                .on_clipboard(move |action| {
                    if action == ClipboardAction::Paste {
                        let takes = Rc::clone(&takes);
                        paste_image(move |image| takes.borrow_mut().push(image));
                    } else {
                        assert!(copy_image_with_text(&copied, "caption"));
                    }
                    Handled::Yes
                })
                .on_text_hover(move |over| hears.borrow_mut().push(format!("over {over}")))
                .on_text_drop(move |text, at| {
                    let (text, links) = (text.text(), text.links().len());
                    falls
                        .borrow_mut()
                        .push(format!("{text} {links} {} {}", at.x, at.y));
                })
        },
    )
    .expect("run the app");
    wait_for_present(&window, &frames, 0).await;
    canvas.focus().expect("focus the canvas");

    assert!(clipboard(
        &canvas,
        "copy",
        &DataTransfer::new().expect("new data")
    ));
    let item = kept.get(0);
    let text = JsFuture::from(content(&item, "text/plain").await.text()).await;
    assert_eq!(
        text.expect("a text").as_string().as_deref(),
        Some("caption")
    );
    let png = content(&item, "image/png").await;
    assert_eq!(png.type_(), "image/png");

    let kind = Object::new();
    Reflect::set(&kind, &"type".into(), &"image/png".into()).expect("set a field");
    let whole = Array::of1(&png);
    let broken = Array::of1(&png.slice_with_i32_and_i32(0, 40).expect("a part"));
    for (at, (parts, wanted)) in [(whole, Some(&sample)), (broken, None)]
        .into_iter()
        .enumerate()
    {
        let file = File::new_with_blob_sequence_and_options(&parts, "a.png", kind.unchecked_ref());
        let data = DataTransfer::new().expect("new data");
        let added = data.items().add_with_file(&file.expect("a file"));
        added.expect("add the file");
        assert!(clipboard(&canvas, "paste", &data));
        let left = wait_for(&window, || {
            if pasted.borrow().len() > at {
                Vec::new()
            } else {
                vec!["the image"]
            }
        });
        assert!(left.await.is_empty(), "no answer comes");
        let pasted = pasted.borrow();
        let image = pasted[at].as_ref();
        assert_eq!(image.map(Image::pixels), wanted.map(Image::pixels));
    }

    let data = DataTransfer::new().expect("new data");
    data.set_data("text/plain", "a word").expect("set a text");
    assert!(drag(&canvas, "dragover", &data));
    assert!(drag(&canvas, "drop", &data));
    let list = "# a comment\r\nhttps://example.com/a\r\nfile:///etc/passwd\r\n";
    data.set_data("text/uri-list", list).expect("set the links");
    assert!(drag(&canvas, "drop", &data));
    let said = said.borrow();
    assert_eq!(said[0], "over true");
    assert!(said.contains(&"a word 0 20 30".to_owned()), "{said:?}");
    let last = said.iter().rfind(|line| !line.starts_with("over"));
    assert_eq!(
        last.map(String::as_str),
        Some("https://example.com/a 1 20 30")
    );
}
