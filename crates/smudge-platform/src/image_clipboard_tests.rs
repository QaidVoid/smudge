//! Tests for copied images that are on their way to the clipboard.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};

use smudge_core::clipboard::{Clipboard, CopiedImage, MemoryClipboard, PastedImage, Reading};
use smudge_core::image::Image;

use super::{Images, Mark, SystemClipboard};
use crate::backend::Waker;

thread_local! {
    /// What the system of the running test tells.
    static MARK: Cell<Mark> = const { Cell::new(Mark { count: 1, owner: None }) };
}

fn mark(count: isize, owner: Option<usize>) {
    MARK.set(Mark { count, owner });
}

/// Returns a clipboard, the text that the system has, and what hears of each encoded
/// image.
fn clipboard() -> (SystemClipboard, MemoryClipboard, Receiver<()>) {
    let (send, wakes) = channel();
    let waker = Waker::new(move |_| {
        let _ = send.send(());
    });
    let system = MemoryClipboard::default();
    let clipboard = SystemClipboard {
        text: Box::new(system.clone()),
        images: Images::new(waker, || MARK.get()),
    };
    (clipboard, system, wakes)
}

fn image(text: &str, encode: fn(&Image) -> Option<Vec<u8>>) -> CopiedImage {
    CopiedImage {
        image: Image::from_straight_rgba(1, 1, vec![0; 4]).unwrap(),
        text: Some(text.into()),
        encode,
    }
}

fn at_once(_: &Image) -> Option<Vec<u8>> {
    Some(vec![7])
}

/// Returns the text and the PNG that go to the system now.
fn goes(clipboard: &SystemClipboard) -> Option<(String, Option<Vec<u8>>)> {
    let (content, png) = clipboard.images.borrow_mut().encoded()?;
    let text = content.own_text().unwrap_or_default();
    Some((text.into(), png.map(|png| png.to_vec())))
}

#[test]
fn a_later_text_ends_a_copied_image_however_long_that_encodes() {
    static GATE: Mutex<()> = Mutex::new(());
    fn slowly(image: &Image) -> Option<Vec<u8>> {
        let _open = GATE.lock().unwrap();
        at_once(image)
    }
    let copies: [fn(&mut SystemClipboard, String) -> bool; 3] = [
        |clipboard, text| clipboard.try_set(text),
        |clipboard, text| clipboard.try_set_sensitive(text),
        |clipboard, text| clipboard.try_set_for_cut(text),
    ];
    for copy_text in copies {
        let (mut clipboard, mut system, wakes) = clipboard();
        let closed = GATE.lock().unwrap();
        assert!(clipboard.try_set_image(image("caption", slowly)));
        assert_eq!(clipboard.get().as_deref(), Some("caption"));
        assert!(copy_text(&mut clipboard, "later".into()));
        drop(closed);
        wakes.recv().unwrap();
        assert_eq!(goes(&clipboard), None);
        assert!(clipboard.images.borrow_mut().last().is_none());
        assert_eq!(clipboard.get().as_deref(), Some("later"));
        assert_eq!(system.get().as_deref(), Some("later"));
    }
}

#[test]
fn a_later_image_ends_one_that_still_encodes() {
    static GATE: Mutex<()> = Mutex::new(());
    fn slowly(_: &Image) -> Option<Vec<u8>> {
        let _open = GATE.lock().unwrap();
        Some(vec![1])
    }
    let (mut clipboard, _, wakes) = clipboard();
    let closed = GATE.lock().unwrap();
    assert!(clipboard.try_set_image(image("first", slowly)));
    assert!(clipboard.try_set_image(image("second", at_once)));
    wakes.recv().unwrap();
    assert_eq!(goes(&clipboard), Some(("second".into(), Some(vec![7]))));
    drop(closed);
    wakes.recv().unwrap();
    assert_eq!(goes(&clipboard), None);
}

#[test]
fn a_copy_of_another_program_ends_a_copied_image() {
    let (mut clipboard, mut system, wakes) = clipboard();
    for ends in [false, true] {
        mark(1, None);
        assert!(clipboard.try_set_image(image("caption", at_once)));
        wakes.recv().unwrap();
        system.set("theirs".into());
        mark(2, Some(5));
        if ends {
            assert!(clipboard.images.borrow_mut().last().is_none());
        }
        assert_eq!(clipboard.get().as_deref(), Some("theirs"));
        assert_eq!(goes(&clipboard), None);
    }
}

#[test]
fn a_program_that_takes_the_image_before_does_not_end_the_next_one() {
    let (mut clipboard, _, wakes) = clipboard();
    clipboard.images.borrow_mut().own = Some(5);
    mark(1, Some(5));
    assert!(clipboard.try_set_image(image("caption", at_once)));
    wakes.recv().unwrap();
    mark(2, Some(5));
    let pasted = clipboard.read_image(&[]);
    assert!(matches!(pasted, Reading::Done(Some(PastedImage::Own(_)))));
    assert_eq!(goes(&clipboard), Some(("caption".into(), Some(vec![7]))));
}
