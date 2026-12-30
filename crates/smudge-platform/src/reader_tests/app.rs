//! The app that a test reads: a view without a window, which hands its tree over as the
//! run loop of a window does.

use std::io::BufRead;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Sender, channel};

use smudge_core::element::Element;
use smudge_core::geometry::Size;
use smudge_core::input::Key;
use smudge_core::reactive::RwSignal;
use smudge_core::theme::ColorScheme;
use smudge_core::widget::Panel;
use smudge_test::Harness;
use smudge_text::TextSystem;

use crate::a11y_delivery::{A11yDelivery, ReaderEvent};
use crate::backend::{PlatformEvent, Waker};
use crate::reader::Reader;

#[path = "../../../smudge/examples/editor/view.rs"]
mod editor_view;
#[path = "../../../smudge/examples/form/view.rs"]
#[expect(dead_code, reason = "no window shows the form here")]
mod form_view;
#[path = "../../../smudge/examples/lists/view.rs"]
mod lists_view;

/// What the app waits for.
enum News {
    Reader(Arc<AtomicUsize>, usize, ReaderEvent),
    Line(String),
    End,
}

/// One window, with everything of a window but the surface.
struct Shown {
    harness: Harness,
    size: (u32, u32),
    projection: smudge_a11y::Projection,
    delivery: A11yDelivery,
    readers: Arc<AtomicUsize>,
    reader: Reader,
}

impl Shown {
    fn new(name: &str, waker: &Waker) -> Shown {
        let (title, size, view): (_, _, fn() -> Element<Panel>) = match name {
            "form" => ("Smudge form", form_view::WINDOW_SIZE, || {
                form_view::form(RwSignal::new(String::new()), RwSignal::new(String::new()))
            }),
            "editor" => ("Editor", Size::new(900.0, 600.0), editor_view::editor),
            "lists" => ("Smudge lists", Size::new(420.0, 560.0), lists_view::lists),
            _ => panic!("no app {name}"),
        };
        let mut harness = Harness::new(size.width, size.height, 1.0, view);
        harness.app().set_color_scheme(Some(ColorScheme::Dark));
        let (reader, readers) = Reader::new(waker, true);
        let mut shown = Shown {
            harness,
            size: (size.width as u32, size.height as u32),
            projection: smudge_a11y::Projection::new(title),
            delivery: A11yDelivery::default(),
            readers,
            reader,
        };
        shown.show();
        shown
    }

    /// Runs the frames that are due and hands over what changed.
    fn show(&mut self) {
        self.harness.settle();
        if !self.delivery.is_active() {
            return;
        }
        let app = self.harness.app();
        let update = self
            .delivery
            .update(&mut self.projection, app, self.size, 1.0, false);
        if let Some(update) = update {
            self.reader.tell(|| {
                self.delivery.accept(
                    &self.readers,
                    update,
                    &mut self.projection,
                    app,
                    (self.size, 1.0),
                    false,
                )
            });
        }
    }

    fn hear(&mut self, generation: usize, event: ReaderEvent) {
        let app = self.harness.app();
        self.delivery
            .event(app, &self.projection, &self.readers, generation, event);
        self.show();
    }

    fn follow(&mut self, line: &str) {
        match line.split_once(' ').unwrap_or((line, "")) {
            ("focus", on) => self.reader.tell_focus(on == "on"),
            ("tab", _) => self.harness.press_key(Key::Tab),
            ("type", text) => self.harness.type_text(text),
            _ => panic!("nobody knows how to {line}"),
        }
        self.show();
    }
}

/// Shows the app `name` until the input ends.
pub(super) fn run(name: &str) {
    TextSystem::bundled_only().install();
    let (tell, news) = channel();
    let post: Sender<News> = tell.clone();
    let waker = Waker::new(move |event| {
        if let PlatformEvent::A11y(readers, generation, event) = event {
            let _ = post.send(News::Reader(readers, generation, event));
        }
    });
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = tell.send(News::Line(line));
        }
        let _ = tell.send(News::End);
    });
    let mut windows = [Shown::new(name, &waker)];
    while let Ok(news) = news.recv() {
        match news {
            News::Reader(readers, generation, event) => {
                let mut windows = windows.iter_mut();
                if let Some(shown) = windows.find(|one| Arc::ptr_eq(&one.readers, &readers)) {
                    shown.hear(generation, event);
                }
            }
            News::Line(line) if line == "answer" => println!("answer"),
            News::Line(line) => {
                if let Some(first) = windows.first_mut() {
                    first.follow(&line);
                }
            }
            News::End => return,
        }
    }
}
