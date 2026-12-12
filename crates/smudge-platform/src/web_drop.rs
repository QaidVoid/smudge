//! Browser file drag events from the window's own canvas.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::dropped_file::DroppedFile;
use smudge_core::geometry::Point;
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use web_sys::{DragEvent, EventTarget, HtmlCanvasElement};

use crate::web_clipboard::Listener;

/// A canvas drag report in logical pixels of its content box.
pub(super) enum FileDrag {
    /// The browser withholds filenames until the drop.
    Hover { at: Point },
    /// A completed drop with the actual browser file references.
    Drop { at: Point, files: Vec<DroppedFile> },
    /// The drag moved off the canvas or delivered no usable files.
    Leave,
}

/// Listens only on the canvas. Even a drop outside every Smudge drop zone
/// must not navigate away from the canvas's page.
pub(super) fn listen_for_files(
    canvas: &HtmlCanvasElement,
    dispatch: impl Fn(FileDrag) + 'static,
) -> Result<Vec<Listener>, JsValue> {
    let dispatch = Rc::new(dispatch);
    let hovering = Rc::new(Cell::new(false));
    let target: &EventTarget = canvas.as_ref();
    let mut listeners = Vec::with_capacity(4);
    for kind in ["dragenter", "dragover", "dragleave", "drop"] {
        let canvas = canvas.clone();
        let dispatch = Rc::clone(&dispatch);
        let hovering = Rc::clone(&hovering);
        listeners.push(Listener::new(target, kind, false, move |event| {
            let Some(event) = event.dyn_ref::<DragEvent>() else {
                return;
            };
            if matches!(kind, "dragover" | "drop") {
                event.prevent_default();
            }
            if kind == "dragleave" {
                if hovering.replace(false) {
                    dispatch(FileDrag::Leave);
                }
                return;
            }
            let Some(data) = event.data_transfer() else {
                if kind == "drop" && hovering.replace(false) {
                    dispatch(FileDrag::Leave);
                }
                return;
            };
            let at = content_point(&canvas, event);
            if kind == "drop" {
                let was_hovering = hovering.replace(false);
                let files: Vec<_> = data
                    .files()
                    .into_iter()
                    .flat_map(|items| (0..items.length()).filter_map(move |index| items.get(index)))
                    .map(DroppedFile::from_browser_file)
                    .collect();
                if !files.is_empty() {
                    dispatch(FileDrag::Drop { at, files });
                } else if was_hovering {
                    dispatch(FileDrag::Leave);
                }
            } else if data
                .types()
                .iter()
                .any(|kind| kind.as_string().is_some_and(|kind| kind == "Files"))
            {
                hovering.set(true);
                dispatch(FileDrag::Hover { at });
            }
        })?);
    }
    Ok(listeners)
}

/// DragEvent inherits MouseEvent's fractional CSS offsets. The generated
/// binding still uses integers; these getters preserve subpixel positions.
#[wasm_bindgen]
extern "C" {
    type DragOffsets;

    #[wasm_bindgen(method, getter, js_name = offsetX)]
    fn drag_offset_x(this: &DragOffsets) -> f64;

    #[wasm_bindgen(method, getter, js_name = offsetY)]
    fn drag_offset_y(this: &DragOffsets) -> f64;
}

/// DOM offsets start at the canvas padding edge, while the drawing surface
/// starts at the content edge. Borders are already outside the offsets.
fn content_point(canvas: &HtmlCanvasElement, event: &DragEvent) -> Point {
    let offset: &DragOffsets = event.unchecked_ref();
    let style = canvas
        .owner_document()
        .and_then(|document| document.default_view())
        .and_then(|window| window.get_computed_style(canvas).ok().flatten());
    let padding = |property| {
        style
            .as_ref()
            .and_then(|style| style.get_property_value(property).ok())
            .and_then(|length| {
                length
                    .trim()
                    .strip_suffix("px")
                    .and_then(|number| number.parse::<f64>().ok())
            })
            .unwrap_or_default()
    };
    Point {
        x: (offset.drag_offset_x() - padding("padding-left")) as f32,
        y: (offset.drag_offset_y() - padding("padding-top")) as f32,
    }
}
