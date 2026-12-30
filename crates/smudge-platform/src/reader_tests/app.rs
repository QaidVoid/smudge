//! The app that a test reads: a view without a window, which hands its tree over as the
//! run loop of a window does.

use std::io::BufRead;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use smudge_core::element::Element;
use smudge_core::geometry::Size;
use smudge_core::input::Key;
use smudge_core::reactive::RwSignal;
use smudge_core::theme::ColorScheme;
use smudge_core::widget::Panel;
use smudge_test::Harness;
use smudge_text::TextSystem;

use crate::a11y_delivery::{A11yDelivery, ReaderEvent, ReaderLink};
use crate::backend::{PlatformEvent, Waker};
use crate::reader::Reader;

#[path = "../../../smudge/examples/editor/view.rs"]
mod editor_view;
#[path = "../../../smudge/examples/form/view.rs"]
#[expect(dead_code, reason = "no window shows the form here")]
mod form_view;
#[expect(
    unexpected_cfgs,
    reason = "the features belong to the crate of the example"
)]
#[path = "../../../smudge/examples/gallery/view.rs"]
mod gallery_view;
#[path = "../../../smudge/examples/lists/view.rs"]
mod lists_view;

/// The variable that names the adapter of the windows.
pub(super) const ADAPTER: &str = "SMUDGE_TEST_ADAPTER";

/// What the app waits for.
enum News {
    Reader(Arc<AtomicUsize>, usize, ReaderEvent),
    Line(String),
    End,
}

/// What a window tells the desktop with.
enum Adapter {
    Own(Reader),
    /// The one that every answer is held against.
    Known(accesskit_unix::Adapter),
}

impl Adapter {
    fn new(waker: &Waker) -> (Adapter, Arc<AtomicUsize>) {
        if std::env::var(ADAPTER).is_ok_and(|name| name == "known") {
            let (link, readers) = ReaderLink::new(waker);
            let mut adapter = accesskit_unix::Adapter::new(link.clone(), link.clone(), link);
            adapter.update_window_focus_state(true);
            (Adapter::Known(adapter), readers)
        } else {
            let (reader, readers) = Reader::new(waker, true);
            (Adapter::Own(reader), readers)
        }
    }

    fn tell(&mut self, update: impl FnOnce() -> TreeUpdate) {
        match self {
            Adapter::Own(reader) => reader.tell(update),
            Adapter::Known(adapter) => adapter.update_if_active(update),
        }
    }

    fn tell_focus(&mut self, focused: bool) {
        match self {
            Adapter::Own(reader) => reader.tell_focus(focused),
            Adapter::Known(adapter) => adapter.update_window_focus_state(focused),
        }
    }
}

/// A list of its own making, longer than any that a view lays out.
struct Rows {
    count: u64,
    reader: Adapter,
}

impl Rows {
    const LIST: NodeId = NodeId(1);

    fn new(waker: &Waker) -> Rows {
        let (reader, _) = Adapter::new(waker);
        Rows {
            count: 20_000,
            reader,
        }
    }

    /// Hands over a tree whose focus is nowhere, which the crate of the trees refuses with
    /// a panic.
    fn show_wrong(&mut self) {
        self.reader.tell(|| TreeUpdate {
            nodes: Vec::new(),
            tree: None,
            tree_id: TreeId::ROOT,
            focus: NodeId(u64::MAX),
        });
    }

    /// Hands the whole list over.
    fn show(&mut self) {
        let count = self.count;
        self.reader.tell(|| {
            let rows: Vec<_> = (0..count).map(|row| NodeId(row + 2)).collect();
            let mut window = Node::new(Role::Window);
            window.set_children([Rows::LIST]);
            let mut list = Node::new(Role::List);
            list.set_children(rows.clone());
            let mut nodes = vec![(NodeId(0), window), (Rows::LIST, list)];
            nodes.extend(rows.into_iter().map(|id| {
                let mut row = Node::new(Role::ListItem);
                row.set_label(format!("Row {}", id.0 - 2));
                (id, row)
            }));
            TreeUpdate {
                nodes,
                tree: Some(TreeInfo::new(NodeId(0))),
                tree_id: TreeId::ROOT,
                focus: NodeId(0),
            }
        });
    }
}

/// One window, with everything of a window but the surface.
struct Shown {
    harness: Harness,
    size: (u32, u32),
    projection: smudge_a11y::Projection,
    delivery: A11yDelivery,
    readers: Arc<AtomicUsize>,
    reader: Adapter,
}

impl Shown {
    fn new(name: &str, waker: &Waker) -> Shown {
        let (title, size, view): (_, _, fn() -> Element<Panel>) = match name {
            "form" => ("Smudge form", form_view::WINDOW_SIZE, || {
                form_view::form(RwSignal::new(String::new()), RwSignal::new(String::new()))
            }),
            "editor" => ("Editor", Size::new(900.0, 600.0), editor_view::editor),
            "gallery" => ("Smudge gallery", Size::new(900.0, 1000.0), || {
                gallery_view::gallery_page(&gallery_view::Gallery::new(), None)
            }),
            "lists" => ("Smudge lists", Size::new(420.0, 560.0), lists_view::lists),
            _ => panic!("no app {name}"),
        };
        let mut harness = Harness::new(size.width, size.height, 1.0, view);
        harness.app().set_color_scheme(Some(ColorScheme::Dark));
        let (reader, readers) = Adapter::new(waker);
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
            ("burst", count) => {
                for number in 0..count.parse().unwrap_or(0) {
                    self.harness
                        .type_text(if number % 2 == 0 { "a" } else { "\u{e9} " });
                    self.show();
                }
            }
            ("sleep", ms) => {
                std::thread::sleep(Duration::from_millis(ms.parse().unwrap_or(0)));
            }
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
    let mut rows = (name == "rows").then(|| Rows::new(&waker));
    let mut windows = Vec::new();
    if rows.is_none() {
        windows.push(Shown::new(name, &waker));
    }
    while let Ok(news) = news.recv() {
        match news {
            News::Reader(readers, generation, event) => {
                let mut windows = windows.iter_mut();
                if let Some(rows) = &mut rows {
                    if matches!(event, ReaderEvent::InitialTreeRequested) {
                        rows.show();
                    }
                } else if let Some(shown) = windows.find(|one| Arc::ptr_eq(&one.readers, &readers))
                {
                    shown.hear(generation, event);
                }
            }
            News::Line(line) => match line.split_once(' ').unwrap_or((&line, "")) {
                ("answer", _) => println!("answer"),
                ("open", name) => windows.push(Shown::new(name, &waker)),
                ("poison", _) => crate::bus::reader::poison(),
                ("close", _) => drop(windows.pop()),
                ("rows", count) => {
                    if let Some(rows) = &mut rows {
                        rows.count = count.parse().unwrap_or(0);
                        rows.show();
                    }
                }
                ("wrong", _) => {
                    if let Some(rows) = &mut rows {
                        rows.show_wrong();
                    }
                }
                _ => {
                    if let Some(first) = windows.first_mut() {
                        first.follow(&line);
                    }
                }
            },
            News::End => return,
        }
    }
}
