//! Tests for an app on a bare display, whose card and devices are in memory.

use smudge_core::geometry::{Color, PixelRect};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, Capability};
use smudge_widgets::column;

use super::fake::{Asked, FakeCard, Hand, monitor};
use super::input::About;
use super::nodes::Machine;
use super::*;

const LEFT: PixelRect = rect(0, 0, 40, 10);
const RIGHT: PixelRect = rect(0, 20, 40, 10);
const WHOLE: PixelRect = rect(0, 0, 80, 60);

const fn rect(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

/// An app of three bars, whose first and last have the colors of two signals.
#[derive(Clone)]
struct Bars {
    first: RwSignal<Color>,
    last: RwSignal<Color>,
}

impl Bars {
    fn new() -> Bars {
        Bars {
            first: RwSignal::new(Color::BLACK),
            last: RwSignal::new(Color::BLACK),
        }
    }

    fn view(self) -> smudge_core::element::Element<Panel> {
        let bar = || panel().width(px(40.0)).height(px(10.0));
        let (first, last) = (self.first, self.last);
        column()
            .child(bar().background(move || first.get().into()))
            .child(bar())
            .child(bar().background(move || last.get().into()))
    }
}

fn node(number: Number) -> Node {
    Node {
        path: "/nowhere".into(),
        number,
    }
}

struct Desk {
    kiosk: Kiosk,
    card: Rc<FakeCard>,
}

pub(super) fn keys() -> Keys {
    const TEXT: &str = include_str!("../tests/support/keymap.xkb");
    const SHIFT: &str = "xkb_compat \"test\" {
        interpret Shift_L { action = SetMods(modifiers = Shift); };";
    let text = TEXT.replace("xkb_compat \"test\" {", SHIFT);
    let context = kbvm::xkb::Context::builder().build();
    let mut ignored = Vec::new();
    let keymap = context.keymap_from_bytes(&mut ignored, None, text.as_bytes());
    Keys::new(&keymap.expect("it is whole"))
}

impl Desk {
    /// Adds an input device.
    fn plug(&mut self, device: Box<dyn Source>) {
        let open = Open::new(node((13, 64)), Some(device));
        self.kiosk.devices.push(open);
    }

    fn new<E: IntoElement + 'static>(card: FakeCard, view: impl FnOnce() -> E + 'static) -> Desk {
        Desk::with(card, KmsOptions::default(), view)
    }

    fn with<E: IntoElement + 'static>(
        card: FakeCard,
        options: KmsOptions,
        view: impl FnOnce() -> E + 'static,
    ) -> Desk {
        let card = Rc::new(card);
        let shown: Rc<dyn Card> = Rc::clone(&card) as _;
        let nowhere = Machine {
            classes: "/nowhere".into(),
            known: "/nowhere".into(),
            devices: "/nowhere".into(),
            seat: "seat0".into(),
        };
        const NONE: io::ErrorKind = io::ErrorKind::NotFound;
        let seat = Seat::at(
            nowhere,
            Vec::new(),
            |_| Err(NONE.into()),
            |_| Err(NONE.into()),
        );
        let mut seat = seat.expect("nobody refuses it");
        seat.changes = None;
        let taken = TakenCard {
            node: node((226, 0)),
            card: Some(shown),
        };
        let kiosk = Kiosk::open(options, keys(), seat, taken, view, |_| {});
        let kiosk = kiosk.expect("an app in memory starts");
        Desk { kiosk, card }
    }

    /// Draws the frame that the app wants, if it does, and takes in what happened.
    fn step(&mut self) {
        self.kiosk.next = Instant::now();
        self.kiosk.turn();
        self.look_around();
    }

    fn look_around(&mut self) {
        let now = Some(Instant::now());
        self.kiosk.sleep(now).expect("it can wait");
    }

    /// Draws a frame and lets the display refresh.
    fn frame(&mut self) -> Vec<Asked> {
        self.step();
        self.card.refresh();
        self.look_around();
        self.card.asked()
    }

    /// Draws frames until both buffers were on the screen.
    fn settle(&mut self) {
        self.frame();
        self.kiosk.window.shared.pointer.take();
        for _ in 0..4 {
            self.frame();
        }
        self.card.asked();
    }
}

/// Returns what a display shows that draws `bars` for the first time.
fn afresh(bars: &Bars) -> Vec<u32> {
    let copy = Bars::new();
    copy.first.set(bars.first.get());
    copy.last.set(bars.last.get());
    let mut desk = Desk::new(FakeCard::new(80, 60), move || copy.view());
    desk.frame();
    desk.card.screen()
}

fn mouse() -> About {
    About {
        buttons: true,
        ..About::default()
    }
}

fn raw(kind: u16, code: u16, value: i32) -> Raw {
    Raw {
        kind,
        code,
        value,
        time: Duration::from_millis(100),
    }
}

const REPORT: Raw = Raw {
    kind: 0,
    code: 0,
    value: 0,
    time: Duration::from_millis(100),
};

#[test]
fn a_cold_start_fills_both_buffers_and_then_only_what_they_lack() {
    let bars = Bars::new();
    let view = bars.clone();
    let mut card = FakeCard::new(80, 60);
    card.copies = true;
    let mut desk = Desk::new(card, move || view.view());
    let first = desk.frame();
    assert_eq!(first, [Asked::Flush(0, vec![WHOLE]), Asked::Mode(0)]);
    bars.first.set(Color::WHITE);
    let second = desk.frame();
    assert_eq!(second, [Asked::Flush(1, vec![WHOLE]), Asked::Flip(1, None)]);
    bars.last.set(Color::WHITE);
    let third = desk.frame();
    let lacks = vec![RIGHT, LEFT];
    assert_eq!(third, [Asked::Flush(0, lacks), Asked::Flip(0, None)]);
}

#[test]
fn every_frame_on_the_screen_is_a_whole_picture() {
    for (clips, copies) in [(false, false), (true, false), (false, true)] {
        let bars = Bars::new();
        let view = bars.clone();
        let mut card = FakeCard::new(80, 60);
        (card.clips, card.copies) = (clips, copies);
        let mut desk = Desk::new(card, move || view.view());
        desk.settle();
        for step in 0..8_u8 {
            let color = Color::rgb(step * 30, 200, 90);
            let bar = if step % 3 == 0 {
                &bars.last
            } else {
                &bars.first
            };
            bar.set(color);
            let asked = desk.frame();
            assert!(matches!(asked.last(), Some(Asked::Flip(..))));
            assert_eq!(desk.card.screen(), afresh(&bars), "step {step}");
        }
    }
}

#[test]
fn a_flip_tells_only_what_the_frame_changed() {
    let bars = Bars::new();
    let view = bars.clone();
    let mut card = FakeCard::new(80, 60);
    card.clips = true;
    let mut desk = Desk::new(card, move || view.view());
    assert_eq!(desk.frame(), [Asked::Mode(0)]);
    bars.first.set(Color::WHITE);
    assert_eq!(desk.frame(), [Asked::Flip(1, None)]);
    bars.last.set(Color::WHITE);
    assert_eq!(desk.frame(), [Asked::Flip(0, Some(vec![RIGHT]))]);
    bars.first.set(Color::BLACK);
    assert_eq!(desk.frame(), [Asked::Flip(1, Some(vec![LEFT]))]);
}

#[test]
fn a_frame_after_a_failed_flip_shows_what_that_one_changed() {
    let bars = Bars::new();
    let view = bars.clone();
    let mut card = FakeCard::new(80, 60);
    (card.clips, card.copies) = (true, true);
    let mut desk = Desk::new(card, move || view.view());
    desk.settle();
    let before = desk.card.screen();
    desk.card.broken.set(1);
    bars.first.set(Color::WHITE);
    desk.frame();
    assert_eq!(desk.card.screen(), before);
    bars.last.set(Color::WHITE);
    let asked = desk.frame();
    assert!(matches!(&asked[..], [Asked::Flush(_, all), Asked::Flip(_, None)] if *all == [WHOLE]));
    assert_eq!(desk.card.screen(), afresh(&bars));
    bars.last.set(Color::BLACK);
    desk.frame();
    assert_eq!(desk.card.screen(), afresh(&bars));
}

#[test]
fn a_frame_waits_for_the_flip_before_it() {
    let bars = Bars::new();
    let view = bars.clone();
    let mut desk = Desk::new(FakeCard::new(80, 60), move || view.view());
    desk.settle();
    bars.first.set(Color::WHITE);
    desk.step();
    assert_eq!(desk.card.asked().len(), 1);
    bars.last.set(Color::WHITE);
    assert_eq!(desk.kiosk.turn(), None, "only the flip ends the wait");
    assert!(desk.card.asked().is_empty());
    desk.card.refresh();
    desk.look_around();
    assert_eq!(desk.frame().len(), 1);
    assert_eq!(desk.card.screen(), afresh(&bars));
}

#[test]
fn an_app_that_is_still_draws_nothing_and_sleeps() {
    let bars = Bars::new();
    let mut desk = Desk::new(FakeCard::new(80, 60), move || bars.view());
    desk.settle();
    assert_eq!(desk.kiosk.turn(), None);
    assert!(desk.frame().is_empty());
}

#[test]
fn an_app_reads_its_monitor_and_what_the_display_can_do() {
    let seen = Rc::new(RefCell::new(None));
    let told = Rc::clone(&seen);
    let mut card = FakeCard::new(80, 60);
    card.clips = true;
    let options = KmsOptions {
        scale: Some(2.0),
        ..KmsOptions::default()
    };
    let desk = Desk::with(card, options, move || {
        let output = window::outputs().remove(0);
        let can = [Capability::AtomicDamage, Capability::InputMethod].map(window::supports);
        *told.borrow_mut() = Some((output.name, output.size, can));
        panel()
    });
    let name = Some(String::from("HDMI-A-1"));
    let expected = (name, Size::new(40.0, 30.0), [true, false]);
    assert_eq!(seen.take(), Some(expected));
    drop(desk);
}

#[test]
fn an_app_shows_on_the_connector_and_in_the_mode_it_is_given() {
    let card = FakeCard::new(80, 60);
    let mut other = monitor("DP-2", 100, 50);
    other.modes.push(Mode {
        width: 60,
        height: 40,
        refresh: Some(75),
    });
    card.monitors.borrow_mut().push(other);
    let options = KmsOptions {
        connector: Some("DP-2".into()),
        mode: Some(Mode {
            width: 60,
            height: 40,
            refresh: None,
        }),
        ..KmsOptions::default()
    };
    let mut desk = Desk::with(card, options, panel);
    desk.frame();
    assert_eq!(desk.card.screen().len(), 60 * 40);
}

#[test]
fn a_pointer_moves_without_a_frame_where_the_card_has_a_cursor() {
    let presses = RwSignal::new(0);
    let count = presses.clone();
    let mut desk = Desk::new(FakeCard::new(80, 60), move || {
        panel()
            .width(px(80.0))
            .height(px(60.0))
            .on_pointer_down(move |_| count.update(|count| *count += 1))
    });
    let (hand, device) = Hand::on(mouse());
    desk.plug(device);
    desk.settle();
    let (_, start) = desk.card.pointer.borrow().clone().expect("it shows");
    hand.tell([raw(2, 0, 3), raw(2, 1, -4), REPORT]);
    desk.look_around();
    assert!(desk.frame().is_empty());
    let (_, corner) = desk.card.pointer.borrow().clone().expect("it shows");
    assert!(corner.0 > start.0 && corner.1 < start.1);
    hand.tell([raw(1, 0x110, 1), REPORT, raw(1, 0x110, 0), REPORT]);
    desk.look_around();
    assert_eq!(presses.get(), 1);
    hand.unplug();
    desk.look_around();
    desk.step();
    assert_eq!(*desk.card.pointer.borrow(), None);
}

#[test]
fn a_pointer_in_the_frames_leaves_nothing_behind() {
    let bars = Bars::new();
    let view = bars.clone();
    let mut card = FakeCard::new(80, 60);
    (card.cursor, card.clips, card.copies) = (false, true, true);
    let mut desk = Desk::new(card, move || view.view());
    let (hand, device) = Hand::on(mouse());
    desk.plug(device);
    for _ in 0..4 {
        desk.frame();
    }
    let still = desk.card.screen();
    assert_ne!(still, afresh(&bars), "the pointer shows");
    for (x, y) in [(5, 0), (-30, -20), (3, 9), (60, 60)] {
        hand.tell([raw(2, 0, x), raw(2, 1, y), REPORT]);
        desk.look_around();
        bars.first
            .update(|color| *color = Color::rgb(x.unsigned_abs() as u8, 4, 5));
        desk.frame();
    }
    hand.unplug();
    desk.look_around();
    for _ in 0..3 {
        desk.frame();
        bars.last.set(Color::WHITE);
    }
    assert_eq!(desk.card.screen(), afresh(&bars));
}

#[test]
fn a_device_that_goes_lets_go_of_its_buttons() {
    let held = RwSignal::new(0);
    let (down, up) = (held.clone(), held.clone());
    let mut desk = Desk::new(FakeCard::new(80, 60), move || {
        panel()
            .width(px(80.0))
            .height(px(60.0))
            .on_pointer_down(move |_| down.update(|held| *held += 1))
            .on_pointer_up(move |_| up.update(|held| *held -= 1))
    });
    let (hand, device) = Hand::on(mouse());
    desk.plug(device);
    desk.settle();
    hand.tell([raw(1, 0x110, 1), REPORT]);
    desk.look_around();
    assert_eq!(held.get(), 1);
    hand.unplug();
    desk.look_around();
    assert_eq!(held.get(), 0);
}
