//! A grid of photos that are drawn far smaller than they are.

use std::path::PathBuf;
use std::time::Duration;

use smudge::display_image;
use smudge::image::{
    DisplayImage, ImageSource, LoadState, load_image_display, load_image_preview,
    set_cache_capacity,
};
use smudge_core::app::App;
use smudge_core::element::{AnyElement, Element, IntoElement, for_each};
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::{Panel, panel};
use smudge_widgets::image;

use super::{Driver, Scene, Shared, VIEWPORT};

/// A photo of 1600 by 1200 pixels.
const PHOTO: &[u8] = include_bytes!("photo.jpg");

/// How many photos the grid shows.
const COUNT: usize = 200;

/// The size of each photo in the grid, in logical pixels.
const THUMBNAIL: Size = Size {
    width: 60.0,
    height: 45.0,
};

/// The grid with images that are decoded at the size they are drawn at.
pub(super) const DISPLAY: Scene = scene("s34", |driver| mount(driver, true));

/// The same grid with previews.
pub(super) const PREVIEW: Scene = scene("s34-preview", |driver| mount(driver, false));

const fn scene(key: &'static str, mount: fn(&mut Driver) -> Element<Panel>) -> Scene {
    Scene {
        key,
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount,
        step,
    }
}

/// One photo of the grid with the loader that brought it.
#[derive(Clone)]
enum Photo {
    Display(DisplayImage),
    Preview(ImageSource),
}

impl Photo {
    fn state(&self) -> LoadState {
        match self {
            Photo::Display(photo) => photo.state(),
            Photo::Preview(photo) => photo.state(),
        }
    }

    fn element(&self) -> AnyElement {
        let sized = |photo: Element<_>| {
            photo
                .width(px(THUMBNAIL.width))
                .height(px(THUMBNAIL.height))
                .into_any()
        };
        match self {
            Photo::Display(photo) => sized(display_image(photo.clone())),
            Photo::Preview(photo) => sized(image(photo.clone())),
        }
    }
}

/// The files of the grid, which go with it.
struct Files(Vec<PathBuf>);

impl Drop for Files {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The state that the driver writes.
pub(super) struct Photos {
    files: Files,
    shown: RwSignal<Vec<(u64, Photo)>>,
    dimmed: RwSignal<bool>,
    display: bool,
}

fn mount(driver: &mut Driver, display: bool) -> Element<Panel> {
    set_cache_capacity(0);
    let files = (0..COUNT).map(|at| {
        let name = format!("smudge-bench-{}-{at}.jpg", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, PHOTO).expect("the directory for temporary files takes the photos");
        path
    });
    let photos = Photos {
        files: Files(files.collect()),
        shown: RwSignal::new(Vec::new()),
        dimmed: RwSignal::new(false),
        display,
    };
    let (shown, dimmed) = (photos.shown.clone(), photos.dimmed.clone());
    driver.photos = Some(photos);
    panel()
        .background(move || Color::rgb(20, 20, if dimmed.get() { 24 } else { 28 }).into())
        .child(
            for_each(
                move || shown.get(),
                |(key, _)| *key,
                |(_, photo)| photo.element(),
            )
            .row()
            .wrap(true)
            .gap(Size::new(4.0, 4.0)),
        )
}

/// Loads all photos again and waits until the grid shows them. The frame that
/// follows repaints the whole grid.
fn step(driver: &Shared, app: &mut App, frame: u64) {
    let (shown, dimmed, display, paths) = {
        let driver = driver.borrow();
        let photos = driver
            .photos
            .as_ref()
            .expect("the scene mounted its photos");
        let paths = photos.files.0.clone();
        (
            photos.shown.clone(),
            photos.dimmed.clone(),
            photos.display,
            paths,
        )
    };
    shown.set(Vec::new());
    app.frame();
    driver.borrow_mut().note_injection();
    app.configure(|_| {
        let photos = paths.iter().enumerate().map(|(at, path)| {
            let photo = if display {
                Photo::Display(load_image_display(path))
            } else {
                Photo::Preview(load_image_preview(path))
            };
            (frame * COUNT as u64 + at as u64, photo)
        });
        shown.set(photos.collect());
    });
    let is_ready = |(_, photo): &(u64, Photo)| matches!(photo.state(), LoadState::Ready(_));
    while !shown.with(|photos| photos.iter().all(is_ready)) {
        std::thread::sleep(Duration::from_micros(200));
        app.run_tasks();
        app.frame();
    }
    dimmed.update(|dimmed| *dimmed = !*dimmed);
}

/// The bytes of pixels that the photos of the grid hold.
#[cfg(test)]
pub(super) fn retained(driver: &Shared) -> usize {
    let driver = driver.borrow();
    let photos = driver
        .photos
        .as_ref()
        .expect("the scene mounted its photos");
    let bytes = |(_, photo): &(u64, Photo)| match photo.state() {
        LoadState::Ready(image) => image.pixels().len(),
        other => panic!("a photo is missing: {other:?}"),
    };
    photos.shown.with(|photos| photos.iter().map(bytes).sum())
}
