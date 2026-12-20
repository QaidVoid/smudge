//! Checks canvas file drag and drop in a real headless browser.

#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::Array;
use smudge::core::dropped_file::ReadError;
use smudge::core::input::Handled;
use smudge::core::style::Edges;
use smudge::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{
    DataTransfer, DragEvent, DragEventInit, File, HtmlCanvasElement, HtmlElement, KeyboardEvent,
    KeyboardEventInit, PageTransitionEvent, PointerEvent, PointerEventInit,
};

mod support;
use support::{wait_for, wait_for_present};

wasm_bindgen_test_configure!(run_in_browser);

fn dispatch(
    canvas: &HtmlCanvasElement,
    data: &DataTransfer,
    kind: &str,
    x: f64,
    y: f64,
) -> DragEvent {
    let rect = canvas.get_bounding_client_rect();
    let init = DragEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_client_x((rect.left() + x) as i32);
    init.set_client_y((rect.top() + y) as i32);
    init.set_data_transfer(Some(data));
    let event = DragEvent::new_with_event_init_dict(kind, &init).expect("new drag event");
    canvas.dispatch_event(&event).expect("dispatch drag event");
    event
}

fn pointer(canvas: &HtmlCanvasElement, kind: &str, [x, y]: [f64; 2]) {
    let rect = canvas.get_bounding_client_rect();
    let init = PointerEventInit::new();
    init.set_client_x((rect.left() + x) as i32);
    init.set_client_y((rect.top() + y) as i32);
    init.set_pointer_id(1);
    init.set_pointer_type("mouse");
    init.set_is_primary(true);
    init.set_buttons(u16::from(kind == "pointerdown"));
    let event = PointerEvent::new_with_event_init_dict(kind, &init).expect("new pointer event");
    canvas
        .dispatch_event(&event)
        .expect("dispatch pointer event");
}

fn key_down(canvas: &HtmlCanvasElement, key: &str, code: &str, control: bool) {
    let init = KeyboardEventInit::new();
    init.set_key(key);
    init.set_code(code);
    init.set_ctrl_key(control);
    let event =
        KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).expect("new key event");
    canvas.dispatch_event(&event).expect("dispatch key event");
}

/// A replaceable action the fixture runs from inside an app handler.
type Hook = Rc<RefCell<Rc<dyn Fn()>>>;

fn run_hook(hook: &Hook) {
    let action = hook.borrow().clone();
    action();
}

/// Waits for two animation frames in a row in which the app presents nothing.
/// The app's own callback can run after this one in the first of them.
async fn wait_for_idle(window: &web_sys::Window, frames: &Cell<u32>) {
    let mut quiet = 0;
    let left = wait_for(window, || {
        quiet = if frames.replace(0) == 0 { quiet + 1 } else { 0 };
        if quiet == 2 {
            Vec::new()
        } else {
            vec!["an idle frame"]
        }
    })
    .await;
    assert!(left.is_empty(), "the app keeps presenting");
}

/// The results of the two reads the drop handler starts.
#[derive(Default)]
struct Reads {
    accepted: RefCell<Option<Result<Vec<u8>, ReadError>>>,
    refused: RefCell<Option<Result<Vec<u8>, ReadError>>>,
}

impl Reads {
    /// Names each result that has not arrived, and the presentation if none
    /// followed the drop.
    fn missing(&self, presented: bool) -> Vec<&'static str> {
        [
            (self.accepted.borrow().is_some(), "the file's bytes"),
            (self.refused.borrow().is_some(), "the oversized rejection"),
            (presented, "a presentation after the drop"),
        ]
        .into_iter()
        .filter_map(|(arrived, name)| (!arrived).then_some(name))
        .collect()
    }
}

#[wasm_bindgen_test]
async fn waiting_for_a_drop_needs_both_results_and_a_presentation() {
    #[derive(Clone, Copy)]
    enum Step {
        Bytes,
        Rejection,
        Frame,
    }
    use Step::{Bytes, Frame, Rejection};

    let window = web_sys::window().expect("browser window");
    let cases: [(&[Step], &[&str]); 5] = [
        (&[Rejection, Frame, Frame, Bytes], &[]),
        (&[Bytes, Frame, Frame, Rejection], &[]),
        (&[Rejection, Frame, Frame], &["the file's bytes"]),
        (&[Bytes, Frame, Frame], &["the oversized rejection"]),
        (&[Rejection, Bytes], &["a presentation after the drop"]),
    ];
    for (steps, expected) in cases {
        let reads = Reads::default();
        let mut frames = 0;
        let mut steps = steps.iter();
        let left = wait_for(&window, || {
            match steps.next() {
                Some(Bytes) => *reads.accepted.borrow_mut() = Some(Ok(Vec::new())),
                Some(Rejection) => {
                    *reads.refused.borrow_mut() = Some(Err(ReadError::TooLarge { limit: 2 }));
                }
                Some(Frame) => frames += 1,
                None => {}
            }
            reads.missing(frames > 0)
        })
        .await;
        assert_eq!(left, expected);
        assert_eq!(steps.len(), 0, "the wait ended before every step");
    }
}

#[wasm_bindgen_test]
async fn file_drag_reaches_the_canvas_zone_but_does_not_open_a_file_outside_it() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let styled = document
        .create_element("canvas")
        .expect("create a canvas")
        .dyn_into::<HtmlCanvasElement>()
        .expect("HTML canvas");
    styled.set_id("styled-file-drop");
    styled.set_attribute(
        "style",
        "box-sizing: content-box; width: 200px; height: 120px; padding: 8px 0 0 10px; border-left: 40px solid transparent; border-top: 14px solid transparent",
    ).expect("set custom canvas box");
    document
        .body()
        .expect("document body")
        .append_child(&styled)
        .expect("mount the canvas");

    let frames = Rc::new(Cell::new(0));
    let rendered = frames.clone();
    let hovering = Rc::new(RefCell::new(Vec::new()));
    let observed_hover = hovering.clone();
    let dropped = Rc::new(RefCell::new(Vec::new()));
    let observed_drop = dropped.clone();
    let reads = Rc::new(Reads::default());
    let observed_reads = reads.clone();

    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let app_log = log.clone();
    let focused = Rc::new(Cell::new(false));
    let observed_focus = focused.clone();
    let on_drop: Hook = Rc::new(RefCell::new(Rc::new(|| {})));
    let drop_hook = on_drop.clone();
    let on_cancel: Hook = Rc::new(RefCell::new(Rc::new(|| {})));
    let cancel_hook = on_cancel.clone();

    run(
        WindowOptions {
            web_canvas: Some("styled-file-drop".into()),
            size: Size {
                width: 200.0,
                height: 120.0,
            },
            on_frame: Some(Rc::new(move |_, _| rendered.set(rendered.get() + 1))),
            ..WindowOptions::default()
        },
        move || {
            let cancel_log = app_log.clone();
            let press_log = app_log.clone();
            let preedit_log = app_log.clone();
            let key_log = app_log;
            RenderEffect::new(move || {
                observed_focus.set(smudge::core::window::focused());
            });
            let press_target = panel()
                .absolute()
                .inset(Edges {
                    left: px(90.0),
                    top: px(0.0),
                    right: Length::Auto,
                    bottom: Length::Auto,
                })
                .size(Size::new(30.0, 120.0))
                .focusable()
                .autofocus()
                .on_press(move || press_log.borrow_mut().push("press".into()))
                .on_pointer_cancel(move || {
                    cancel_log.borrow_mut().push("cancel".into());
                    run_hook(&cancel_hook);
                })
                .on_ime_preedit(move |text, _| {
                    preedit_log.borrow_mut().push(format!("preedit {text:?}"));
                })
                .on_key(move |event| {
                    if event.pressed && event.text.is_some() {
                        let control = event.modifiers.control;
                        key_log.borrow_mut().push(format!("key control {control}"));
                    }
                    Handled::Yes
                });
            panel().child(press_target).child(
                panel()
                    .width(px(80.0))
                    .height(px(120.0))
                    .on_file_hover(move |files| {
                        observed_hover
                            .borrow_mut()
                            .push(files.map(|files| files.len()))
                    })
                    .on_file_drop(move |files, _| {
                        let [file] = files else {
                            panic!("one browser file required");
                        };
                        observed_drop.borrow_mut().push((
                            file.name().to_owned(),
                            file.len(),
                            file.path().is_none(),
                        ));
                        let reads = observed_reads.clone();
                        file.read(16, move |result| {
                            *reads.accepted.borrow_mut() = Some(result);
                        });
                        let reads = observed_reads.clone();
                        file.read(2, move |result| {
                            *reads.refused.borrow_mut() = Some(result);
                        });
                        run_hook(&drop_hook);
                    }),
            )
        },
    )
    .expect("spawn the file fixture");
    wait_for_present(&window, &frames, 0).await;

    let canvas = document
        .query_selector("canvas")
        .expect("query canvas")
        .expect("fixture canvas")
        .dyn_into::<HtmlCanvasElement>()
        .expect("HTML canvas");
    assert!(
        canvas.get_bounding_client_rect().width() > 245.0,
        "use the custom border box"
    );
    let inside = [120.0, 72.0];
    let outside = [190.0, 72.0];
    let parts = Array::new();
    parts.push(&"bytes".into());
    let file =
        File::new_with_str_sequence(parts.as_ref(), "browser.txt").expect("new synthetic File");
    let data = DataTransfer::new().expect("new synthetic DataTransfer");
    data.items()
        .add_with_file(&file)
        .expect("insert synthetic file");

    dispatch(&canvas, &data, "dragenter", inside[0], inside[1]);
    assert!(dispatch(&canvas, &data, "dragover", inside[0], inside[1]).default_prevented());
    assert!(
        hovering.borrow().contains(&Some(0)),
        "web hover must hide file names"
    );
    let previous = frames.get();
    assert!(dispatch(&canvas, &data, "drop", inside[0], inside[1]).default_prevented());
    assert_eq!(
        dropped.borrow().as_slice(),
        &[("browser.txt".to_owned(), Some(5), true)]
    );
    let left = wait_for(&window, || reads.missing(frames.get() > previous)).await;
    assert!(left.is_empty(), "the drop never delivered {left:?}");
    assert_eq!(
        *reads.accepted.borrow(),
        Some(Ok(b"bytes".to_vec())),
        "the 16-byte read returns the whole file"
    );
    assert_eq!(
        *reads.refused.borrow(),
        Some(Err(ReadError::TooLarge { limit: 2 }))
    );

    let page = window
        .location()
        .href()
        .expect("location before outside drop");
    assert!(dispatch(&canvas, &data, "drop", outside[0], outside[1]).default_prevented());
    assert_eq!(dropped.borrow().len(), 1);
    assert_eq!(
        window
            .location()
            .href()
            .expect("location after outside drop"),
        page
    );

    let input = document
        .create_element("input")
        .expect("create a page field")
        .dyn_into::<HtmlElement>()
        .expect("HTML page field");
    document
        .body()
        .expect("document body")
        .append_child(&input)
        .expect("mount the page field");
    let press_at = [150.0, 72.0];
    let focus_input: Rc<dyn Fn()> = {
        let input = input.clone();
        Rc::new(move || input.focus().expect("focus the page field"))
    };
    let focus_canvas: Rc<dyn Fn()> = {
        let canvas = canvas.clone();
        Rc::new(move || canvas.focus().expect("focus the canvas"))
    };
    let blur_then_focus: Rc<dyn Fn()> = {
        let focus_input = focus_input.clone();
        let focus_canvas = focus_canvas.clone();
        Rc::new(move || {
            focus_input();
            focus_canvas();
        })
    };
    let nothing: Rc<dyn Fn()> = Rc::new(|| {});

    let cases = [
        (&focus_input, &nothing, false),
        (&blur_then_focus, &nothing, true),
        (&focus_input, &focus_canvas, true),
    ];
    for (drop_action, cancel_action, ends_focused) in cases {
        *on_drop.borrow_mut() = nothing.clone();
        *on_cancel.borrow_mut() = nothing.clone();
        focus_canvas();
        pointer(&canvas, "pointerdown", press_at);
        key_down(&canvas, "Control", "ControlLeft", true);
        wait_for_idle(&window, &frames).await;
        assert!(focused.get(), "the app starts with the focus");

        log.borrow_mut().clear();
        *on_drop.borrow_mut() = drop_action.clone();
        *on_cancel.borrow_mut() = cancel_action.clone();
        dispatch(&canvas, &data, "drop", inside[0], inside[1]);
        let blurred_once = ["preedit \"\"", "cancel"];
        assert_eq!(*log.borrow(), blurred_once, "the blur ends the held press");
        wait_for_idle(&window, &frames).await;
        assert_eq!(
            focused.get(),
            ends_focused,
            "the app ends with the focus the page has"
        );
        assert_eq!(*log.borrow(), blurred_once, "each blur arrives once");

        *on_cancel.borrow_mut() = nothing.clone();
        focus_canvas();
        log.borrow_mut().clear();
        pointer(&canvas, "pointerup", press_at);
        key_down(&canvas, "a", "KeyA", false);
        assert_eq!(
            *log.borrow(),
            ["key control false"],
            "the canceled press stays canceled and the modifiers are released"
        );
    }

    pointer(&canvas, "pointerdown", press_at);
    wait_for_idle(&window, &frames).await;
    log.borrow_mut().clear();
    *on_drop.borrow_mut() = {
        let window = window.clone();
        Rc::new(move || {
            focus_input();
            window
                .dispatch_event(&PageTransitionEvent::new("pagehide").expect("new page event"))
                .expect("end the event loop");
        })
    };
    dispatch(&canvas, &data, "drop", inside[0], inside[1]);
    assert_eq!(
        *log.borrow(),
        Vec::<String>::new(),
        "a finished event loop delivers no focus change"
    );
}
