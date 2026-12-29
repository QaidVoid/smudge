use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::widget::panel;
use smudge_test::Harness;

use super::*;
use crate::set_cache_capacity;
use crate::tests::{TestImageFile, in_app};

/// Work that the image handed over. It runs when the test says so, on the
/// thread of the test.
struct Work {
    run: RefCell<Option<Box<dyn FnOnce()>>>,
    started: Cell<bool>,
}

type Hook = Box<dyn FnOnce()>;

thread_local! {
    static WORK: RefCell<Vec<Rc<Work>>> = const { RefCell::new(Vec::new()) };
    static BEFORE_LOOKUP: RefCell<Option<Hook>> = const { RefCell::new(None) };
    static WEAK: Cell<bool> = const { Cell::new(false) };
}

pub(super) struct Ticket(Rc<Work>);

impl Ticket {
    pub(super) fn cancel(self) -> Result<(), Ticket> {
        if self.0.started.get() {
            return Err(self);
        }
        Ok(())
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if !self.0.started.get() {
            self.0.run.take();
        }
    }
}

pub(super) fn hand_over(run: Box<dyn FnOnce()>) -> Ticket {
    let work = Rc::new(Work {
        run: RefCell::new(Some(run)),
        started: Cell::new(false),
    });
    WORK.with(|all| all.borrow_mut().push(Rc::clone(&work)));
    Ticket(work)
}

pub(crate) fn before_lookup() {
    let hook = BEFORE_LOOKUP.with(RefCell::take);
    if let Some(hook) = hook {
        hook();
    }
}

pub(crate) fn is_weak() -> bool {
    WEAK.get()
}

/// Takes the work that waits, and marks it as started, so it cannot be taken
/// back anymore.
fn start() -> Vec<Rc<Work>> {
    let mut work = WORK.with(RefCell::take);
    work.retain(|work| work.run.borrow().is_some());
    for work in &work {
        work.started.set(true);
    }
    work
}

fn release(work: &Work) {
    let run = work.run.take().expect("the work was not released yet");
    run();
}

struct Stage {
    harness: Harness,
    image: DisplayImage,
}

impl Stage {
    fn new(load: impl FnOnce() -> DisplayImage) -> Stage {
        start();
        WEAK.set(false);
        let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
        let image = in_app(&mut harness, load);
        Stage { harness, image }
    }

    /// Runs what was handed over until nothing more comes.
    fn settle(&mut self) {
        for _ in 0..100 {
            let work = start();
            self.harness.frame();
            if work.is_empty() {
                return;
            }
            for work in work {
                release(&work);
            }
            self.harness.frame();
        }
        panic!("the image never comes to rest");
    }

    fn view(&self, side: u32) -> DisplayView {
        let view = self.image.view();
        view.set_drawn_size(side, side);
        view
    }

    fn state(&self) -> std::cell::Ref<'_, State> {
        self.image.0.as_ref().expect("an app").state.borrow()
    }

    fn running(&self) -> usize {
        self.state().running.len()
    }

    /// The one piece of work that waits.
    fn one(&self) -> Rc<Work> {
        let mut work = start();
        assert_eq!(work.len(), 1, "one piece of work waits");
        work.remove(0)
    }

    fn finish(&mut self, work: &Work) {
        release(work);
        self.harness.frame();
    }
}

fn png(width: u32, height: u32, shade: u8) -> Vec<u8> {
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|at| {
            let (x, y) = ((at % width) as u8, (at / width) as u8);
            [x.wrapping_mul(7), y.wrapping_mul(5), shade, 255 - x % 200]
        })
        .collect();
    let mut bytes = Vec::new();
    let mut encoder = ::png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(::png::ColorType::Rgba);
    let mut writer = encoder.write_header().expect("a PNG header");
    writer.write_image_data(&pixels).expect("PNG pixels");
    writer.finish().expect("a PNG");
    bytes
}

fn width(view: &DisplayView) -> Option<u32> {
    view.image().map(|image| image.width())
}

/// Scales premultiplied pixels by the area that each target pixel covers.
fn scaled(image: &Image, (width, height): (u32, u32)) -> Vec<u8> {
    let (from_width, from_height) = (image.width(), image.height());
    let overlap = |target: u32, targets: u32, source: u32, sources: u32| {
        let (left, right) = (target * sources, (target + 1) * sources);
        right
            .min((source + 1) * targets)
            .saturating_sub(left.max(source * targets))
    };
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            for channel in 0..4 {
                let mut sum = 0_u64;
                for sy in 0..from_height {
                    let down = u64::from(overlap(y, height, sy, from_height));
                    for sx in (0..from_width).filter(|_| down != 0) {
                        let across = u64::from(overlap(x, width, sx, from_width));
                        let at = ((sy * from_width + sx) * 4 + channel) as usize;
                        sum += down * across * u64::from(image.pixels()[at]);
                    }
                }
                let area = u64::from(from_width) * u64::from(from_height);
                out.push(((sum + area / 2) / area) as u8);
            }
        }
    }
    out
}

#[cfg(feature = "gif")]
fn striped_gif() -> Vec<u8> {
    let mut bytes = Vec::new();
    let palette = [200, 40, 0, 0, 90, 255];
    let mut encoder = ::gif::Encoder::new(&mut bytes, 9, 7, &palette).expect("a GIF");
    let buffer: Vec<u8> = (0..63).map(|at| u8::from(at % 5 < 2)).collect();
    encoder
        .write_frame(&::gif::Frame {
            width: 9,
            height: 7,
            buffer: buffer.into(),
            ..Default::default()
        })
        .expect("a GIF frame");
    drop(encoder);
    bytes
}

#[cfg(feature = "ico")]
fn icon() -> Vec<u8> {
    let image = png(20, 20, 3);
    let mut bytes = vec![0, 0, 1, 0, 1, 0, 20, 20, 0, 0, 1, 0, 32, 0];
    bytes.extend((image.len() as u32).to_le_bytes());
    bytes.extend(22_u32.to_le_bytes());
    bytes.extend(image);
    bytes
}

#[test]
fn every_format_decodes_to_the_scaled_pixels_of_its_exact_decode() {
    let formats: [Option<(&str, Vec<u8>)>; 6] = [
        Some(("png", png(37, 22, 90))),
        #[cfg(feature = "jpeg")]
        Some(("jpeg", include_bytes!("../tests/fixtures/blue.jpg").into())),
        #[cfg(not(feature = "jpeg"))]
        None,
        #[cfg(feature = "webp")]
        Some((
            "lossy webp",
            include_bytes!("../tests/fixtures/lossy.webp").into(),
        )),
        #[cfg(not(feature = "webp"))]
        None,
        #[cfg(feature = "webp")]
        Some((
            "lossless webp",
            include_bytes!("../tests/fixtures/lossless.webp").into(),
        )),
        #[cfg(not(feature = "webp"))]
        None,
        #[cfg(feature = "gif")]
        Some(("gif", striped_gif())),
        #[cfg(not(feature = "gif"))]
        None,
        #[cfg(feature = "ico")]
        Some(("ico", icon())),
        #[cfg(not(feature = "ico"))]
        None,
    ];
    for (name, bytes) in formats.into_iter().flatten() {
        let exact = decode::decode(&bytes).expect("an exact decode").first;
        let size = (exact.width(), exact.height());
        let mut stage = Stage::new(|| load_image_bytes_display(bytes));
        assert_eq!(stage.image.natural_size(), Some(size), "{name}");
        let view = stage.image.view();
        for step in [0, 1, 2, 5] {
            let raster = decode::Raster::new(size.0, size.1)
                .expect("a size")
                .step(step);
            let sides = raster.sides();
            view.set_drawn_size(sides.0, sides.1);
            stage.settle();
            let shown = view.image().expect("the pixels are ready");
            assert_eq!((shown.width(), shown.height()), sides, "{name} at {step}");
            assert_eq!(shown.pixels(), scaled(&exact, sides), "{name} at {step}");
            assert_eq!(view.natural_size(), Some(size), "{name}");
        }
    }
}

#[test]
fn the_chosen_step_covers_the_drawn_size_and_never_enlarges() {
    let raster = decode::Raster::new(400, 200).expect("a size");
    for (drawn, expected) in [
        ((400, 200), (400, 200)),
        ((900, 900), (400, 200)),
        ((284, 10), (400, 200)),
        ((283, 141), (283, 141)),
        ((200, 100), (200, 100)),
        ((10, 100), (200, 100)),
        ((99, 49), (100, 50)),
        ((1, 1), (1, 1)),
    ] {
        let step = raster.step_for(drawn.0, drawn.1);
        assert_eq!(raster.step(step).sides(), expected, "drawn at {drawn:?}");
    }
}

#[test]
fn a_size_passed_on_the_way_is_never_decoded() {
    let mut stage = Stage::new(|| load_image_bytes_display(png(64, 64, 1)));
    let view = stage.view(8);
    let first = stage.one();
    view.set_drawn_size(32, 32);
    view.set_drawn_size(64, 64);
    stage.harness.frame();
    assert_eq!(stage.running(), 1);
    assert!(start().is_empty(), "the running decode holds the place");
    stage.finish(&first);
    assert_eq!(view.image(), None, "the first size is not shown");
    let last = stage.one();
    assert_eq!(stage.state().running[0].pair.1, 0);
    stage.finish(&last);
    assert_eq!(width(&view), Some(64));
    stage.settle();
    assert_eq!(width(&view), Some(64));
}

#[test]
fn a_size_that_comes_back_uses_the_decode_that_runs() {
    let mut stage = Stage::new(|| load_image_bytes_display(png(64, 64, 1)));
    let view = stage.view(8);
    let first = stage.one();
    view.set_drawn_size(64, 64);
    view.set_drawn_size(8, 8);
    stage.finish(&first);
    assert_eq!(width(&view), Some(8));
    assert!(start().is_empty(), "no second decode");
}

#[test]
fn a_decode_that_has_not_started_makes_room_at_once() {
    let stage = Stage::new(|| load_image_bytes_display(png(64, 64, 1)));
    let view = stage.view(8);
    view.set_drawn_size(64, 64);
    assert_eq!(stage.running(), 1);
    assert_eq!(stage.state().running[0].pair.1, 0);
    assert_eq!(start().len(), 1, "the first decode was taken back");
}

#[test]
fn a_dropped_view_gets_nothing_and_holds_the_place_of_its_decode() {
    let mut stage = Stage::new(|| load_image_bytes_display(png(64, 64, 1)));
    let view = stage.view(8);
    let first = stage.one();
    drop(view);
    assert_eq!(stage.running(), 1);
    let view = stage.view(64);
    assert!(start().is_empty(), "never more decodes than views");
    stage.finish(&first);
    assert_eq!(stage.image.state(), LoadState::Loading);
    stage.settle();
    assert_eq!(width(&view), Some(64));
    drop(view);
    assert_eq!(stage.running(), 0);
}

#[test]
fn two_views_settle_at_their_own_sizes_with_one_decode_each() {
    let mut stage = Stage::new(|| load_image_bytes_display(png(64, 64, 1)));
    let (small, large) = (stage.view(8), stage.view(64));
    let also_small = stage.view(8);
    let work = start();
    assert_eq!(work.len(), 2, "views of one size share a decode");
    drop(large);
    assert_eq!(stage.running(), 2, "a decode that runs cannot be stopped");
    for work in work {
        stage.finish(&work);
    }
    assert_eq!((width(&small), width(&also_small)), (Some(8), Some(8)));
    assert!(start().is_empty());
}

#[test]
fn a_grown_view_keeps_its_pixels_until_the_larger_ones_come() {
    let mut stage = Stage::new(|| load_image_bytes_display(png(64, 64, 1)));
    let view = stage.view(8);
    stage.settle();
    view.set_drawn_size(64, 64);
    assert_eq!(width(&view), Some(8));
    assert_eq!(view.natural_size(), Some((64, 64)));
    stage.settle();
    assert_eq!(width(&view), Some(64));
    view.set_drawn_size(8, 8);
    assert_eq!(width(&view), Some(8), "the cache still has it");
    assert!(start().is_empty());
}

#[test]
fn a_view_that_shrinks_frees_its_larger_pixels_when_the_cache_is_full() {
    let mut stage = Stage::new(|| {
        set_cache_capacity(0);
        load_image_bytes_display(png(64, 64, 1))
    });
    let view = stage.view(64);
    stage.settle();
    view.set_drawn_size(8, 8);
    stage.settle();
    assert_eq!(width(&view), Some(8));
    view.set_drawn_size(64, 64);
    assert_eq!(start().len(), 1, "the large pixels were let go");
}

#[test]
fn exact_and_display_loads_share_no_pixels() {
    let bytes = png(16, 16, 1);
    let mut stage = Stage::new(|| load_image_bytes_display(bytes.clone()));
    let view = stage.view(16);
    stage.settle();
    let shown = view.image().expect("the pixels are ready");
    let exact = in_app(&mut stage.harness, || crate::load_image_bytes(bytes));
    assert_eq!(exact.state(), LoadState::Loading);
    assert_eq!((shown.width(), shown.height()), (16, 16));
}

#[test]
fn a_broken_image_fails_without_a_decode_for_each_size() {
    let mut bytes = png(16, 16, 1);
    bytes.truncate(60);
    let mut stage = Stage::new(|| load_image_bytes_display(bytes));
    let view = stage.view(16);
    stage.settle();
    assert_eq!(stage.image.state(), LoadState::Failed(ImageError::Corrupt));
    view.set_drawn_size(16, 16);
    assert!(start().is_empty());

    let stage = Stage::new(|| load_image_bytes_display(b"no image".as_slice()));
    let unknown = LoadState::Failed(ImageError::UnsupportedFormat);
    assert_eq!(stage.image.state(), unknown);
    stage.view(16);
    assert!(start().is_empty());
}

#[test]
fn a_header_over_the_limits_fails_before_a_decode() {
    let mut bytes = png(1, 1, 1);
    bytes[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
    let crc = {
        let mut crc = !0_u32;
        for byte in &bytes[12..29] {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        !crc
    };
    bytes[29..33].copy_from_slice(&crc.to_be_bytes());
    let stage = Stage::new(|| load_image_bytes_display(bytes));
    assert_eq!(stage.image.state(), LoadState::Failed(ImageError::TooLarge));
}

#[test]
fn an_image_outside_an_app_reports_no_app() {
    let image = load_image_bytes_display(png(4, 4, 1));
    assert_eq!(image.state(), LoadState::Failed(ImageError::NoApp));
    assert_eq!(image.view().image(), None);
}

/// An animation of three plain frames, which are red, blue or green.
#[cfg(feature = "gif")]
fn blinking(colors: [u8; 3]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let palette = [255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0];
    let mut encoder = ::gif::Encoder::new(&mut bytes, 4, 4, &palette).expect("a GIF");
    for color in colors {
        encoder
            .write_frame(&::gif::Frame {
                width: 4,
                height: 4,
                delay: 10,
                buffer: vec![color; 16].into(),
                ..Default::default()
            })
            .expect("a GIF frame");
    }
    drop(encoder);
    bytes
}

#[cfg(feature = "gif")]
#[test]
fn an_animation_keeps_its_frame_and_the_rest_of_its_delay() {
    use std::time::Duration;

    let bytes = blinking([0, 1, 2]);
    let mut stage = Stage::new(|| load_image_bytes_display(bytes));
    let view = Rc::new(stage.view(2));
    let shown = Rc::clone(&view);
    stage
        .harness
        .app()
        .remount(|| smudge_widgets::image(move || shown.image()));
    stage.settle();
    let color = |view: &DisplayView| view.image().map(|image| image.pixels()[..3].to_vec());
    assert_eq!(color(&view), Some(vec![255, 0, 0]));
    stage.harness.advance(Duration::from_millis(100));
    assert_eq!(color(&view), Some(vec![0, 0, 255]), "the second frame");
    stage.harness.advance(Duration::from_millis(60));
    view.set_drawn_size(4, 4);
    stage.settle();
    assert_eq!(width(&view), Some(4));
    assert_eq!(
        color(&view),
        Some(vec![0, 0, 255]),
        "still the second frame"
    );
    stage.harness.advance(Duration::from_millis(30));
    assert_eq!(color(&view), Some(vec![0, 0, 255]));
    stage.harness.advance(Duration::from_millis(15));
    assert_eq!(color(&view), Some(vec![0, 255, 0]), "on time");
}

#[cfg(unix)]
mod files {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn replace(path: &Path, bytes: &[u8]) {
        TestImageFile::new(bytes).rename_to(path);
    }

    fn open(path: &Path) -> Stage {
        Stage::new(|| load_image_display(path))
    }

    fn assert_coherent(view: &DisplayView) {
        if let Some(image) = view.image() {
            assert_eq!(Some(image.natural_size()), view.natural_size());
        }
    }

    #[test]
    fn the_natural_size_comes_before_any_pixels() {
        let file = TestImageFile::new(&png(64, 32, 1));
        let mut stage = open(&file.0);
        assert_eq!(stage.image.natural_size(), None);
        let view = stage.view(8);
        assert_eq!(stage.running(), 0, "the step needs the size");
        let probe = stage.one();
        stage.finish(&probe);
        assert_eq!(view.natural_size(), Some((64, 32)));
        assert_eq!(view.image(), None);
        stage.settle();
        assert_eq!(width(&view), Some(16), "high enough for 8 pixels");
    }

    #[test]
    fn a_missing_file_fails_and_is_tried_again_for_a_new_size() {
        let file = TestImageFile::with_extension(&png(8, 8, 1), "late");
        let bytes = fs::read(&file.0).expect("the file");
        fs::remove_file(&file.0).expect("the file goes");
        let mut stage = open(&file.0);
        let view = stage.view(8);
        stage.settle();
        assert_eq!(stage.image.state(), LoadState::Failed(ImageError::NotFound));
        fs::write(&file.0, bytes).expect("the file comes");
        view.set_drawn_size(4, 4);
        stage.settle();
        assert_eq!(width(&view), Some(4));
        assert!(matches!(stage.image.state(), LoadState::Ready(_)));
    }

    #[test]
    fn a_file_replaced_during_a_decode_shows_only_its_new_content() {
        let file = TestImageFile::new(&png(64, 64, 1));
        let mut stage = open(&file.0);
        let view = stage.view(8);
        stage.settle();
        view.set_drawn_size(16, 16);
        let decode = stage.one();
        replace(&file.0, &png(32, 16, 2));
        view.set_drawn_size(30, 30);
        stage.finish(&decode);
        assert_eq!(width(&view), Some(8), "the old pixels stay");
        assert_eq!(view.natural_size(), Some((64, 64)));
        for _ in 0..10 {
            for work in start() {
                stage.finish(&work);
                assert_coherent(&view);
            }
        }
        assert_eq!(view.natural_size(), Some((32, 16)));
        assert_eq!(width(&view), Some(32));
        assert_eq!(stage.image.natural_size(), Some((32, 16)));
    }

    #[cfg(feature = "gif")]
    #[test]
    fn an_animation_that_replaces_another_starts_at_its_first_frame() {
        let file = TestImageFile::new(&blinking([0, 0, 0]));
        let mut stage = open(&file.0);
        let view = Rc::new(stage.view(2));
        let shown = Rc::clone(&view);
        stage
            .harness
            .app()
            .remount(|| smudge_widgets::image(move || shown.image()));
        stage.settle();
        stage.harness.advance(std::time::Duration::from_millis(110));
        replace(&file.0, &blinking([1, 2, 2]));
        view.set_drawn_size(4, 4);
        stage.settle();
        let image = view.image().expect("the new pixels");
        assert_eq!(image.pixels()[..3], [0, 0, 255]);
    }

    /// Holds a decode of the first content after its read, while the file is
    /// replaced and `meanwhile` runs.
    fn hold_a_read(stage: &mut Stage, held: &Work, meanwhile: impl FnOnce(&mut Stage)) {
        let content = stage.state().current.as_ref().expect("a content").content;
        let id = stage.state().running[0].id;
        let send = stage.image.0.as_ref().expect("an app").send.clone();
        held.run.take();
        meanwhile(stage);
        let old = decode::decode(&png(64, 64, 1)).expect("the old pixels");
        let done = Done::Decode(id, Some((content, Ok(Arc::new(old)))));
        assert!(send.send(done).is_ok());
        stage.harness.frame();
    }

    #[test]
    fn a_decode_of_the_old_content_holds_only_its_own_view() {
        let file = TestImageFile::new(&png(64, 64, 1));
        let mut stage = open(&file.0);
        let first = stage.view(8);
        stage.settle();
        first.set_drawn_size(32, 32);
        let held = stage.one();
        let other = RefCell::new(None);
        hold_a_read(&mut stage, &held, |stage| {
            replace(&file.0, &png(64, 64, 200));
            let second = stage.view(16);
            let work = stage.one();
            stage.finish(&work);
            assert_eq!(second.image(), None, "a decode adopts nothing");
            let probe = stage.one();
            stage.finish(&probe);
            for _ in 0..3 {
                for work in start() {
                    stage.finish(&work);
                }
            }
            let new = second.image().expect("the new pixels");
            assert!(new.pixels()[2] > 100);
            assert_eq!(width(&first), Some(8), "the first view waits");
            assert_eq!(stage.running(), 1);
            assert_eq!(stage.state().waiting.len(), 1);
            other.replace(Some(second));
        });
        assert_eq!(width(&first), Some(8), "the old decode is not shown");
        stage.settle();
        let shown = first.image().expect("the new pixels");
        assert_eq!((shown.width(), shown.pixels()[2] > 100), (32, true));
    }

    #[test]
    fn a_file_written_during_its_read_is_read_again() {
        let file = TestImageFile::new(&png(64, 64, 1));
        let mut stage = open(&file.0);
        let view = stage.view(8);
        let probe = stage.one();
        stage.finish(&probe);
        let decode = stage.one();
        let path = file.0.clone();
        let hook: Hook = Box::new(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            fs::write(path, png(16, 16, 2)).expect("the file changes");
        });
        BEFORE_LOOKUP.with(|before| before.replace(Some(hook)));
        stage.finish(&decode);
        assert_eq!(view.image(), None);
        stage.settle();
        assert_eq!(view.natural_size(), Some((16, 16)));
        assert_eq!(width(&view), Some(8));
    }

    #[test]
    fn a_file_replaced_after_its_read_is_found_through_its_path() {
        let file = TestImageFile::new(&png(64, 64, 1));
        let mut stage = open(&file.0);
        let view = stage.view(8);
        let probe = stage.one();
        stage.finish(&probe);
        let decode = stage.one();
        let path = file.0.clone();
        let hook: Hook = Box::new(move || replace(&path, &png(16, 16, 2)));
        BEFORE_LOOKUP.with(|before| before.replace(Some(hook)));
        stage.finish(&decode);
        assert_eq!(view.image(), None, "the old content is gone");
        stage.settle();
        assert_eq!(view.natural_size(), Some((16, 16)));
    }

    #[test]
    fn signs_of_a_change_during_a_header_read_ask_for_one_more() {
        let file = TestImageFile::new(&png(64, 64, 1));
        let mut stage = open(&file.0);
        let probe = stage.one();
        let shared = Rc::clone(stage.image.0.as_ref().expect("an app"));
        replace(&file.0, &png(16, 16, 2));
        shared.probe();
        shared.probe();
        assert!(start().is_empty(), "one header read at a time");
        stage.finish(&probe);
        let second = stage.one();
        stage.finish(&second);
        assert!(start().is_empty(), "and one more for both signs");
        assert_eq!(stage.image.natural_size(), Some((16, 16)));
    }

    #[test]
    fn a_header_read_that_comes_late_brings_nothing_back() {
        let file = TestImageFile::new(&png(64, 64, 1));
        let mut stage = open(&file.0);
        stage.settle();
        let (content, size, generation) = {
            let state = stage.state();
            let current = state.current.as_ref().expect("a content");
            (current.content, current.size, current.generation)
        };
        replace(&file.0, &png(16, 16, 2));
        stage.image.0.as_ref().expect("an app").probe();
        stage.settle();
        assert_eq!(stage.image.natural_size(), Some((16, 16)));
        let send = stage.image.0.as_ref().expect("an app").send.clone();
        let late = Done::Probe(generation, Ok(Some((content, size))));
        assert!(send.send(late).is_ok());
        stage.settle();
        assert_eq!(stage.image.natural_size(), Some((16, 16)));
    }

    #[test]
    fn weak_metadata_is_backed_by_the_content() {
        let padded = |shade| {
            let mut bytes = png(64, 64, shade);
            bytes.resize(40_000, 0);
            bytes
        };
        let first = padded(1);
        let file = TestImageFile::new(&first);
        let mut stage = open(&file.0);
        WEAK.set(true);
        let view = stage.view(8);
        stage.settle();
        let before = view.image().expect("the pixels are ready");
        let time = fs::metadata(&file.0).and_then(|data| data.modified());
        fs::write(&file.0, padded(220)).expect("the file changes");
        let written = fs::File::options().write(true).open(&file.0);
        written
            .and_then(|file| file.set_modified(time.expect("a time")))
            .expect("the time goes back");
        view.set_drawn_size(16, 16);
        stage.settle();
        let after = view.image().expect("the pixels are ready");
        assert_eq!(after.width(), 16);
        assert_ne!(before.pixels()[2], after.pixels()[2], "the new content");
        view.set_drawn_size(8, 8);
        stage.settle();
        let small = view.image().expect("the pixels are ready");
        assert_ne!(before.pixels()[2], small.pixels()[2], "not from the cache");
    }

    #[test]
    fn a_file_that_never_holds_still_fails_and_is_tried_again() {
        let file = TestImageFile::new(&png(64, 64, 1));
        let mut stage = open(&file.0);
        let view = stage.view(8);
        stage.settle();
        let mut reads = 0;
        view.set_drawn_size(16, 16);
        loop {
            let work = start();
            if work.is_empty() {
                break;
            }
            for work in work {
                reads += 1;
                assert!(reads < 50, "it reads on and on");
                let path = file.0.clone();
                let side = 32 + reads;
                let hook: Hook = Box::new(move || replace(&path, &png(side, side, 2)));
                BEFORE_LOOKUP.with(|before| before.replace(Some(hook)));
                stage.finish(&work);
            }
        }
        assert_eq!(reads, 1 + u32::from(ATTEMPTS));
        assert_eq!(
            stage.image.state(),
            LoadState::Failed(ImageError::Unreadable)
        );
        assert_eq!(width(&view), Some(8), "the last pixels stay");
        view.set_drawn_size(20, 20);
        stage.settle();
        assert!(matches!(stage.image.state(), LoadState::Ready(_)));
        assert_eq!(
            width(&view),
            view.natural_size().map(|size| {
                let raster = decode::Raster::new(size.0, size.1).expect("a size");
                raster.step(raster.step_for(20, 20)).sides().0
            })
        );
    }

    #[test]
    fn a_file_rewritten_between_its_reads_fails_in_the_end() {
        let file = TestImageFile::new(&png(64, 64, 1));
        let mut stage = open(&file.0);
        let view = stage.view(8);
        let mut reads = 0;
        loop {
            let work = start();
            if work.is_empty() {
                break;
            }
            for work in work {
                reads += 1;
                assert!(reads < 50, "it reads on and on");
                stage.finish(&work);
                replace(&file.0, &png(64 + reads, 64, 2));
            }
        }
        assert_eq!(view.image(), None);
        assert_eq!(
            stage.image.state(),
            LoadState::Failed(ImageError::Unreadable)
        );
    }
}
