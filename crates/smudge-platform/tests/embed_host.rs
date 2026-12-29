//! A host that does anything it may do, and a good deal that it may not, gets
//! the pixels of the same app without a host.

#![cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use proptest::prelude::*;
use smudge_core::app::App;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, PixelRect, Point, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, PointerId};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::window::{Capability, SurfaceId, SurfaceState, WindowAttributes, WindowHandle};
use smudge_platform::embed::{
    BadTarget, EmbedError, Embedded, PixelFormat, PixelTarget, Presentation,
};
use smudge_test::Harness;
use smudge_text::{TextSystem, label, text_input};
use smudge_widgets::{button, checkbox, column, row, scroll};

/// The sizes a surface takes, all with whole pixels at each of [`SCALES`].
const SIZES: [Size; 4] = [
    Size {
        width: 200.0,
        height: 240.0,
    },
    Size {
        width: 120.0,
        height: 96.0,
    },
    Size {
        width: 260.0,
        height: 60.0,
    },
    Size {
        width: 8.0,
        height: 4.0,
    },
];
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

/// What the host writes into pixels that it has no frame for.
const GARBAGE: u8 = 0xa5;

/// What becomes of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Shown,
    Discarded,
    Unreported,
}

/// One frame into one of the buffers of a surface.
#[derive(Clone, Copy, Debug)]
struct Draw {
    buffer: usize,
    fate: Fate,
    /// How many pixels follow each row.
    padding: u32,
    is_bgra: bool,
}

/// What the host does next. The surfaces are named by whether it is the second
/// one.
#[derive(Clone, Debug)]
enum Step {
    Event(bool, InputEvent),
    Focus(Option<bool>),
    Configure(bool, usize, usize),
    /// Time passes, and the first surface takes a frame.
    Advance(u16, Draw),
    /// The second surface takes a frame.
    Second(Draw),
    /// The second surface closes, or opens again.
    Toggle,
    /// The host lost the contents of its buffers.
    Lose(bool),
    /// The host drew into its buffers and says so.
    Change(bool),
    /// Something that no host should do.
    Mistake(bool, Mistake),
}

#[derive(Clone, Copy, Debug)]
enum Mistake {
    ShortStride,
    CrookedStride,
    ShortSlice,
    OtherSize,
    NoArea,
    NoNumber,
    Endless,
    PlaceWithoutNumber,
    ClosedSurface,
    OldToken,
}

/// The same app for both sides, with something that scrolls, types and moves.
fn page(rows: usize, count: RwSignal<u32>) -> impl IntoElement {
    let text = RwSignal::new(String::from("text"));
    let on = RwSignal::new(false);
    let press = count.clone();
    let lines = (0..rows).fold(column(), |lines, at| {
        let shade = (at * 37 % 200) as u8;
        lines.child(
            row()
                .height(px(18.0))
                .shrink(0.0)
                .background(Color::rgb(shade, 90, 160))
                .child(label(format!("Row {at}"))),
        )
    });
    column()
        .gap(Size::new(0.0, 4.0))
        .child(
            row()
                .child(button("Add").on_press(move || press.update(|count| *count += 1)))
                .child(label(move || format!("{}", count.get())))
                .child(checkbox("On", on)),
        )
        .child(text_input(text))
        .child(scroll(lines).height(px(180.0)))
}

fn attributes() -> WindowAttributes {
    WindowAttributes::new().clear_color(Color::WHITE)
}

/// The pixels of a frame in rows of RGBA, or why there is none.
type Picture = Result<Vec<u8>, ()>;

/// Runs the steps without a host and returns every frame. The surface that the
/// mouse was on hears that it left, as a window system tells it.
fn alone(steps: &[Step]) -> Vec<Picture> {
    TextSystem::bundled_only().install();
    let count = RwSignal::new(0);
    let shared = count.clone();
    let (width, height) = (SIZES[0].width, SIZES[0].height);
    let mut app = Harness::with_clear_color(width, height, 1.0, Color::WHITE, || page(40, count));
    let root = app.app().root_surface();
    app.event(InputEvent::WindowFocus(false));
    let mut second: Option<WindowHandle> = None;
    let mut sizes = [(SIZES[0], 1.0); 2];
    let mut focus = None;
    let mut pointed = None;
    let mut pictures = Vec::new();
    let read = |width: u32, height: u32, pixel: &dyn Fn(u32, u32) -> Option<[u8; 4]>| {
        let rows = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        rows.flat_map(|(x, y)| pixel(x, y).expect("the pixel is on the surface"))
            .collect::<Vec<u8>>()
    };
    let extent = |(size, scale): (Size, f32)| {
        let pixels = |length: f32| (length * scale).round() as u32;
        (pixels(size.width), pixels(size.height))
    };
    for step in steps {
        let is_open = |is_second: bool| !is_second || second.is_some();
        match step {
            Step::Event(is_second, event) if is_open(*is_second) => {
                let surface = if *is_second { second.as_ref() } else { None };
                let surface = surface.map_or(root, WindowHandle::id);
                match *event {
                    InputEvent::PointerMoved { pointer, .. }
                    | InputEvent::PointerDown { pointer, .. }
                        if pointer == Pointer::MOUSE =>
                    {
                        let before = pointed.replace((*is_second, surface));
                        let before = before.filter(|(_, before)| *before != surface);
                        if let Some((_, before)) = before {
                            app.surface(before).event(InputEvent::pointer_left());
                        }
                    }
                    InputEvent::PointerLeft { pointer } if pointer == Pointer::MOUSE => {
                        pointed.take_if(|(_, on)| *on == surface);
                    }
                    _ => {}
                }
                app.surface(surface).event(event.clone());
                app.app().run_waiting_work();
            }
            Step::Focus(to) if to.is_none_or(is_open) && focus != *to => {
                let name = |is_second: bool| match &second {
                    Some(second) if is_second => second.id(),
                    _ => root,
                };
                if let Some(before) = std::mem::replace(&mut focus, *to) {
                    let mut surface = app.surface(name(before));
                    surface.event(InputEvent::WindowFocus(false));
                }
                if let Some(now) = *to {
                    app.surface(name(now)).event(InputEvent::WindowFocus(true));
                }
            }
            Step::Configure(is_second, size, scale) if is_open(*is_second) => {
                let next = (SIZES[*size], SCALES[*scale]);
                if std::mem::replace(&mut sizes[usize::from(*is_second)], next) != next {
                    let surface = if *is_second { second.as_ref() } else { None };
                    let surface = surface.map_or(root, WindowHandle::id);
                    app.surface(surface).app().set_viewport(next.0, next.1);
                }
            }
            Step::Advance(millis, _) => {
                app.advance(Duration::from_millis(u64::from(*millis)));
                let (width, height) = extent(sizes[0]);
                pictures.push(Ok(read(width, height, &|x, y| app.pixel(x, y))));
            }
            Step::Second(_) => pictures.push(match &second {
                Some(second) => {
                    let mut surface = app.surface(second.id());
                    surface.frame();
                    let (width, height) = extent(sizes[1]);
                    Ok(read(width, height, &|x, y| surface.pixel(x, y)))
                }
                None => Err(()),
            }),
            Step::Toggle => match second.take() {
                Some(open) => {
                    app.app().set_surface_state(open.id(), SurfaceState::Closed);
                    focus = focus.filter(|is_second| !is_second);
                    pointed.take_if(|(is_second, _)| *is_second);
                }
                None => {
                    let shared = shared.clone();
                    let attributes = attributes().size(SIZES[0]);
                    let open = app.app().open_surface(attributes, move || page(20, shared));
                    sizes[1] = (SIZES[0], 1.0);
                    let mut surface = app.surface(open.id());
                    surface.app().set_viewport(SIZES[0], 1.0);
                    surface.event(InputEvent::WindowFocus(false));
                    second = Some(open);
                }
            },
            _ => {}
        }
    }
    pictures
}

/// A buffer of the host with the number of the shown frame it holds.
#[derive(Clone, Default)]
struct Buffer {
    pixels: Vec<u8>,
    held: Option<u64>,
    shape: (u32, u32, u32, bool),
}

/// The buffers of a surface and how many of its frames were shown.
#[derive(Clone, Default)]
struct Swapchain {
    buffers: [Buffer; 3],
    shown: u64,
}

impl Swapchain {
    fn lose(&mut self) {
        for buffer in &mut self.buffers {
            buffer.pixels.fill(GARBAGE);
            buffer.held = None;
        }
    }
}

/// Runs the steps as a host.
struct Host {
    app: Embedded,
    time: Rc<Cell<Instant>>,
    chains: [Swapchain; 2],
    root: SurfaceId,
    second: Option<SurfaceId>,
    closed: Option<SurfaceId>,
    count: RwSignal<u32>,
    pictures: Vec<Picture>,
    /// Whether timers run between the frames too, and not only in them.
    advances: bool,
}

impl Host {
    fn new(advances: bool) -> Host {
        TextSystem::bundled_only().install();
        let time = Rc::new(Cell::new(Instant::now()));
        let now = Rc::clone(&time);
        let count = RwSignal::new(0);
        let shared = count.clone();
        let several = [Capability::SeveralWindows];
        let mut app = Embedded::new(move || now.get(), several, attributes(), || page(40, count));
        let root = app.surfaces().next().expect("the app has a surface");
        app.configure(root, SIZES[0], 1.0);
        Host {
            app,
            time,
            chains: Default::default(),
            root,
            second: None,
            closed: None,
            count: shared,
            pictures: Vec::new(),
            advances,
        }
    }

    /// Returns a surface, or one that is gone if there is no second one.
    fn name(&self, is_second: bool) -> Option<SurfaceId> {
        if is_second {
            self.second
        } else {
            Some(self.root)
        }
    }

    fn draw(&mut self, is_second: bool, draw: Draw) -> Picture {
        let surface = self.name(is_second).ok_or(())?;
        let (width, height) = self.app.pixel_size(surface).ok_or(())?;
        let chain = &mut self.chains[usize::from(is_second)];
        let buffer = &mut chain.buffers[draw.buffer];
        let stride = (width + draw.padding) * 4;
        let shape = (width, height, stride, draw.is_bgra);
        if buffer.shape != shape {
            *buffer = Buffer {
                pixels: vec![GARBAGE; (stride * height) as usize],
                held: None,
                shape,
            };
        }
        let age = buffer.held.map_or(0, |held| chain.shown - held);
        let before = buffer.pixels.clone();
        let format = if draw.is_bgra {
            PixelFormat::Argb8888
        } else {
            PixelFormat::Abgr8888
        };
        let frame = self
            .app
            .render_cpu(
                surface,
                &mut PixelTarget {
                    pixels: &mut buffer.pixels,
                    width,
                    height,
                    stride,
                    format,
                    age: u8::try_from(age).unwrap_or(u8::MAX),
                },
            )
            .expect("the target fits");
        let (token, is_empty) = (frame.token, frame.damage.is_empty());
        let written = frame.written.to_vec();
        buffer.held = None;
        match draw.fate {
            Fate::Shown => {
                self.app.presented(token, Presentation::Shown);
                chain.shown += u64::from(!is_empty);
                buffer.held = Some(chain.shown.wrapping_sub(1));
            }
            Fate::Discarded => self.app.presented(token, Presentation::Discarded),
            Fate::Unreported => {}
        }
        let inside = |x: u32, y: u32| {
            written.iter().any(|rect: &PixelRect| {
                (rect.x..rect.x + rect.width).contains(&x)
                    && (rect.y..rect.y + rect.height).contains(&y)
            })
        };
        let mut picture = Vec::new();
        for y in 0..height {
            for x in 0..stride / 4 {
                let at = (y * stride + x * 4) as usize;
                let pixel: [u8; 4] = buffer.pixels[at..at + 4].try_into().expect("four bytes");
                if x >= width || !inside(x, y) {
                    assert_eq!(pixel, before[at..at + 4], "a pixel beside what was written");
                }
                if x < width {
                    let [one, two, three, alpha] = pixel;
                    picture.extend(match draw.is_bgra {
                        true => [three, two, one, alpha],
                        false => pixel,
                    });
                }
            }
        }
        Ok(picture)
    }

    fn run(&mut self, step: &Step) {
        match step {
            Step::Event(is_second, event) => {
                if let Some(surface) = self.name(*is_second) {
                    self.app.handle_event(surface, event.clone());
                    self.app.with_app(App::run_waiting_work);
                }
            }
            Step::Focus(to) => {
                let surface = to.map(|is_second| self.name(is_second));
                if surface != Some(None) {
                    self.app.set_focus(surface.flatten());
                }
            }
            Step::Configure(is_second, size, scale) => {
                if let Some(surface) = self.name(*is_second) {
                    self.app.configure(surface, SIZES[*size], SCALES[*scale]);
                    if self.app.needs_render(surface) {
                        self.chains[usize::from(*is_second)].lose();
                    }
                }
            }
            Step::Advance(millis, draw) => {
                let passed = Duration::from_millis(u64::from(*millis));
                self.time.set(self.time.get() + passed);
                if self.advances {
                    self.app.advance();
                }
                let picture = self.draw(false, *draw);
                self.pictures.push(picture);
            }
            Step::Second(draw) => {
                let picture = self.draw(true, *draw);
                self.pictures.push(picture);
            }
            Step::Toggle => match self.second.take() {
                Some(surface) => {
                    self.app.close_surface(surface);
                    self.closed = Some(surface);
                }
                None => {
                    let shared = self.count.clone();
                    let build = move || ((), page(20, shared));
                    let opened = self.app.open_surface(attributes(), build);
                    let (window, ()) = opened.expect("the host shows several surfaces");
                    self.app.configure(window.id(), SIZES[0], 1.0);
                    self.chains[1] = Swapchain::default();
                    self.second = Some(window.id());
                }
            },
            Step::Lose(is_second) => self.chains[usize::from(*is_second)].lose(),
            Step::Change(is_second) => {
                if let Some(surface) = self.name(*is_second) {
                    self.app.target_changed(surface);
                }
                self.chains[usize::from(*is_second)].lose();
            }
            Step::Mistake(is_second, mistake) => {
                if let Some(surface) = self.name(*is_second) {
                    self.blunder(surface, *is_second, *mistake);
                }
            }
        }
        self.app.take_requests();
    }

    /// Makes a mistake, which must be an error or nothing.
    fn blunder(&mut self, surface: SurfaceId, is_second: bool, mistake: Mistake) {
        let Some((width, height)) = self.app.pixel_size(surface) else {
            return;
        };
        let (stride, length) = (width * 4, (width * height * 4) as usize);
        let mut attempt = |width: u32, height: u32, stride: u32, length: usize| {
            let mut pixels = vec![GARBAGE; length];
            let drawn = self.app.render_cpu(
                surface,
                &mut PixelTarget {
                    pixels: &mut pixels,
                    width,
                    height,
                    stride,
                    format: PixelFormat::Xrgb8888,
                    age: 1,
                },
            );
            let error = drawn.map(|_| ()).expect_err("the target does not fit");
            assert!(pixels.iter().all(|&byte| byte == GARBAGE));
            error
        };
        let bad = match mistake {
            Mistake::ShortStride => attempt(width, height, stride - 4, length),
            Mistake::CrookedStride => attempt(width, height, stride + 1, length * 2),
            Mistake::ShortSlice => attempt(width, height, stride, length - 1),
            Mistake::OtherSize => attempt(width + 1, height, stride + 4, length * 2),
            Mistake::NoArea | Mistake::NoNumber | Mistake::Endless => {
                let side = match mistake {
                    Mistake::NoArea => 0.0,
                    Mistake::NoNumber => f32::NAN,
                    _ => f32::INFINITY,
                };
                self.app.configure(surface, Size::new(side, 20.0), 1.0);
                self.app.configure(surface, Size::new(20.0, 20.0), side);
                assert_eq!(self.app.pixel_size(surface), None);
                self.app.handle_event(surface, wheel(0, 20));
                assert!(!self.app.needs_render(surface));
                self.app.configure(surface, SIZES[0], 1.0);
                self.chains[usize::from(is_second)].lose();
                return;
            }
            Mistake::PlaceWithoutNumber => {
                for position in [f32::NAN, f32::INFINITY, -1e30] {
                    let position = Point {
                        x: position,
                        y: position,
                    };
                    let (button, pointer) = (PointerButton::Primary, Pointer::MOUSE);
                    for event in [
                        InputEvent::PointerMoved { position, pointer },
                        InputEvent::PointerDown {
                            position,
                            button,
                            pointer,
                        },
                        InputEvent::Wheel { delta: position },
                        InputEvent::PointerCancelled { pointer },
                    ] {
                        self.app.handle_event(surface, event);
                    }
                }
                return;
            }
            Mistake::ClosedSurface => {
                let Some(closed) = self.closed else { return };
                self.app.handle_event(closed, wheel(0, 20));
                self.app.configure(closed, SIZES[1], 1.0);
                self.app.set_focus(Some(closed));
                self.app.set_visible(closed, true);
                self.app.target_changed(closed);
                self.app.close_surface(closed);
                assert_eq!(self.app.pixel_size(closed), None);
                assert_eq!(self.app.wanted_size(closed, SIZES[0]), None);
                return;
            }
            Mistake::OldToken => {
                let whole = Draw {
                    buffer: 0,
                    fate: Fate::Unreported,
                    padding: 0,
                    is_bgra: false,
                };
                let _ = self.draw(is_second, whole);
                return;
            }
        };
        let is_bad = matches!(
            bad,
            EmbedError::BadTarget(
                BadTarget::Size { .. } | BadTarget::Stride | BadTarget::Length { .. }
            )
        );
        assert!(is_bad, "{bad:?}");
    }
}

/// Runs the steps with `host`. With `whole`, every frame goes into a new buffer.
fn hosted(steps: &[Step], mut host: Host, whole: bool) -> Vec<Picture> {
    for step in steps {
        if whole {
            host.chains.iter_mut().for_each(Swapchain::lose);
        }
        host.run(step);
    }
    host.pictures
}

/// Runs `act` on a thread of its own, because two apps on one thread run each
/// other's effects.
fn apart(act: impl FnOnce() -> Vec<Picture> + Send) -> Vec<Picture> {
    std::thread::scope(|scope| {
        let running = scope.spawn(act);
        running
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

fn wheel(x: i16, y: i16) -> InputEvent {
    let delta = Point {
        x: x.into(),
        y: y.into(),
    };
    InputEvent::Wheel { delta }
}

fn event() -> impl Strategy<Value = Vec<InputEvent>> {
    let place = (-10_i16..270, -10_i16..250).prop_map(|(x, y)| Point {
        x: x.into(),
        y: y.into(),
    });
    let finger = (0_u64..2).prop_map(|id| Pointer::touch(PointerId(id)));
    let pointer = prop_oneof![3 => Just(Pointer::MOUSE), 1 => finger];
    let button = PointerButton::Primary;
    let moved = |position, pointer| InputEvent::PointerMoved { position, pointer };
    let down = move |position, pointer| InputEvent::PointerDown {
        position,
        button,
        pointer,
    };
    let up = move |position, pointer| InputEvent::PointerUp {
        position,
        button,
        pointer,
    };
    let press = |key: Key, text: Option<&str>| {
        InputEvent::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            text: text.map(str::to_owned),
        })
    };
    let key = prop_oneof![
        Just(press(Key::Tab, None)),
        Just(press(Key::Enter, None)),
        Just(press(Key::Backspace, None)),
        Just(press(Key::Character("x".to_owned()), Some("x"))),
        Just(InputEvent::ImePreedit {
            text: "go".to_owned(),
            cursor: Some((2, 2))
        }),
        Just(InputEvent::ImeCommit {
            text: "日".to_owned()
        }),
    ];
    prop_oneof![
        4 => (place.clone(), pointer.clone()).prop_map(move |(at, by)| {
            vec![moved(at, by), down(at, by), up(at, by)]
        }),
        2 => (place.clone(), place.clone(), pointer.clone()).prop_map(move |(from, to, by)| {
            vec![moved(from, by), down(from, by), moved(to, by)]
        }),
        1 => (place.clone(), pointer.clone()).prop_map(move |(at, by)| vec![up(at, by)]),
        1 => pointer.clone().prop_map(|pointer| vec![InputEvent::PointerCancelled { pointer }]),
        1 => pointer.prop_map(|pointer| vec![InputEvent::PointerLeft { pointer }]),
        4 => (place, prop_oneof![Just(-18_i16), Just(18), Just(40), -30_i16..60])
            .prop_map(move |(at, by)| vec![moved(at, Pointer::MOUSE), wheel(0, by)]),
        4 => key.prop_map(|key| vec![key]),
    ]
}

fn draw() -> impl Strategy<Value = Draw> {
    let fate = prop_oneof![
        20 => Just(Fate::Shown),
        2 => Just(Fate::Discarded),
        1 => Just(Fate::Unreported),
    ];
    let padding = prop_oneof![30 => Just(0_u32), 1 => Just(7)];
    let buffer = prop_oneof![5 => Just(0_usize), 3 => Just(1), 1 => Just(2)];
    (buffer, fate, padding, prop::bool::weighted(0.03)).prop_map(
        |(buffer, fate, padding, is_bgra)| Draw {
            buffer,
            fate,
            padding,
            is_bgra,
        },
    )
}

fn mistake() -> impl Strategy<Value = Mistake> {
    prop_oneof![
        Just(Mistake::ShortStride),
        Just(Mistake::CrookedStride),
        Just(Mistake::ShortSlice),
        Just(Mistake::OtherSize),
        Just(Mistake::NoArea),
        Just(Mistake::NoNumber),
        Just(Mistake::Endless),
        Just(Mistake::PlaceWithoutNumber),
        Just(Mistake::ClosedSurface),
        Just(Mistake::OldToken),
    ]
}

/// Steps with as many mistakes as `mistakes` weighs.
fn steps(mistakes: u32) -> impl Strategy<Value = Vec<Step>> {
    let second = || prop::bool::weighted(0.4);
    let events = (second(), event()).prop_map(|(surface, events)| {
        let on = |event| Step::Event(surface, event);
        events.into_iter().map(on).collect::<Vec<_>>()
    });
    let one = |step: Step| vec![step];
    let turns = (second(), prop::collection::vec((-2_i16..4, draw()), 1..6));
    let scrolls = turns.prop_map(|(surface, turns)| {
        let position = Point { x: 60.0, y: 120.0 };
        let mut steps = vec![Step::Event(surface, InputEvent::pointer_moved(position))];
        for (by, draw) in turns {
            steps.push(Step::Event(surface, wheel(0, by * 9)));
            steps.push(match surface {
                true => Step::Second(draw),
                false => Step::Advance(16, draw),
            });
        }
        steps
    });
    let step = prop_oneof![
        8 => events,
        5 => scrolls,
        1 => prop::option::weighted(0.8, second()).prop_map(move |to| one(Step::Focus(to))),
        1 => (second(), 0..SIZES.len(), 0..SCALES.len())
            .prop_map(move |(surface, size, scale)| one(Step::Configure(surface, size, scale))),
        8 => (0..400_u16, draw()).prop_map(move |(time, draw)| one(Step::Advance(time, draw))),
        5 => draw().prop_map(move |draw| one(Step::Second(draw))),
        1 => Just(one(Step::Toggle)),
        1 => second().prop_map(move |surface| one(Step::Lose(surface))),
        1 => second().prop_map(move |surface| one(Step::Change(surface))),
        mistakes => (second(), mistake())
            .prop_map(move |(surface, mistake)| one(Step::Mistake(surface, mistake))),
    ];
    prop::collection::vec(step, 1..40).prop_map(|steps| {
        let mut all = vec![Step::Toggle];
        all.extend(steps.into_iter().flatten());
        all
    })
}

fn assert_same(one: &[Picture], other: &[Picture]) {
    assert_eq!(one.len(), other.len());
    for (at, (one, other)) in one.iter().zip(other).enumerate() {
        assert!(one == other, "the pixels of frame {at} differ");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|cases| cases.parse().ok())
            .unwrap_or(48),
        ..ProptestConfig::default()
    })]

    /// Discarded frames, lost buffers and old ones change no pixel.
    #[test]
    fn a_hosted_app_draws_what_it_draws_alone(steps in steps(0)) {
        let hosted = apart(|| hosted(&steps, Host::new(false), false));
        assert_same(&hosted, &apart(|| alone(&steps)));
    }

    /// A host that makes mistakes gets an error for each, and the frames after
    /// them are whole.
    #[test]
    fn mistakes_of_the_host_spoil_no_frame(steps in steps(6)) {
        let repaired = apart(|| hosted(&steps, Host::new(true), false));
        let whole = apart(|| hosted(&steps, Host::new(true), true));
        assert_same(&repaired, &whole);
    }
}
