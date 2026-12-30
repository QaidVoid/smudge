use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::clipboard::{Clipboard, CopiedImage, MemoryClipboard, PastedImage, Reading};
use smudge_core::image::Image;
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::*;
use crate::tests::wake_when_done;

/// A clipboard with what another program sent, which comes a while later.
struct Foreign(Vec<u8>);

impl Clipboard for Foreign {
    fn get(&mut self) -> Option<String> {
        None
    }

    fn set(&mut self, _text: String) {}

    fn read_image(&mut self, types: &'static [&'static str]) -> Reading<PastedImage> {
        assert_eq!(types.first(), Some(&"image/png"));
        let bytes = self.0.clone();
        Reading::Waits(Box::new(move |answer| {
            let _ = answer.send(Some(PastedImage::Encoded(bytes)));
        }))
    }
}

/// Pastes `bytes` of another program, and returns what comes and in which frame.
fn paste(bytes: Vec<u8>) -> Option<Image> {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    harness.app().set_clipboard(Box::new(Foreign(bytes)));
    let came = Rc::new(RefCell::new(None));
    let taker = Rc::clone(&came);
    harness
        .app()
        .configure(|_| paste_image(move |image| *taker.borrow_mut() = Some(image)));
    assert!(came.borrow().is_none(), "the app does not wait");
    while came.borrow().is_none() {
        done.recv_timeout(Duration::from_secs(60))
            .expect("an answer comes");
        harness.frame();
    }
    came.take().expect("it came")
}

/// An image with an opaque, a half transparent and an empty pixel in each row.
fn sample(height: u32) -> Image {
    let row = [255, 0, 10, 255, 128, 64, 0, 128, 0, 0, 0, 0];
    Image::from_premultiplied_rgba(3, height, row.repeat(height as usize)).expect("an image")
}

#[test]
fn an_encoded_image_comes_back_with_its_pixels() {
    let image = sample(500);
    let bytes = encode_png(&image).expect("it encodes");
    let back = paste(bytes).expect("it decodes");
    assert_eq!((back.width(), back.height()), (3, 500));
    assert_eq!(back.pixels(), image.pixels());
}

#[test]
fn an_app_pastes_the_image_that_it_copied() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let mut memory = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(memory.clone()));
    let image = sample(1);
    let came = Rc::new(RefCell::new(None));
    harness.app().configure(|_| {
        assert!(copy_image_with_text(&image, "a sample"));
        let taker = Rc::clone(&came);
        paste_image(move |image| *taker.borrow_mut() = image);
    });
    assert_eq!(came.take().map(|image| image.id()), Some(image.id()));
    assert_eq!(memory.get().as_deref(), Some("a sample"));
    memory.set(String::from("later"));
    assert!(matches!(memory.read_image(&[]), Reading::Done(None)));
    assert!(memory.try_set_image(CopiedImage {
        image,
        text: None,
        encode: encode_png,
    }));
    assert_eq!(memory.get(), None, "the text went with the older copy");
}

/// Returns the PNG `bytes` with another size in its header, whose checksum fits.
fn claiming(mut bytes: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    bytes[16..20].copy_from_slice(&width.to_be_bytes());
    bytes[20..24].copy_from_slice(&height.to_be_bytes());
    let mut crc = u32::MAX;
    for &byte in &bytes[12..29] {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    bytes[29..33].copy_from_slice(&(!crc).to_be_bytes());
    bytes
}

#[test]
fn a_damaged_image_pastes_nothing() {
    let bytes = encode_png(&sample(500)).expect("it encodes");
    assert_eq!(paste(bytes[..bytes.len() / 2].to_vec()), None, "half of it");
    assert_eq!(
        paste(claiming(bytes.clone(), 3, 501)),
        None,
        "a row too many"
    );
    assert_eq!(paste(claiming(bytes.clone(), 16_384, 16_384)), None);
    assert_eq!(paste(claiming(bytes, u32::MAX >> 1, 2)), None);
    assert_eq!(paste(b"no image".to_vec()), None);
}
