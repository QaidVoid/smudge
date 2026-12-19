use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use smudge_core::widget::panel;
use smudge_test::Harness;

use super::*;

const WAIT: Duration = Duration::from_secs(10);

pub(super) fn wake_when_done(harness: &mut Harness) -> Receiver<()> {
    let (wake, done) = mpsc::channel();
    harness.app().set_remote_waker(move || {
        let _ = wake.send(());
    });
    done
}

fn start_test(run: impl FnOnce() -> Result<Decoded, ImageError> + Send + 'static) -> ImageSource {
    let (parent, root) = Owner::app_scope().expect("inside the app");
    let source = Source::new(&parent, None);
    submit(&root, Job::Test(Box::new(run), source.waiter()));
    ImageSource(Some(source))
}

pub(super) fn load_and_wait(start: impl FnOnce() -> ImageSource) -> LoadState {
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
    let result = load_and_wait(|| start_test(|| panic!("decoder panicked")));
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
        let loading = start_test(move || {
            begin
                .send(())
                .expect("the test receives the start notification");
            wait.recv_timeout(WAIT)
                .expect("the test releases the decoder");
            let pixels = [255, 0, 0, 255].repeat(1024 * 1024);
            decode::decode(&png_bytes(1024, 1024, Some(&pixels)))
        });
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

#[cfg(feature = "webp")]
#[test]
fn lossy_and_lossless_webp_decode_and_a_truncated_one_fails_without_panicking() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let LoadState::Ready(lossy) = load_and_wait(|| load_image(fixtures.join("lossy.webp"))) else {
        panic!("the lossy WebP was not decoded");
    };
    assert_eq!((lossy.width(), lossy.height()), (4, 2));
    for pixel in lossy.pixels().as_chunks::<4>().0 {
        assert!(pixel[0].abs_diff(20) < 8 && pixel[1].abs_diff(200) < 8);
        assert!(pixel[2].abs_diff(60) < 8 && pixel[3] == 255);
    }
    let lossless = std::fs::read(fixtures.join("lossless.webp")).expect("read the fixture");
    let LoadState::Ready(image) = load_and_wait(|| load_image_bytes(lossless.as_slice())) else {
        panic!("the lossless WebP was not decoded");
    };
    assert_eq!((image.width(), image.height()), (2, 1));
    assert_eq!(image.pixels(), &[255, 0, 0, 255, 0, 0, 128, 128]);
    assert_eq!(
        decode::decode(&lossless[..lossless.len() - 6]).err(),
        Some(ImageError::Corrupt)
    );
}

#[cfg(feature = "webp")]
#[test]
fn extended_webp_with_a_frame_larger_than_its_canvas_fails_before_decoding() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let lossy = std::fs::read(fixtures.join("lossy.webp")).expect("read the fixture");
    let extended = |frame_width: u16| {
        let mut vp8 = lossy[12..].to_vec();
        vp8[14..16].copy_from_slice(&frame_width.to_le_bytes());
        let mut body = b"WEBPVP8X".to_vec();
        body.extend_from_slice(&10_u32.to_le_bytes());
        body.extend_from_slice(&[0, 0, 0, 0, 3, 0, 0, 1, 0, 0]);
        body.extend_from_slice(&vp8);
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&body);
        bytes
    };
    let image = decode::decode(&extended(4))
        .expect("the matching frame decodes")
        .first;
    assert_eq!((image.width(), image.height()), (4, 2));
    assert_eq!(
        decode::decode(&extended(16_383)).err(),
        Some(ImageError::Corrupt)
    );
}

#[cfg(feature = "ico")]
fn bmp_entry(width: i32, height: i32, bits: u16, palette: &[[u8; 4]], rows: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&40_u32.to_le_bytes());
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&(height * 2).to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&bits.to_le_bytes());
    bytes.extend_from_slice(&[0; 16]);
    bytes.extend_from_slice(&(palette.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend(palette.iter().flatten());
    bytes.extend_from_slice(rows);
    bytes
}

#[cfg(feature = "ico")]
fn ico_bytes(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = vec![0, 0, 1, 0];
    bytes.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * entries.len();
    for entry in entries {
        let bits = if entry.starts_with(b"\x89PNG") {
            32
        } else {
            entry[14]
        };
        bytes.extend_from_slice(&[0, 0, 0, 0, 1, 0, bits, 0]);
        bytes.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += entry.len();
    }
    for entry in entries {
        bytes.extend_from_slice(entry);
    }
    bytes
}

#[cfg(feature = "ico")]
#[test]
fn ico_shows_its_largest_image_from_bitmap_or_png_entries() {
    let small = bmp_entry(1, 1, 24, &[], &[0, 0, 255, 0, 0, 0, 0, 0]);
    let png = png_bytes(2, 2, Some(&[0, 0, 255, 255].repeat(4)));
    let large = bmp_entry(
        3,
        2,
        8,
        &[[0, 0, 255, 0], [0, 255, 0, 0]],
        &[1, 1, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0b0100_0000, 0, 0, 0],
    );
    let bytes = ico_bytes(&[small.clone(), large.clone(), png.clone()]);
    let LoadState::Ready(image) = load_and_wait(|| load_image_bytes(bytes)) else {
        panic!("the ICO was not decoded");
    };
    assert_eq!((image.width(), image.height()), (3, 2));
    assert_eq!(
        image.pixels(),
        &[
            255, 0, 0, 255, 0, 0, 0, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0,
            255
        ]
    );
    let bytes = ico_bytes(&[small, png]);
    let LoadState::Ready(image) = load_and_wait(|| load_image_bytes(bytes)) else {
        panic!("the ICO with a PNG entry was not decoded");
    };
    assert_eq!((image.width(), image.height()), (2, 2));
    assert_eq!(image.pixels(), [0, 0, 255, 255].repeat(4).as_slice());
}

#[cfg(feature = "ico")]
#[test]
fn ico_32_bit_alpha_overrides_the_mask() {
    let entry = bmp_entry(
        2,
        1,
        32,
        &[],
        &[0, 0, 255, 128, 0, 255, 0, 0, 0b1100_0000, 0, 0, 0],
    );
    let LoadState::Ready(image) = load_and_wait(|| load_image_bytes(ico_bytes(&[entry]))) else {
        panic!("the ICO was not decoded");
    };
    assert_eq!(image.pixels(), &[128, 0, 0, 128, 0, 0, 0, 0]);
}

#[cfg(feature = "ico")]
#[test]
fn ico_prefers_the_deeper_of_two_equal_sizes() {
    let shallow = bmp_entry(1, 1, 8, &[[0, 0, 255, 0]], &[0, 0, 0, 0, 0, 0, 0, 0]);
    let deep = bmp_entry(1, 1, 24, &[], &[255, 0, 0, 0, 0, 0, 0, 0]);
    for entries in [[shallow.clone(), deep.clone()], [deep, shallow]] {
        let LoadState::Ready(image) = load_and_wait(|| load_image_bytes(ico_bytes(&entries)))
        else {
            panic!("the ICO was not decoded");
        };
        assert_eq!(image.pixels(), &[0, 0, 255, 255]);
    }
}

#[cfg(feature = "ico")]
#[test]
fn malformed_ico_fails_as_corrupt_without_panicking() {
    let mut beyond_end = ico_bytes(&[bmp_entry(1, 1, 24, &[], &[0; 8])]);
    beyond_end.truncate(beyond_end.len() - 1);
    let outside_palette = ico_bytes(&[bmp_entry(1, 1, 8, &[[0; 4]], &[5, 0, 0, 0, 0, 0, 0, 0])]);
    for bytes in [beyond_end, outside_palette, vec![0, 0, 1, 0, 0, 0]] {
        assert_eq!(decode::decode(&bytes).err(), Some(ImageError::Corrupt));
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
                Job::Test(
                    Box::new(move || {
                        start.send(n).expect("the test is still running");
                        Err(ImageError::Corrupt)
                    }),
                    Waiter {
                        send: channel(move |Delivery { result, .. }| {
                            assert!(matches!(result, Err(ImageError::Corrupt)));
                            completed.borrow_mut().push(n);
                        }),
                        live: Arc::downgrade(&live),
                    },
                ),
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

#[cfg(any(feature = "png", feature = "svg", feature = "gif", feature = "webp"))]
pub(super) fn in_app<T>(harness: &mut Harness, run: impl FnOnce() -> T) -> T {
    let mut value = None;
    harness.app().configure(|_| value = Some(run()));
    value.expect("configure ran")
}

#[cfg(any(feature = "png", feature = "svg", feature = "gif", feature = "webp"))]
pub(super) fn wait_for_images(harness: &mut Harness, done: &Receiver<()>, sources: &[ImageSource]) {
    let deadline = std::time::Instant::now() + WAIT;
    while sources
        .iter()
        .any(|source| source.state() == LoadState::Loading)
    {
        done.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("the worker notified the app");
        harness.frame();
    }
}

#[cfg(feature = "png")]
#[test]
fn a_cached_raster_preview_never_satisfies_a_full_resolution_request() {
    let bytes = png_bytes(1, 1, Some(&[128, 0, 0, 255]));
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let load_preview = || load_image_bytes_preview(bytes.as_slice());
    let preview = in_app(&mut harness, load_preview);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&preview));
    let image = preview.image().expect("the preview decoded");
    let hit = in_app(&mut harness, load_preview);
    assert_eq!(hit.image().expect("the preview is cached").id(), image.id());

    let full = in_app(&mut harness, || load_image_bytes(bytes.as_slice()));
    assert_eq!(full.state(), LoadState::Loading);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&full));
    let full = full.image().expect("the full image decoded separately");
    assert_eq!(full.pixels(), image.pixels());
    assert_ne!(full.id(), image.id());
}

#[cfg(feature = "svg")]
#[test]
fn a_cached_svg_preview_never_satisfies_a_full_resolution_request() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><rect width="1" height="1" fill="red"/></svg>"#;
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let preview = in_app(&mut harness, || {
        load_svg_bytes_preview(svg.as_slice(), 4097.0)
    });
    wait_for_images(&mut harness, &done, std::slice::from_ref(&preview));
    let image = preview.image().expect("the preview fits the pixel budget");
    assert_eq!(image.natural_size(), (4097, 4097));
    assert_eq!((image.width(), image.height()), (4096, 4096));

    let full = in_app(&mut harness, || load_svg_bytes(svg.as_slice(), 4097.0));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&full));
    assert_eq!(full.state(), LoadState::Failed(ImageError::TooLarge));
}

#[cfg(feature = "png")]
fn load_bytes_in(harness: &mut Harness, done: &Receiver<()>, bytes: &[u8]) -> ImageSource {
    let source = in_app(harness, || load_image_bytes(bytes));
    wait_for_images(harness, done, std::slice::from_ref(&source));
    source
}

#[cfg(any(feature = "png", feature = "svg"))]
pub(super) struct TestImageFile(pub(super) PathBuf);

#[cfg(any(feature = "png", feature = "svg"))]
impl TestImageFile {
    pub(super) fn new(bytes: &[u8]) -> Self {
        Self::with_extension(bytes, "asset")
    }

    pub(super) fn with_extension(bytes: &[u8], extension: &str) -> Self {
        let dir = std::env::temp_dir();
        for index in 0..100 {
            let path = dir.join(format!(
                "smudge-image-test-{}-{index}.{extension}",
                std::process::id()
            ));
            match std::fs::File::create_new(&path) {
                Ok(mut file) => {
                    let file_path = Self(path);
                    Self::write(&mut file, bytes, 1_000_000);
                    return file_path;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => panic!("could not create test image file: {e}"),
            }
        }
        panic!("all test image file names are taken");
    }

    #[cfg(all(unix, feature = "png"))]
    pub(super) fn rename_to(mut self, path: &Path) {
        std::fs::rename(&self.0, path).expect("replace the destination test image");
        self.0.clear();
    }

    fn write(file: &mut std::fs::File, bytes: &[u8], seconds: u64) {
        use std::io::Write;
        file.write_all(bytes).expect("write test image");
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(seconds))
            .expect("set test image modification time");
    }
}

#[cfg(any(feature = "png", feature = "svg"))]
impl Drop for TestImageFile {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

#[cfg(feature = "png")]
#[test]
fn a_thousand_file_loads_reuse_one_decode_after_worker_validation() {
    let bytes = png_bytes(1, 1, Some(&[42, 0, 0, 255]));
    let file = TestImageFile::new(&bytes);
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let sources: Vec<_> = in_app(&mut harness, || {
        (0..1000).map(|_| load_image(&file.0)).collect()
    });
    assert!(
        sources
            .iter()
            .all(|source| source.state() == LoadState::Loading)
    );
    wait_for_images(&mut harness, &done, &sources);
    let image = sources[0].image().expect("the file loaded");
    assert!(
        sources
            .iter()
            .all(|source| source.image().as_ref() == Some(&image))
    );
    drop(sources);
    let cached = in_app(&mut harness, || load_image(&file.0));
    assert_eq!(cached.state(), LoadState::Loading);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&cached));
    assert_eq!(cached.image(), Some(image));
}

#[cfg(feature = "png")]
#[test]
fn changing_only_the_modification_time_invalidates_a_file_entry() {
    let bytes = png_bytes(1, 1, Some(&[43, 0, 0, 255]));
    let file = TestImageFile::new(&bytes);
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let first = in_app(&mut harness, || load_image(&file.0));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&first));
    let first = first.image().expect("initial image");
    TestImageFile::write(
        &mut std::fs::File::create(&file.0).expect("open test image"),
        &bytes,
        1_000_120,
    );
    let second = in_app(&mut harness, || load_image(&file.0));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&second));
    let second = second.image().expect("image decoded again");
    assert_ne!(first, second);
    assert_eq!(first.pixels(), second.pixels());
}

#[cfg(feature = "png")]
#[test]
fn pending_byte_loads_finish_for_other_owners_after_the_first_is_cleaned_up() {
    let bytes = png_bytes(1, 1, Some(&[44, 0, 0, 255]));
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let (first, second, third) = in_app(&mut harness, || {
        let root = Owner::app_root().expect("inside the app");
        let cache = app_cache(&root);
        let owner = root.child();
        let source = Source::new(&owner, None);
        let key = cache.bytes_key(&bytes, crate::LoadResolution::Full);
        assert!(matches!(
            cache.request(&key, source.waiter()),
            Request::Decode
        ));
        web::submit(
            &root,
            Job::Bytes(cache, key, bytes.clone(), crate::LoadResolution::Full),
        );
        let second = load_image_bytes(bytes.as_slice());
        let third = load_image_bytes(bytes.as_slice());
        owner.cleanup();
        (ImageSource(Some(source)), second, third)
    });
    assert_eq!(first.state(), LoadState::Failed(ImageError::NoApp));
    assert_eq!(second.state(), LoadState::Loading);
    assert_eq!(third.state(), LoadState::Loading);
    harness.app().run_due_timers();
    harness.frame();
    assert_eq!(first.state(), LoadState::Failed(ImageError::NoApp));
    let image = second
        .image()
        .expect("remaining owner got the decoded image");
    assert_eq!(image.pixels(), &[44, 0, 0, 255]);
    assert_eq!(third.image(), Some(image));
}

#[cfg(feature = "png")]
#[test]
fn a_cached_byte_hit_is_immediate_and_refreshes_the_lru_order() {
    let [old, other, new] = [45, 46, 47].map(|red| png_bytes(1, 1, Some(&[red, 0, 0, 255])));
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    in_app(&mut harness, || set_cache_capacity(8));
    let old_id = load_bytes_in(&mut harness, &done, &old)
        .image()
        .expect("old image")
        .id();
    let other_id = load_bytes_in(&mut harness, &done, &other)
        .image()
        .expect("other image")
        .id();
    let hit = in_app(&mut harness, || load_image_bytes(old.as_slice()));
    assert_eq!(hit.image().expect("ready at once").id(), old_id);
    drop(hit);
    drop(load_bytes_in(&mut harness, &done, &new));
    let still_cached = in_app(&mut harness, || load_image_bytes(old.as_slice()));
    assert_eq!(
        still_cached.image().expect("recent image survived").id(),
        old_id
    );
    let evicted = in_app(&mut harness, || load_image_bytes(other.as_slice()));
    assert_eq!(evicted.state(), LoadState::Loading);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&evicted));
    assert_ne!(evicted.image().expect("image decoded again").id(), other_id);
}

#[cfg(all(feature = "svg", not(target_arch = "wasm32")))]
#[test]
fn svg_bytes_are_cached_by_content_and_size() {
    let svg: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4"><rect width="8" height="4" fill="#ff0000" opacity=".5"/></svg>"##;
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let first = in_app(&mut harness, || load_svg_bytes(svg, 8.0));
    assert_eq!(first.state(), LoadState::Loading);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&first));
    let first_id = first.image().expect("the bytes rendered").id();

    let again = in_app(&mut harness, || load_svg_bytes(svg, 8.0));
    let LoadState::Ready(image) = again.state() else {
        panic!("equal bytes at the same size are ready at once");
    };
    assert_eq!(image.id(), first_id, "the same pixels, not a second render");

    let green = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4"><rect width="8" height="4" fill="#00ff00" opacity=".5"/></svg>"##;
    assert_eq!(green.len(), svg.len(), "only the content differs");
    let other_content = in_app(&mut harness, || load_svg_bytes(green, 8.0));
    assert_eq!(
        other_content.state(),
        LoadState::Loading,
        "other bytes at the same size render again"
    );
    wait_for_images(&mut harness, &done, std::slice::from_ref(&other_content));
    let other_content = other_content.image().expect("the other document rendered");
    assert_eq!(&other_content.pixels()[..4], &[0, 128, 0, 128]);

    let other = in_app(&mut harness, || load_svg_bytes(svg, 12.0));
    assert_eq!(
        other.state(),
        LoadState::Loading,
        "another size renders again"
    );
    wait_for_images(&mut harness, &done, std::slice::from_ref(&other));
    let other = other.image().expect("the other size rendered");
    assert_eq!((other.width(), other.height()), (12, 6));
    assert_ne!(other.id(), first_id);
}

#[cfg(feature = "png")]
#[test]
fn eviction_prefers_unheld_images_over_older_held_images() {
    let [held, unused, new] = [48, 49, 50].map(|red| png_bytes(1, 1, Some(&[red, 0, 0, 255])));
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    in_app(&mut harness, || set_cache_capacity(8));
    let source = load_bytes_in(&mut harness, &done, &held);
    let id = source.image().expect("held image").id();
    drop(load_bytes_in(&mut harness, &done, &unused));
    drop(load_bytes_in(&mut harness, &done, &new));
    drop(source);
    let hit = in_app(&mut harness, || load_image_bytes(held.as_slice()));
    assert_eq!(hit.image().expect("held entry was retained").id(), id);
    let evicted = in_app(&mut harness, || load_image_bytes(unused.as_slice()));
    assert_eq!(evicted.state(), LoadState::Loading);
}

#[cfg(feature = "png")]
#[test]
fn a_capacity_of_zero_shares_only_while_a_source_holds_the_image() {
    let bytes = png_bytes(1, 1, Some(&[51, 0, 0, 255]));
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let source = load_bytes_in(&mut harness, &done, &bytes);
    let id = source.image().expect("held image").id();
    in_app(&mut harness, || set_cache_capacity(0));
    let hit = in_app(&mut harness, || load_image_bytes(bytes.as_slice()));
    assert_eq!(
        hit.image().expect("live source still shares pixels").id(),
        id
    );
    drop((source, hit));
    let miss = in_app(&mut harness, || load_image_bytes(bytes.as_slice()));
    assert_eq!(miss.state(), LoadState::Loading);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&miss));
    drop(miss);
    assert_eq!(
        in_app(&mut harness, || load_image_bytes(bytes.as_slice())).state(),
        LoadState::Loading
    );
}

#[cfg(feature = "png")]
#[test]
fn cached_pixels_survive_remounts_but_do_not_cross_applications() {
    let bytes = png_bytes(1, 1, Some(&[52, 0, 0, 255]));
    let mut first = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut first);
    let id = load_bytes_in(&mut first, &done, &bytes)
        .image()
        .expect("first app image")
        .id();
    first.app().remount(panel);
    let cached = in_app(&mut first, || load_image_bytes(bytes.as_slice()));
    assert_eq!(cached.image().expect("survived remount").id(), id);
    let mut second = in_app(&mut first, || Harness::new(4.0, 4.0, 1.0, panel));
    let different_app = in_app(&mut second, || load_image_bytes(bytes.as_slice()));
    assert_eq!(different_app.state(), LoadState::Loading);
}

#[cfg(feature = "png")]
#[test]
fn a_new_image_cannot_displace_a_held_entry_when_the_cache_is_full() {
    let [old, new] = [53, 54].map(|red| png_bytes(1, 1, Some(&[red, 0, 0, 255])));
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    in_app(&mut harness, || set_cache_capacity(4));
    let held = load_bytes_in(&mut harness, &done, &old);
    let old_id = held.image().expect("held image").id();
    let not_retained = load_bytes_in(&mut harness, &done, &new);
    let new_id = not_retained.image().expect("new image").id();
    let shared = in_app(&mut harness, || load_image_bytes(new.as_slice()));
    assert_eq!(
        shared
            .image()
            .expect("sharing did not require eviction")
            .id(),
        new_id
    );
    drop((held, shared, not_retained));
    let hit = in_app(&mut harness, || load_image_bytes(old.as_slice()));
    assert_eq!(
        hit.image().expect("held entry was not displaced").id(),
        old_id
    );
    assert_eq!(
        in_app(&mut harness, || load_image_bytes(new.as_slice())).state(),
        LoadState::Loading
    );
}

#[cfg(all(feature = "png", unix))]
#[test]
fn a_directory_suffix_on_a_file_is_not_a_cache_hit() {
    let bytes = png_bytes(1, 1, Some(&[55, 0, 0, 255]));
    let file = TestImageFile::new(&bytes);
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let first = in_app(&mut harness, || load_image(&file.0));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&first));
    assert!(first.image().is_some());
    let invalid = in_app(&mut harness, || load_image(file.0.join(".")));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&invalid));
    assert_eq!(invalid.state(), LoadState::Failed(ImageError::Unreadable));
}

#[test]
fn a_nested_apps_wasm_queue_does_not_wait_for_the_outer_apps_frame() {
    fn queue_test_work(harness: &mut Harness) -> ImageSource {
        let mut handle = None;
        harness.app().configure(|_| {
            let root = Owner::app_root().expect("inside the app");
            let source = Source::new(&root, None);
            web::submit(
                &root,
                Job::Test(
                    Box::new(|| Err(ImageError::UnsupportedFormat)),
                    source.waiter(),
                ),
            );
            handle = Some(ImageSource(Some(source)));
        });
        handle.expect("the app started a load")
    }

    let mut outer = Harness::new(4.0, 4.0, 1.0, panel);
    let outer_source = queue_test_work(&mut outer);
    let mut inner = None;
    outer.app().configure(|_| {
        inner = Some(Harness::new(4.0, 4.0, 1.0, panel));
    });
    let mut inner = inner.expect("nested app created");
    let inner_source = queue_test_work(&mut inner);
    inner.app().run_due_timers();
    inner.frame();
    assert_eq!(
        inner_source.state(),
        LoadState::Failed(ImageError::UnsupportedFormat)
    );
    assert_eq!(outer_source.state(), LoadState::Loading);
}

/// Runs a load in the request owner's effect when the caller flushes it.
#[cfg(any(feature = "png", all(feature = "svg", not(target_arch = "wasm32"))))]
pub(super) fn effect_loader<T: 'static>(
    owner: &Owner,
    load: impl Fn(u32) -> T + 'static,
) -> impl Fn(u32) -> T {
    let (request, start) = signal_local(0);
    let (send, result) = mpsc::channel();
    owner.with(|| {
        smudge_core::reactive::RenderEffect::new(move || {
            let n = request.get();
            if n != 0 {
                assert!(send.send(load(n)).is_ok());
            }
        })
    });
    move |n| {
        start.set(n);
        smudge_core::reactive::flush();
        result.try_recv().expect("the effect started the request")
    }
}

#[cfg(feature = "png")]
#[test]
fn uncached_and_cached_loads_belong_to_the_effect_that_started_them() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let parent = in_app(&mut harness, Owner::new);
    let bytes = png_bytes(1, 1, Some(&[9, 8, 7, 255]));
    let sibling_bytes = bytes.clone();
    let file = TestImageFile::new(&bytes);
    let ambient = Owner::root();
    let load = effect_loader(&parent, move |n| match n {
        3 => load_image(&file.0),
        4 => load_image_bytes(vec![0; MAX_INPUT_BYTES + 1]),
        _ => load_image_bytes(bytes.as_slice()),
    });
    let source = ambient.with(|| load(1));
    assert_eq!(source.state(), LoadState::Loading);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&source));
    assert_eq!(source.image().unwrap().pixels(), &[9, 8, 7, 255]);
    let hit = ambient.with(|| load(2));
    let id = source.image().unwrap().id();
    assert_eq!(hit.image().unwrap().id(), id);
    let from_file = ambient.with(|| load(3));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&from_file));
    assert_eq!(from_file.image().unwrap().pixels(), &[9, 8, 7, 255]);
    let rejected = ambient.with(|| load(4));
    assert_eq!(rejected.state(), LoadState::Failed(ImageError::TooLarge));
    parent.cleanup();
    assert_eq!(rejected.state(), LoadState::Failed(ImageError::NoApp));
    assert_eq!(from_file.state(), LoadState::Failed(ImageError::NoApp));
    assert_eq!(hit.state(), LoadState::Failed(ImageError::NoApp));
    assert_eq!(source.state(), LoadState::Failed(ImageError::NoApp));
    let sibling = in_app(&mut harness, Owner::new);
    let shared = sibling.with(|| load_image_bytes(sibling_bytes));
    assert_eq!(shared.image().unwrap().id(), id);
}
