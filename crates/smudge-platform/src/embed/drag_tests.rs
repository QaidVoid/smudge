//! Tests for drags that a host program runs.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use smudge_core::drag::{DragAction, DragActions, DragPayload};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers, PointerButton};
use smudge_core::style::{pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{Capability, SurfaceId, WindowAttributes};

use super::{HostDrag, HostDragIcon};
use crate::embed::{Embedded, HostRequest, PixelFormat, PixelTarget, Presentation};

type Log = Rc<RefCell<Vec<String>>>;

const START: Point = Point { x: 5.0, y: 5.0 };
const AWAY: Point = Point { x: 25.0, y: 5.0 };

fn source(log: &Log) -> Element<Panel> {
    let [ended, did] = [(); 2].map(|()| Rc::clone(log));
    panel()
        .width(px(40.0))
        .height(px(20.0))
        .drag_source(|| 7_u32)
        .drag_preview(|| {
            panel()
                .width(px(12.0))
                .height(px(8.0))
                .background(Color::rgb(200, 30, 40))
        })
        .drag_out(|| DragPayload::Text("seven".into()), DragActions::MOVE)
        .on_drag_end(move |took| ended.borrow_mut().push(format!("end {took}")))
        .on_drag_action(move |action| did.borrow_mut().push(format!("{action:?}")))
}

fn target(log: &Log) -> Element<Panel> {
    let log = Rc::clone(log);
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .drop_style(|style| style.background(Color::rgb(0, 200, 0)))
        .drop_target(
            |_: &u32| true,
            move |number, _| log.borrow_mut().push(format!("got {number}")),
        )
}

struct Board {
    app: Embedded,
    source: SurfaceId,
    target: SurfaceId,
    log: Log,
}

impl Board {
    fn new(can: &[Capability]) -> Board {
        let log = Log::default();
        let can = can.iter().copied().chain([Capability::SeveralWindows]);
        let mut app = Embedded::new(Instant::now, can, WindowAttributes::new(), panel);
        let mut open = |view: Element<Panel>| {
            let view = move || ((), view);
            let (window, ()) = app
                .open_surface(WindowAttributes::new(), view)
                .expect("the host shows several surfaces");
            app.configure(window.id(), Size::new(40.0, 20.0), 2.0);
            window.id()
        };
        let (source, target) = (open(source(&log)), open(target(&log)));
        let mut board = Board {
            app,
            source,
            target,
            log,
        };
        board.draw(source);
        board.draw(target);
        board.app.take_requests();
        board
    }

    /// Draws a surface and returns its first pixel.
    fn draw(&mut self, surface: SurfaceId) -> [u8; 4] {
        let mut pixels = vec![0; 80 * 40 * 4];
        let mut target = PixelTarget {
            pixels: &mut pixels,
            width: 80,
            height: 40,
            stride: 320,
            format: PixelFormat::Argb8888,
            age: 0,
        };
        let frame = self.app.render_cpu(surface, &mut target);
        let token = frame.expect("the target fits").token;
        self.app.presented(token, Presentation::Shown);
        pixels.as_chunks().0[0]
    }

    fn pull(&mut self) {
        for event in [
            InputEvent::pointer_moved(START),
            InputEvent::pointer_down(START, PointerButton::Primary),
            InputEvent::pointer_moved(AWAY),
        ] {
            self.app.handle_event(self.source, event);
        }
    }

    /// Returns what the host hears of drags.
    fn drags(&mut self) -> Vec<(SurfaceId, Option<HostDrag>)> {
        let requests = self.app.take_requests().into_iter();
        let drags = requests.filter_map(|request| match request {
            HostRequest::Drag(surface, drag) => Some((surface, drag)),
            _ => None,
        });
        drags.collect()
    }

    fn icons(&mut self) -> Vec<HostDragIcon> {
        let requests = self.app.take_requests().into_iter();
        let icons = requests.filter_map(|request| match request {
            HostRequest::DragIcon(_, icon) => Some(icon),
            _ => None,
        });
        icons.collect()
    }

    fn escape(&mut self) {
        let event = KeyEvent {
            key: Key::Escape,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        };
        self.app.handle_event(self.source, InputEvent::Key(event));
    }
}

#[test]
fn the_host_gets_a_drag_with_its_picture_and_tells_what_became_of_it() {
    let mut board = Board::new(&[Capability::DragOut]);
    board.pull();
    let drags = board.drags();
    let [(surface, Some(drag))] = &drags[..] else {
        panic!("one drag begins, not {drags:?}");
    };
    assert_eq!(*surface, board.source);
    assert_eq!(drag.payload, DragPayload::Text("seven".into()));
    assert_eq!(drag.actions, DragActions::MOVE);
    #[cfg(unix)]
    assert!(
        drag.types()
            .iter()
            .any(|(name, bytes)| name == "text/plain" && **bytes == *b"seven")
    );

    board.draw(board.source);
    let icons = board.icons();
    assert_eq!(icons.len(), 1);
    let icon = &icons[0];
    assert_eq!((icon.width, icon.height, icon.scale), (24, 16, 2));
    assert_eq!(icon.pixels.len(), 24 * 16 * 4);
    assert_eq!(icon.pixels[..4], [40, 30, 200, 255]);

    board.app.end_drag(Some(DragAction::Move));
    assert_eq!(board.log.take(), ["Move", "end true"]);
    board.pull();
    assert_eq!(board.drags().len(), 1, "another one begins");
    board.app.end_drag(None);
    assert_eq!(board.log.take(), ["end false"]);
}

#[test]
fn a_drag_that_the_host_drops_on_a_surface_of_the_app_reaches_its_target() {
    let mut board = Board::new(&[Capability::DragOut]);
    board.pull();
    let plain = board.draw(board.target);
    board.app.drag_over(Some((board.target, START)));
    assert_eq!(board.draw(board.target), [0, 200, 0, 255]);
    board.app.drag_over(None);
    assert_eq!(board.draw(board.target), plain);
    assert_eq!(board.log.take(), [""; 0]);
    board.app.drop_drag(board.target, START);
    assert_eq!(board.log.take(), ["got 7", "end true"]);
    board.app.drop_drag(board.target, START);
    assert_eq!(board.log.take(), [""; 0], "it was over");
}

#[test]
fn escape_takes_a_drag_back_from_the_host() {
    let mut board = Board::new(&[Capability::DragOut]);
    board.pull();
    board.drags();
    board.escape();
    assert_eq!(board.drags(), [(board.source, None)]);
    assert_eq!(board.log.take(), ["end false"]);

    board.pull();
    board.escape();
    assert_eq!(board.drags(), [], "the host never heard of it");
}

#[test]
fn a_host_that_runs_no_drags_hears_of_none() {
    let mut board = Board::new(&[]);
    board.pull();
    assert_eq!(board.drags(), []);
    let up = InputEvent::pointer_up(AWAY, PointerButton::Primary);
    board.app.handle_event(board.source, up);
    assert_eq!(board.log.take(), ["end false"]);
}
