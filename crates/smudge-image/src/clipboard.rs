//! Images that go through the clipboard, as PNG to other programs and from them in any
//! format with a decoder.

#[cfg(feature = "png")]
use std::io::Write as _;

#[cfg(not(target_arch = "wasm32"))]
use smudge_core::channel::channel;
#[cfg(feature = "png")]
use smudge_core::clipboard::CopiedImage;
use smudge_core::clipboard::{self, PastedImage};
use smudge_core::diagnostics::warn;
use smudge_core::image::Image;

use crate::{catch_decode, decode};

/// The formats that a paste takes, the best one first.
const TYPES: &[&str] = &[
    #[cfg(feature = "png")]
    "image/png",
    #[cfg(feature = "webp")]
    "image/webp",
    #[cfg(feature = "jpeg")]
    "image/jpeg",
    #[cfg(feature = "gif")]
    "image/gif",
    #[cfg(feature = "ico")]
    "image/vnd.microsoft.icon",
    #[cfg(feature = "ico")]
    "image/x-icon",
];

/// Copies `image` to the clipboard of the app, and returns whether the clipboard takes
/// it.
///
/// Call it in an event handler. Other programs get the pixels of the image as a PNG,
/// which is made on a thread of its own once one of them asks. That program waits until
/// all of it is there. An app that ends gives those who already asked up to two seconds to
/// take the image. The app itself pastes the same [`Image`] back.
///
/// Windows and macOS keep the image themselves. Its PNG is made right after the copy
/// there, on a thread too, and other programs see the image once it is done. A web page
/// encodes the image at once, which holds the page up for a large one.
///
/// ```
/// use smudge_core::image::Image;
/// use smudge_core::input::{ClipboardAction, Handled};
/// use smudge_core::reactive::RwSignal;
/// use smudge_core::reactive::prelude::*;
/// use smudge_core::widget::panel;
/// use smudge_image::{copy_image, paste_image};
///
/// let build = |picture: RwSignal<Option<Image>>| {
///     panel().focusable().on_clipboard(move |action| {
///         match action {
///             ClipboardAction::Copy => {
///                 if let Some(image) = picture.get() {
///                     copy_image(&image);
///                 }
///             }
///             ClipboardAction::Paste => {
///                 let picture = picture.clone();
///                 paste_image(move |image| {
///                     if image.is_some() {
///                         picture.set(image);
///                     }
///                 });
///             }
///             ClipboardAction::Cut => return Handled::No,
///         }
///         Handled::Yes
///     })
/// };
/// # let _ = build;
/// ```
#[cfg(feature = "png")]
pub fn copy_image(image: &Image) -> bool {
    copy(image, None)
}

/// Copies `image` as [`copy_image`] does, with a `text` for programs that take no
/// images, such as the caption or the address of a picture.
#[cfg(feature = "png")]
pub fn copy_image_with_text(image: &Image, text: impl Into<String>) -> bool {
    copy(image, Some(text.into()))
}

#[cfg(feature = "png")]
fn copy(image: &Image, text: Option<String>) -> bool {
    let copy = CopiedImage {
        image: image.clone(),
        text,
        encode: encode_png,
    };
    clipboard::with(|clipboard| clipboard.try_set_image(copy)) == Some(true)
}

/// Reads the image on the clipboard of the app and hands it to `done`, or `None` if there
/// is none that the app can decode.
///
/// Call it in an event handler. A PNG always works, and the other formats with the
/// features that turn on their decoders. On Windows and macOS only a PNG works. `done`
/// runs before this function returns if the clipboard still has the image of the app
/// itself. Else it runs in a later frame, in the owner that calls
/// this function, and never if that owner goes first.
///
/// The image comes from another program, so it has limits: 64 MiB of encoded bytes,
/// 16,384 pixels on a side and 256 MiB of decoded pixels, which are 67 million. What the
/// image claims to be is checked before any memory is reserved for it. An image that
/// breaks a limit or is damaged gives `None` and a warning.
///
/// Of an animation this returns the still image.
pub fn paste_image(done: impl FnOnce(Option<Image>) + 'static) {
    clipboard::read_image(TYPES, move |pasted| match pasted {
        None => done(None),
        Some(PastedImage::Own(image)) => done(Some(image)),
        Some(PastedImage::Encoded(bytes)) => finish(bytes, done),
    });
}

/// Decodes `bytes` on a thread of its own and hands the image to `done`.
#[cfg(not(target_arch = "wasm32"))]
fn finish(bytes: Vec<u8>, done: impl FnOnce(Option<Image>) + 'static) {
    let mut done = Some(done);
    let answer = channel(move |image| {
        if let Some(done) = done.take() {
            done(image);
        }
    });
    let decode = move || {
        let _ = answer.send(pasted(&bytes));
    };
    smudge_core::task::spawn_blocking(decode).detach();
}

/// Decodes `bytes` and hands the image to `done`. A page has no other thread for that.
#[cfg(target_arch = "wasm32")]
fn finish(bytes: Vec<u8>, done: impl FnOnce(Option<Image>) + 'static) {
    done(pasted(&bytes));
}

/// Decodes an image that another program sent.
fn pasted(bytes: &[u8]) -> Option<Image> {
    match catch_decode(|| decode::decode_pasted(bytes)) {
        Ok(decoded) => Some(decoded.first.clone()),
        Err(error) => {
            warn(&format!(
                "the image on the clipboard is not usable: {error}"
            ));
            None
        }
    }
}

/// Returns `image` as a PNG with straight alpha.
#[cfg(feature = "png")]
fn encode_png(image: &Image) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    let mut rows = writer.stream_writer().ok()?;
    let mut straight = Vec::new();
    for row in image.pixels().chunks_exact(image.width() as usize * 4) {
        straight.clear();
        straight.extend_from_slice(row);
        for [red, green, blue, alpha] in straight.as_chunks_mut::<4>().0 {
            let whole = u32::from(*alpha).max(1);
            for channel in [red, green, blue] {
                *channel = ((u32::from(*channel) * 255 + whole / 2) / whole) as u8;
            }
        }
        rows.write_all(&straight).ok()?;
    }
    rows.finish().ok()?;
    writer.finish().ok()?;
    Some(bytes)
}

#[cfg(all(test, feature = "png"))]
#[path = "clipboard_tests.rs"]
mod tests;
