//! Images on the clipboard of a browser.

use js_sys::{Array, Object, Reflect, Uint8Array};
use smudge_core::clipboard::{Clipboard as _, CopiedImage, PastedImage, Reading};
use smudge_core::dropped_file::DroppedFile;
use smudge_core::input::ClipboardAction;
use wasm_bindgen::JsValue;
use web_sys::{Blob, BlobPropertyBag, ClipboardItem};

use super::{BrowserClipboard, TEXT};

const PNG: &str = "image/png";

/// The most bytes that a pasted image may have, as many as elsewhere.
const LIMIT: usize = 64 * 1024 * 1024;

impl BrowserClipboard {
    /// Copies an image and the text beside it.
    pub(super) fn write_image(&self, copy: CopiedImage) -> bool {
        let Ok(mut fallback) = self.fallback.try_borrow_mut() else {
            return false;
        };
        if let Some(memory) = fallback.as_mut() {
            return memory.try_set_image(copy);
        }
        let Ok(current) = self.current.try_borrow() else {
            return false;
        };
        let transfer = current.as_ref();
        if transfer.is_some_and(|transfer| {
            transfer.event.default_prevented() || transfer.action == ClipboardAction::Paste
        }) {
            return false;
        }
        let is_written = request_write(&copy).is_some();
        if let Some(transfer) = transfer.filter(|_| is_written) {
            transfer.event.prevent_default();
        }
        is_written
    }

    /// Reads the image to paste, in the first of `types` that the browser has.
    pub(super) fn image(&self, types: &'static [&'static str]) -> Reading<PastedImage> {
        if let Ok(mut fallback) = self.fallback.try_borrow_mut()
            && let Some(memory) = fallback.as_mut()
        {
            return memory.read_image(types);
        }
        let Some(file) = self.image_file(types) else {
            return Reading::Done(None);
        };
        Reading::Waits(Box::new(move |answer| {
            file.read(LIMIT, move |bytes| {
                let _ = answer.send(bytes.ok().map(PastedImage::Encoded));
            });
        }))
    }

    fn image_file(&self, types: &[&str]) -> Option<DroppedFile> {
        let current = self.current.try_borrow().ok()?;
        let transfer = current.as_ref()?;
        if transfer.action != ClipboardAction::Paste {
            return None;
        }
        let files = transfer.data.files()?;
        let files: Vec<_> = (0..files.length()).filter_map(|at| files.get(at)).collect();
        let mut found = types
            .iter()
            .filter_map(|wanted| files.iter().find(|file| file.type_() == *wanted));
        let file = found.next()?.clone();
        transfer.event.prevent_default();
        Some(DroppedFile::from_browser_file(file))
    }
}

/// Requests a write of an image and the text beside it, as [`write_text`](super::write_text) does for a text.
/// The image is encoded at once, because the browser allows the write only during the
/// gesture.
fn request_write(copy: &CopiedImage) -> Option<()> {
    let clipboard = web_sys::window()?.navigator().clipboard();
    if clipboard.is_undefined() {
        return None;
    }
    let bytes = (copy.encode)(&copy.image)?;
    let types = Object::new();
    let offer = |kind: &str, part: JsValue| {
        let options = BlobPropertyBag::new();
        options.set_type(kind);
        let parts = Array::of1(&part);
        let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options).ok()?;
        Reflect::set(&types, &kind.into(), &blob).ok()
    };
    offer(PNG, Uint8Array::from(&*bytes).into())?;
    if let Some(text) = &copy.text {
        offer(TEXT, Uint8Array::from(text.as_bytes()).into())?;
    }
    let item = ClipboardItem::new_with_record_from_str_to_blob_promise(&types).ok()?;
    let _request = clipboard.write(&Array::of1(&item));
    Some(())
}
