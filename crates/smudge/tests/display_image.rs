//! Images decoded at the size their elements are drawn at.
#![cfg(feature = "image")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use smudge::core::semantics::Role;
use smudge::display_image;
use smudge::image::{DisplayImage, LoadState, load_image_bytes_display};
use smudge::prelude::*;
use smudge_test::Harness;

/// 64 by 32 pixels, the left half red and the right half blue.
const PHOTO: &[u8] = include_bytes!("fixtures/halves.png");

struct Stage {
    harness: Harness,
    done: Receiver<()>,
    photo: DisplayImage,
}

fn stage<E: IntoElement>(size: [f32; 2], scale: f32, build: impl Fn(DisplayImage) -> E) -> Stage {
    let mut harness = Harness::new(size[0], size[1], scale, panel);
    let (wake, done) = channel();
    harness.app().set_remote_waker(move || {
        let _ = wake.send(());
    });
    let made = Rc::new(RefCell::new(None));
    let keep = Rc::clone(&made);
    harness.app().configure(move |_| {
        keep.replace(Some(load_image_bytes_display(PHOTO)));
    });
    let photo = made.take().expect("the app made the photo");
    let shown = photo.clone();
    harness.app().remount(|| build(shown));
    harness.frame();
    Stage {
        harness,
        done,
        photo,
    }
}

impl Stage {
    fn wait(&mut self) {
        self.harness.frame();
        let patience = Duration::from_secs(10);
        self.done.recv_timeout(patience).expect("a decode ends");
        self.harness.settle();
    }

    fn pixels(&self) -> u32 {
        match self.photo.state() {
            LoadState::Ready(image) => image.width(),
            other => panic!("no pixels: {other:?}"),
        }
    }
}

fn bounds(stage: &mut Stage) -> Size {
    let nodes = stage.harness.app().semantics_nodes();
    let photo = nodes
        .iter()
        .find(|node| node.label.as_deref() == Some("Photo"));
    photo.expect("the photo shows").bounds.size()
}

fn photo(source: DisplayImage) -> Element<ImageView> {
    display_image(source)
        .role(Role::Image)
        .accessible_label("Photo")
}

#[test]
fn the_natural_size_lays_out_before_the_pixels_and_stays() {
    let mut stage = stage([100.0, 100.0], 1.0, |source| {
        row().align_items(Align::Start).child(photo(source))
    });
    assert_eq!(bounds(&mut stage), Size::new(64.0, 32.0));
    assert_eq!(stage.photo.state(), LoadState::Loading);
    stage.wait();
    assert_eq!(stage.pixels(), 64);
    assert_eq!(bounds(&mut stage), Size::new(64.0, 32.0));
}

#[test]
fn a_smaller_decode_keeps_the_aspect_and_covers_the_element() {
    let mut stage = stage([100.0, 100.0], 1.0, |source| {
        column()
            .align_items(Align::Start)
            .child(photo(source).width(px(16.0)))
    });
    assert_eq!(bounds(&mut stage), Size::new(16.0, 8.0));
    stage.wait();
    assert_eq!(stage.pixels(), 16);
    assert_eq!(bounds(&mut stage), Size::new(16.0, 8.0));
    assert_eq!(stage.harness.pixel(2, 4), Some([255, 0, 0, 255]));
    assert_eq!(stage.harness.pixel(13, 4), Some([0, 0, 255, 255]));
    stage.harness.assert_matches_full_repaint();
}

#[test]
fn a_zoom_and_the_scale_ask_for_other_pixels() {
    let width = RwSignal::new(16.0);
    let bound = width.clone();
    let mut stage = stage([100.0, 100.0], 1.0, move |source| {
        let width = bound.clone();
        row()
            .align_items(Align::Start)
            .child(photo(source).width(move || px(width.get())).height(px(8.0)))
    });
    stage.wait();
    assert_eq!(stage.pixels(), 16);
    width.set(32.0);
    stage.wait();
    assert_eq!(stage.pixels(), 32);
    stage.harness.assert_matches_full_repaint();

    stage
        .harness
        .app()
        .set_viewport(Size::new(100.0, 100.0), 2.0);
    stage.wait();
    assert_eq!(stage.pixels(), 64);
}

#[test]
fn a_removed_element_withdraws_while_its_parent_stays() {
    let shown = RwSignal::new(true);
    let bound = shown.clone();
    let mut stage = stage([100.0, 100.0], 1.0, move |source| {
        let bound = bound.clone();
        row()
            .align_items(Align::Start)
            .child(show(move || bound.get(), move || photo(source.clone())))
    });
    stage.wait();
    assert_eq!(stage.pixels(), 64);
    shown.set(false);
    stage.harness.settle();
    assert_eq!(stage.photo.state(), LoadState::Loading, "no view is left");
    shown.set(true);
    stage.harness.settle();
    assert_eq!(stage.pixels(), 64, "its pixels were still in the cache");
}
