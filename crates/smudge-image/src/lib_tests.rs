use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use smudge_core::widget::panel;
use smudge_test::Harness;

use super::*;

const WAIT: Duration = Duration::from_secs(10);

fn wake_when_done(harness: &mut Harness) -> Receiver<()> {
    let (wake, done) = mpsc::channel();
    harness.app().set_remote_waker(move || {
        let _ = wake.send(());
    });
    done
}

fn load_and_wait(start: impl FnOnce() -> ImageSource) -> LoadState {
    let source = RefCell::new(None);
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    harness
        .app()
        .configure(|_| *source.borrow_mut() = Some(start()));
    done.recv_timeout(WAIT).expect("the worker sent a result");
    harness.frame();
    source.into_inner().expect("the app started a load").state()
}

#[test]
fn loading_outside_an_app_reports_no_app() {
    assert_eq!(
        load_image_bytes(vec![1, 2, 3]).state(),
        LoadState::Failed(ImageError::NoApp)
    );
    Owner::new().with(|| {
        assert_eq!(
            load_image("no-owner.png").state(),
            LoadState::Failed(ImageError::NoApp)
        );
    });
}

#[test]
fn missing_and_unreadable_paths_are_distinct() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert_eq!(
        load_and_wait(|| load_image(dir.join("does-not-exist.png"))),
        LoadState::Failed(ImageError::NotFound)
    );
    assert_eq!(
        load_and_wait(|| load_image(dir)),
        LoadState::Failed(ImageError::Unreadable)
    );
}

#[test]
fn a_decode_panic_is_delivered_as_corrupt() {
    let result = load_and_wait(|| start(Input::Test(Box::new(|| panic!("decoder panicked")))));
    assert_eq!(result, LoadState::Failed(ImageError::Corrupt));
}

#[cfg(feature = "png")]
fn png_bytes(width: u32, height: u32, pixels: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().expect("write a PNG header");
    if let Some(pixels) = pixels {
        writer.write_image_data(pixels).expect("write PNG pixels");
        writer.finish().expect("finish writing PNG");
    } else {
        drop(writer);
    }
    bytes
}

#[cfg(feature = "png")]
#[test]
fn frames_do_not_wait_for_decode_and_the_next_frame_draws_the_pixels() {
    use smudge_core::geometry::Color;
    use smudge_core::style::px;
    use smudge_widgets::image;

    let (begin, entered) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let source = RefCell::new(None);
    harness.app().remount(|| {
        let loading = start(Input::Test(Box::new(move || {
            begin
                .send(())
                .expect("the test receives the start notification");
            wait.recv_timeout(WAIT)
                .expect("the test releases the decoder");
            let pixels = [255, 0, 0, 255].repeat(1024 * 1024);
            load(Input::Bytes(png_bytes(1024, 1024, Some(&pixels))))
        })));
        *source.borrow_mut() = Some(loading.clone());
        image(loading)
            .width(px(4.0))
            .height(px(4.0))
            .background(Color::rgb(0, 0, 255))
    });
    let source = source.into_inner().expect("the app started a load");
    entered
        .recv_timeout(WAIT)
        .expect("a worker started decoding");
    for _ in 0..3 {
        harness.advance(Duration::from_millis(16));
        assert_eq!(source.state(), LoadState::Loading);
        assert_eq!(harness.pixel(2, 2), Some([0, 0, 255, 255]));
    }
    release.send(()).expect("the decoder is waiting");
    done.recv_timeout(WAIT).expect("the worker sent a result");
    assert_eq!(source.state(), LoadState::Loading);
    harness.frame();
    assert!(matches!(source.state(), LoadState::Ready(_)));
    assert_eq!(harness.pixel(2, 2), Some([255, 0, 0, 255]));
}

#[cfg(feature = "png")]
#[test]
fn png_bytes_are_premultiplied_and_invalid_data_becomes_failed() {
    let bytes = png_bytes(1, 1, Some(&[255, 120, 20, 128]));
    let LoadState::Ready(image) = load_and_wait(|| load_image_bytes(bytes.as_slice())) else {
        panic!("the PNG was not decoded");
    };
    assert_eq!(image.pixels(), &[128, 60, 10, 128]);
    assert_eq!(
        load_and_wait(|| load_image_bytes(&bytes[..bytes.len() - 3])),
        LoadState::Failed(ImageError::Corrupt)
    );
    let mut broken = bytes.clone();
    broken[12] = b'X';
    assert_eq!(
        load_and_wait(|| load_image_bytes(broken)),
        LoadState::Failed(ImageError::Corrupt)
    );
    assert_eq!(
        load_and_wait(|| load_image_bytes(b"unknown image bytes".as_slice())),
        LoadState::Failed(ImageError::UnsupportedFormat)
    );
}

#[cfg(feature = "png")]
#[test]
fn oversize_png_header_is_rejected_before_reading_image_data() {
    for (w, h) in [(16_385, 1), (8_192, 8_192)] {
        let bytes = png_bytes(w, h, None);
        assert_eq!(
            load_and_wait(|| load_image_bytes(bytes)),
            LoadState::Failed(ImageError::TooLarge)
        );
    }
}

#[cfg(feature = "jpeg")]
#[test]
fn jpeg_loads_from_a_path_and_yields_rgb_pixels() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/blue.jpg");
    let LoadState::Ready(image) = load_and_wait(|| load_image(file)) else {
        panic!("the JPEG was not decoded");
    };
    assert_eq!((image.width(), image.height()), (2, 3));
    for pixel in image.pixels().as_chunks::<4>().0 {
        assert!(pixel[0] < 8 && pixel[1].abs_diff(64) < 8 && pixel[2] > 246 && pixel[3] == 255);
    }
}

#[cfg(feature = "gif")]
#[test]
fn gif_draws_the_first_frame_at_its_offset_on_the_canvas() {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, 2, 2, &[255, 0, 0, 0, 0, 255])
            .expect("write a GIF header");
        let first = gif::Frame {
            left: 1,
            top: 1,
            width: 1,
            height: 1,
            buffer: vec![0].into(),
            ..Default::default()
        };
        let second = gif::Frame {
            buffer: vec![1].into(),
            ..first.clone()
        };
        encoder.write_frame(&first).expect("write the first frame");
        encoder
            .write_frame(&second)
            .expect("write the second frame");
    }
    let LoadState::Ready(image) = load_and_wait(|| load_image_bytes(bytes)) else {
        panic!("the GIF was not decoded");
    };
    assert_eq!((image.width(), image.height()), (2, 2));
    assert_eq!(
        image.pixels(),
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 255]
    );
}

#[test]
fn wasm_queue_uses_one_timer_per_frame_even_when_extra_timer_rounds_run() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let (start, started) = mpsc::channel();
    let completed = Rc::new(RefCell::new(Vec::new()));
    let live = Arc::new(());
    harness.app().configure(|_| {
        let root = Owner::app_root().expect("inside the app");
        for n in 0..3 {
            let completed = Rc::clone(&completed);
            let start = start.clone();
            web::submit(
                &root,
                Job {
                    input: Input::Test(Box::new(move || {
                        start.send(n).expect("the test is still running");
                        Err(ImageError::Corrupt)
                    })),
                    send: channel(move |result| {
                        assert_eq!(result, Err(ImageError::Corrupt));
                        completed.borrow_mut().push(n);
                    }),
                    live: Arc::downgrade(&live),
                },
            );
        }
    });
    for n in 0..3 {
        for _ in 0..3 {
            harness.app().run_due_timers();
        }
        assert_eq!(completed.borrow().len(), n);
        harness.frame();
        assert_eq!(&*completed.borrow(), &(0..n + 1).collect::<Vec<_>>());
        assert_eq!(started.try_recv().expect("the timer ran"), n);
    }
    assert!(started.try_recv().is_err());
    assert!(!harness.app().needs_frame());
    assert_eq!(harness.app().next_deadline(), None);
}
