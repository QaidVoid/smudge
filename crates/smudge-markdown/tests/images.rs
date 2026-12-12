//! Headless tests for resolved Markdown images.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use smudge_core::geometry::Size;
use smudge_core::input::Key;
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{pct, px};
use smudge_image::{ImageSource, LoadState, load_image_bytes};
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge_test::Harness;
use smudge_text::TextSystem;

const WIDE: &[u8] = include_bytes!("fixtures/wide.png");
const BLUE: [u8; 4] = [23, 63, 199, 255];

fn view(
    source: &MarkdownSource,
    options: MarkdownOptions,
    width: f32,
    scale: f32,
) -> (Harness, Receiver<()>) {
    TextSystem::bundled_only().install();
    let shown = source.clone();
    let mut harness = Harness::new(width, 100.0, scale, || {
        markdown(&shown, options)
            .width(pct(100.0))
            .height(px(100.0))
    });
    let (wake, ready) = mpsc::channel();
    harness.app().set_remote_waker(move || {
        let _ = wake.send(());
    });
    harness.frame();
    (harness, ready)
}

fn wait_for_result(
    harness: &mut Harness,
    ready: &Receiver<()>,
    record: &RefCell<Option<ImageSource>>,
) {
    harness.settle();
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(source) = record.borrow().as_ref()
            && source.state() != LoadState::Loading
        {
            return;
        }
        ready
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .expect("the resolver loaded an image");
        harness.frame();
    }
}

fn named_image(harness: &mut Harness, alt: &str) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Image && node.label.as_deref() == Some(alt))
        .expect("the standalone image projects as a named image")
}

fn load_into(record: &RefCell<Option<ImageSource>>, bytes: &[u8]) -> ImageSource {
    let source = load_image_bytes(bytes);
    *record.borrow_mut() = Some(source.clone());
    source
}

#[test]
fn a_ready_image_replaces_its_description_at_natural_size() {
    let doc = MarkdownSource::new();
    doc.push("![A **wide** chart](chart.png)\n");
    let storage = Rc::new(RefCell::new(None));
    let record = Rc::clone(&storage);
    let (mut h, wake) = view(
        &doc,
        MarkdownOptions::default().images(move |destination| {
            assert_eq!(destination, "chart.png");
            load_into(&record, WIDE)
        }),
        140.0,
        1.0,
    );
    wait_for_result(&mut h, &wake, &storage);
    let picture = named_image(&mut h, "A wide chart");
    let rect = picture.bounds;
    assert_eq!((rect.width(), rect.height()), (80.0, 40.0));
    assert_eq!(h.pixel(rect.x0 as u32 + 2, rect.y0 as u32 + 2), Some(BLUE));
    assert_ne!(h.pixel(rect.x1 as u32 + 1, rect.y0 as u32 + 2), Some(BLUE));
    assert!(!h.layout_dump().contains("RichText ["));
}

#[test]
fn a_picture_in_a_list_scales_proportionally_to_its_column() {
    let doc = MarkdownSource::new();
    doc.push("- ![Chart](chart.png)\n");
    let storage = Rc::new(RefCell::new(None));
    let record = Rc::clone(&storage);
    let (mut h, wake) = view(
        &doc,
        MarkdownOptions::default().images(move |_| load_into(&record, WIDE)),
        72.0,
        1.0,
    );
    wait_for_result(&mut h, &wake, &storage);
    let rect = named_image(&mut h, "Chart").bounds;
    assert!(rect.x0 > 0.0 && rect.x1 <= 72.0, "{rect:?}");
    assert!(
        rect.width() < 80.0 && (rect.height() * 2.0 - rect.width()).abs() <= 1.0,
        "{rect:?}"
    );

    h.app().set_viewport(
        Size {
            width: 180.0,
            height: 100.0,
        },
        2.0,
    );
    h.frame();
    let rect = named_image(&mut h, "Chart").bounds;
    assert_eq!((rect.width(), rect.height()), (40.0, 20.0));
}

#[test]
fn failed_standalone_image_keeps_its_description() {
    let doc = MarkdownSource::new();
    doc.push("![Alt text](failed.png)");
    let storage = Rc::new(RefCell::new(None));
    let record = Rc::clone(&storage);
    let (mut h, wake) = view(
        &doc,
        MarkdownOptions::default().images(move |_| load_into(&record, b"unsupported")),
        120.0,
        1.0,
    );
    wait_for_result(&mut h, &wake, &storage);
    assert!(matches!(
        storage.borrow().as_ref().unwrap().state(),
        LoadState::Failed(_)
    ));
    assert!(
        h.app()
            .semantics_nodes()
            .iter()
            .any(|node| node.value.as_deref() == Some("Alt text"))
    );
    assert!(
        h.app()
            .semantics_nodes()
            .iter()
            .all(|node| node.role != Role::Image)
    );
}

fn paragraph(harness: &mut Harness, starts: &str) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| {
            node.value
                .as_deref()
                .is_some_and(|value| value.starts_with(starts))
        })
        .expect("the paragraph projects its text")
}

#[test]
fn an_inline_image_sizes_its_span_to_the_image_once_it_loads() {
    let doc = MarkdownSource::new();
    doc.push("See ![a chart](chart.png) here");
    let storage = Rc::new(RefCell::new(None));
    let record = Rc::clone(&storage);
    let calls = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let (mut h, wake) = view(
        &doc,
        MarkdownOptions::default().images(move |destination| {
            assert_eq!(destination, "chart.png");
            counted.set(counted.get() + 1);
            load_into(&record, WIDE)
        }),
        300.0,
        1.0,
    );
    for _ in 0..8 {
        if storage.borrow().is_some() {
            break;
        }
        h.frame();
    }
    if storage
        .borrow()
        .as_ref()
        .expect("the image resolved")
        .state()
        == LoadState::Loading
    {
        let loading = paragraph(&mut h, "See").bounds;
        assert!(loading.height() < 40.0, "{loading:?}");
    }
    wait_for_result(&mut h, &wake, &storage);
    let text = paragraph(&mut h, "See");
    assert_eq!(text.value.as_deref(), Some("See a chart here"));
    let rect = text.bounds;
    assert!(rect.height() >= 40.0, "{rect:?}");
    let blue = (rect.x0 as u32..rect.x1 as u32)
        .filter(|x| h.pixel(*x, rect.y0 as u32 + 2) == Some(BLUE))
        .count();
    assert!((79..=80).contains(&blue), "{blue} blue columns");
    assert!(
        h.app()
            .semantics_nodes()
            .iter()
            .all(|node| node.role != Role::Image)
    );

    doc.push(" and more");
    h.settle();
    assert_eq!(
        paragraph(&mut h, "See").value.as_deref(),
        Some("See a chart here and more")
    );
    assert_eq!(
        calls.get(),
        1,
        "the image source survives the paragraph's update"
    );
    assert!(matches!(
        storage
            .borrow()
            .as_ref()
            .expect("the image resolved")
            .state(),
        LoadState::Ready(_)
    ));
    let rect = paragraph(&mut h, "See").bounds;
    assert!(rect.height() >= 40.0, "{rect:?}");
}

#[test]
fn images_in_headings_tables_and_links_resolve_inline() {
    let doc = MarkdownSource::new();
    doc.push(
        "# ![B](b)

| ![C](c) |
| --- |

[![D](d)](link) and text
",
    );
    let resolved = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&resolved);
    let (mut h, _) = view(
        &doc,
        MarkdownOptions::default().images(move |path| {
            record.borrow_mut().push(path.to_owned());
            load_image_bytes(WIDE)
        }),
        300.0,
        1.0,
    );
    h.settle();
    resolved.borrow_mut().sort();
    assert_eq!(&*resolved.borrow(), &["b", "c", "d"]);
}

#[test]
fn no_resolver_renders_the_same_as_the_plain_description() {
    let doc = MarkdownSource::new();
    doc.push("![Just the description](not-read.png)");
    let plain = MarkdownSource::new();
    plain.push("Just the description");
    let (mut h, _) = view(&doc, MarkdownOptions::default(), 160.0, 1.0);
    let (mut expected, _) = view(&plain, MarkdownOptions::default(), 160.0, 1.0);
    h.settle();
    expected.settle();
    assert_eq!(h.png(), expected.png());
}

#[test]
fn completing_a_streamed_picture_does_not_resolve_it_again() {
    let doc = MarkdownSource::new();
    doc.push("![Chart](chart.png)");
    let storage = Rc::new(RefCell::new(None));
    let record = Rc::clone(&storage);
    let calls = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let (mut h, wake) = view(
        &doc,
        MarkdownOptions::default().images(move |_| {
            counted.set(counted.get() + 1);
            load_into(&record, WIDE)
        }),
        180.0,
        1.0,
    );
    wait_for_result(&mut h, &wake, &storage);
    let _ = named_image(&mut h, "Chart");
    assert_eq!(calls.get(), 1);
    doc.push("\n\nNext paragraph.");
    doc.finish();
    h.settle();
    let _ = named_image(&mut h, "Chart");
    assert_eq!(calls.get(), 1);
}

#[test]
fn a_loading_picture_shows_its_description() {
    let doc = MarkdownSource::new();
    doc.push("![Waiting](chart.png)");
    let storage = Rc::new(RefCell::new(None));
    let record = Rc::clone(&storage);
    let (mut h, _) = view(
        &doc,
        MarkdownOptions::default().images(move |_| load_into(&record, WIDE)),
        160.0,
        1.0,
    );
    for _ in 0..8 {
        if storage.borrow().is_some() {
            break;
        }
        h.frame();
    }
    assert_eq!(
        storage
            .borrow()
            .as_ref()
            .expect("the picture mounted")
            .state(),
        LoadState::Loading
    );
    assert!(
        h.app()
            .semantics_nodes()
            .iter()
            .any(|node| node.value.as_deref() == Some("Waiting"))
    );
    assert!(
        h.app()
            .semantics_nodes()
            .iter()
            .all(|node| node.role != Role::Image)
    );
}

#[test]
fn extending_a_reference_destination_replaces_the_mounted_source() {
    let doc = MarkdownSource::new();
    doc.push("![Chart][chart]\n\n[chart]: /chart");
    let storage = Rc::new(RefCell::new(None));
    let record = Rc::clone(&storage);
    let destinations = Rc::new(RefCell::new(Vec::new()));
    let resolved = Rc::clone(&destinations);
    let (mut h, wake) = view(
        &doc,
        MarkdownOptions::default().images(move |path| {
            resolved.borrow_mut().push(path.to_owned());
            load_into(&record, WIDE)
        }),
        160.0,
        1.0,
    );
    wait_for_result(&mut h, &wake, &storage);
    assert_eq!(&*destinations.borrow(), &["/chart"]);
    let old = storage.borrow().as_ref().expect("old source").clone();
    doc.push(".png\n");
    h.settle();
    assert_eq!(&*destinations.borrow(), &["/chart", "/chart.png"]);
    assert_eq!(
        old.state(),
        LoadState::Failed(smudge_image::ImageError::NoApp)
    );
    wait_for_result(&mut h, &wake, &storage);
    let _ = named_image(&mut h, "Chart");
}

#[test]
fn scrolling_away_and_back_resolves_a_remounted_image() {
    use smudge_core::geometry::Point;
    use smudge_core::input::InputEvent;

    let doc = MarkdownSource::new();
    doc.push("![Chart](chart.png)\n\n");
    doc.push(&"Offscreen paragraph.\n\n".repeat(40));
    let storage = Rc::new(RefCell::new(None));
    let record = Rc::clone(&storage);
    let count = Rc::new(Cell::new(0));
    let called = Rc::clone(&count);
    let (mut h, wake) = view(
        &doc,
        MarkdownOptions::default().images(move |_| {
            called.set(called.get() + 1);
            load_into(&record, WIDE)
        }),
        160.0,
        1.0,
    );
    wait_for_result(&mut h, &wake, &storage);
    assert_eq!(count.get(), 1);
    let old = storage.borrow().as_ref().expect("previous source").clone();
    h.move_to(Point { x: 30.0, y: 40.0 });
    h.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 900.0 },
    });
    h.settle();
    assert_eq!(
        old.state(),
        LoadState::Failed(smudge_image::ImageError::NoApp)
    );
    assert!(
        h.app()
            .semantics_nodes()
            .iter()
            .all(|node| node.role != Role::Image)
    );
    h.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -3000.0 },
    });
    h.settle();
    assert_eq!(count.get(), 2);
    wait_for_result(&mut h, &wake, &storage);
    let _ = named_image(&mut h, "Chart");
}

#[test]
fn a_press_on_a_linked_inline_image_follows_the_link() {
    for (markdown_text, alt) in [
        ("Go [![chart](a.png)](one) now", "chart"),
        ("Go [![](a.png)](one) now", ""),
    ] {
        let doc = MarkdownSource::new();
        doc.push(markdown_text);
        let storage = Rc::new(RefCell::new(None));
        let record = Rc::clone(&storage);
        let followed = Rc::new(RefCell::new(Vec::new()));
        let follow = Rc::clone(&followed);
        let (mut h, wake) = view(
            &doc,
            MarkdownOptions::default()
                .images(move |_| load_into(&record, WIDE))
                .on_link(move |destination| follow.borrow_mut().push(destination.to_owned())),
            300.0,
            1.0,
        );
        wait_for_result(&mut h, &wake, &storage);
        let rect = paragraph(&mut h, "Go").bounds;
        assert_eq!(
            paragraph(&mut h, "Go").value.as_deref(),
            Some(format!("Go {alt} now").as_str())
        );
        let y = rect.y0 as u32 + 10;
        let blue: Vec<u32> = (rect.x0 as u32..rect.x1 as u32)
            .filter(|x| h.pixel(*x, y) == Some(BLUE))
            .collect();
        assert!(blue.len() >= 79, "the image shows for {alt:?}: {blue:?}");
        let middle = smudge_core::geometry::Point {
            x: blue[blue.len() / 2] as f32,
            y: y as f32,
        };
        h.click(middle);
        h.settle();
        assert_eq!(
            &*followed.borrow(),
            &["one"],
            "a press on the image with description {alt:?} follows its link"
        );
        let owner = paragraph(&mut h, "Go").id;
        h.press_key(Key::Tab);
        h.settle();
        if h.app().focused_stop().is_none() {
            // The selection scope itself is an ordinary stop.
            h.press_key(Key::Tab);
            h.settle();
        }
        assert_eq!(
            h.app().focused_stop(),
            Some((owner, 0)),
            "an image link with alt {alt:?} takes Tab focus"
        );
        h.press_key(Key::Enter);
        assert_eq!(
            &*followed.borrow(),
            &["one", "one"],
            "Enter activates the image link"
        );
    }
}
