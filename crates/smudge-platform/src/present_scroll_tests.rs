//! Frames that scroll by moving pixels show what a full repaint shows.
//!
//! Every frame is drawn into a surface that a renderer keeps and, as a window
//! does, into one of up to three buffers that take turns, and each is compared
//! with a full repaint of the same list. What a frame does not draw stays as the target had it, so a
//! copy that takes something wrong along leaves a wrong pixel behind.

use std::rc::Rc;

use proptest::prelude::*;
use smudge_core::app::{App, AppConfig, FrameOutput, RepaintMode};
use smudge_core::element::{AnyElement, Element, IntoElement, show};
use smudge_core::geometry::{Color, PixelRect, Point, Size};
use smudge_core::paint::FrameMoves;
use smudge_core::reactive::{self, RwSignal, prelude::*};
use smudge_core::style::{Edge, Edges, Length, Shadow, pct, px};
use smudge_core::theme::{ColorScheme, ColorToken};
use smudge_core::transform::Transform;
use smudge_core::widget::{Panel, panel};
use smudge_cpu::CpuRenderer;
use smudge_text::{TextSystem, label};
use smudge_widgets::{ScrollExt, column, scroll};

use super::CpuFrames;

const VIEWPORT: Size = Size {
    width: 300.0,
    height: 260.0,
};

/// How the scene around and in the scroll view looks.
#[derive(Clone, Debug)]
struct Look {
    /// The place of the view in the window.
    at: (f32, f32),
    /// The height of a row.
    row: f32,
    /// The background of the view.
    view: Option<Color>,
    /// The corner radius of the view.
    radius: f32,
    /// The background and the corner radius of what holds the view, which clips
    /// the view when the last part is set.
    page: (Option<Color>, f32, bool),
    /// The width of the border of what holds the view.
    edge: f32,
    /// The opacity of what holds the view.
    opacity: f32,
    /// The degrees that what holds the view is turned by.
    turn: f32,
    /// What decorates the rows, as bits: borders, shadows, rounded clips, text
    /// alone without a box, headers that stay at the top of the view, and rows
    /// that are turned.
    rows: u8,
    /// Whether a second view scrolls beside the rows or in them.
    second: Second,
    /// What lies over the view.
    over: Over,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Second {
    None,
    Inside,
    Beside,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Over {
    Nothing,
    Header(Color),
    Sheet(Color),
    Rounded(Color),
    Shadowed,
    Faded,
    FadedSheet,
    Turned,
}

/// The signals that a script writes.
#[derive(Clone)]
struct Controls {
    outer: RwSignal<f32>,
    inner: RwSignal<f32>,
    over: RwSignal<bool>,
    nudge: RwSignal<f32>,
    row: RwSignal<Color>,
    badge: RwSignal<bool>,
}

fn inset(x: f32, y: f32) -> Edges<Length> {
    Edges {
        left: px(x),
        top: px(y),
        right: Length::Auto,
        bottom: Length::Auto,
    }
}

fn rows(look: &Look, controls: &Controls) -> Element<Panel> {
    let mut list = column();
    for index in 0..40u8 {
        let boxed = index != 5 && look.rows & 8 == 0;
        let mut row = panel().row().height(px(look.row)).background(if boxed {
            Color::rgb(200, index * 6, 90)
        } else {
            Color::TRANSPARENT
        });
        let decorated = index % 3 == 1;
        if decorated && look.rows & 1 != 0 {
            row = row.border(1.5).border_color(Color::rgba(0, 0, 120, 140));
        }
        if index % 9 == 1 && look.rows & 2 != 0 {
            row = row.shadows(Rc::<[Shadow]>::from([Shadow::new(
                Point { x: 2.0, y: 3.0 },
                6.0,
                Color::rgba(0, 0, 0, 160),
            )]));
        }
        if decorated && look.rows & 4 != 0 {
            row = row.corner_radius(5.0).clip(true).opacity(0.7);
        }
        if index % 8 == 6 && look.rows & 32 != 0 {
            let turn = Transform::new().rotate(20.0 * f32::from(index % 3));
            row = row.transform(turn.scale(1.3));
        }
        if index == 4 {
            let color = controls.row.clone();
            row = row.background(move || color.get().into());
        }
        let row = row.child(label(format!("Row {index} gjy")));
        if index % 7 == 3 && look.rows & 16 != 0 {
            let section = panel().column().child(header(index)).child(row);
            list = list.child(section.child(panel().height(px(47.0))));
            continue;
        }
        list = list.child(row);
        if index == 2 && look.second == Second::Inside {
            list = list.child(second(controls));
        }
    }
    let badge = controls.badge.clone();
    list.child(show(
        move || badge.get(),
        || {
            panel()
                .absolute()
                .inset(inset(150.0, 130.0))
                .width(px(24.0))
                .height(px(24.0))
                .background(Color::rgb(250, 0, 250))
        },
    ))
}

/// A header that stays at the top of the view. Some are not opaque.
fn header(index: u8) -> Element<Panel> {
    let alpha = if index == 10 { 120 } else { 255 };
    panel()
        .row()
        .height(px(19.0))
        .background(Color::rgba(40, 200, index * 6, alpha))
        .child(label(format!("Section {index}")))
        .sticky(Edge::Top)
}

fn second(controls: &Controls) -> AnyElement {
    let mut list = column();
    for index in 0..30u8 {
        list = list.child(
            panel()
                .height(px(9.0))
                .background(Color::rgb(index * 8, 120, 220))
                .child(label(format!("{index}")).font_size(8.0)),
        );
    }
    scroll(list)
        .offset(controls.inner.clone())
        .width(px(60.0))
        .height(px(90.0))
        .into_any()
}

fn over(look: Over, controls: &Controls) -> Element<Panel> {
    let nudge = controls.nudge.clone();
    let base = panel().absolute();
    let place = move |x: f32, y: f32| move || inset(x, y + nudge.get());
    match look {
        Over::Nothing => base.inset(inset(0.0, 0.0)),
        Over::Header(color) => base
            .inset(place(0.0, 0.0))
            .width(px(300.0))
            .height(px(26.0))
            .background(color)
            .child(label("Header")),
        Over::Sheet(color) => base
            .inset(inset(-5.0, -5.0))
            .width(px(400.0))
            .height(px(400.0))
            .background(color),
        Over::Rounded(color) => base
            .inset(place(20.0, 40.0))
            .width(px(70.5))
            .height(px(40.0))
            .corner_radius(12.0)
            .border(2.0)
            .border_color(Color::rgba(10, 10, 10, 90))
            .background(color),
        Over::Shadowed => base
            .inset(place(30.0, 50.0))
            .width(px(50.0))
            .height(px(20.0))
            .shadows(Rc::<[Shadow]>::from([Shadow::new(
                Point { x: 0.0, y: 2.0 },
                12.0,
                Color::rgba(0, 0, 0, 200),
            )]))
            .background(Color::WHITE),
        Over::Faded => base
            .inset(place(10.0, 60.0))
            .width(px(90.0))
            .height(px(30.0))
            .opacity(0.4)
            .background(Color::rgb(0, 160, 0))
            .child(label("Faded")),
        Over::Turned => {
            let nudge = controls.nudge.clone();
            base.inset(inset(40.0, 70.0))
                .width(px(120.0))
                .height(px(30.0))
                .background(Color::rgb(0, 60, 160))
                .transform(move || Transform::new().rotate(10.0 + nudge.get()))
                .child(label("Turned"))
        }
        Over::FadedSheet => base
            .inset(inset(-5.0, -5.0))
            .width(px(400.0))
            .height(px(400.0))
            .opacity(0.4)
            .background(Color::rgb(0, 160, 0)),
    }
}

fn app(look: &Look, scale: f32) -> (App, Controls) {
    TextSystem::bundled_only().install();
    let controls = Controls {
        outer: RwSignal::new(0.0),
        inner: RwSignal::new(0.0),
        over: RwSignal::new(true),
        nudge: RwSignal::new(0.0),
        row: RwSignal::new(Color::rgb(0, 90, 0)),
        badge: RwSignal::new(true),
    };
    let config = AppConfig {
        viewport: VIEWPORT,
        scale,
        clear_color: ColorToken::WINDOW.into(),
        repaint: RepaintMode::Damage,
    };
    let (look, held) = (look.clone(), controls.clone());
    let mut app = App::new(config, move || {
        let mut view = scroll(rows(&look, &held))
            .offset(held.outer.clone())
            .width(px(230.0))
            .height(px(210.0))
            .corner_radius(look.radius);
        if let Some(color) = look.view {
            view = view.background(color);
        }
        let mut page = panel()
            .absolute()
            .inset(inset(look.at.0, look.at.1))
            .corner_radius(look.page.1)
            .clip(look.page.2)
            .opacity(look.opacity)
            .child(view);
        if let Some(color) = look.page.0 {
            page = page.background(color);
        }
        if look.edge > 0.0 {
            page = page
                .border(look.edge)
                .border_color(Color::rgba(90, 0, 60, 120));
        }
        if look.turn != 0.0 {
            page = page.transform(Transform::new().rotate(look.turn));
        }
        let mut root = panel().width(px(400.0)).height(px(300.0)).child(page);
        if look.second == Second::Beside {
            root = root.child(
                panel()
                    .absolute()
                    .inset(inset(238.0, 20.0))
                    .child(second(&held)),
            );
        }
        let (shown, kind) = (held.over.clone(), look.over);
        let controls = held.clone();
        root.child(show(move || shown.get(), move || over(kind, &controls)))
    });
    app.set_color_scheme(Some(ColorScheme::Light));
    (app, controls)
}

/// The surface that a renderer keeps, and the buffers of a window, which take
/// turns.
struct Targets {
    kept: CpuRenderer,
    frames: CpuFrames,
    buffers: Vec<Vec<u32>>,
    /// The present that each buffer showed last.
    shown: Vec<Option<usize>>,
    presents: usize,
    /// How many of the buffers got a frame by copies.
    copied: usize,
    /// Whether a frame was left out since the last one that drew something. A
    /// frame without damage draws nothing, so it does not make up for that.
    behind: bool,
    /// Whether the window shows what is behind it.
    clear: bool,
}

impl Targets {
    fn new(app: &App, buffers: usize) -> Targets {
        let (width, height) = app.surface_size();
        let pixels = width as usize * height as usize;
        Targets {
            kept: CpuRenderer::new(width, height),
            frames: CpuFrames::new(width, height, false),
            buffers: vec![vec![0x0012_3456; pixels]; buffers],
            shown: vec![None; buffers],
            presents: 0,
            copied: 0,
            behind: false,
            clear: false,
        }
    }

    /// Makes the window one that shows what is behind it.
    fn see_through(mut self) -> Targets {
        let (width, height) = (self.kept.width(), self.kept.height());
        self.frames = CpuFrames::with_alpha(width, height, false);
        self.clear = true;
        self
    }

    /// Draws a frame everywhere and compares it with a full repaint. Returns how
    /// it moved pixels.
    fn draw(&mut self, frame: &FrameOutput<'_>) -> Option<FrameMoves> {
        if frame.damage.is_empty() && self.behind {
            return None;
        }
        self.behind = false;
        let (width, height) = (self.kept.width(), self.kept.height());
        let mut full = CpuRenderer::new(width, height);
        full.render(&FrameOutput {
            damage: &[PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            }],
            ..*frame
        });
        let moves = frame.moves_from(self.kept.held()).cloned();
        self.kept.render_moved(frame);
        compare(
            self.kept.pixels(),
            full.pixels(),
            width,
            "the kept surface",
            &moves,
        );

        let turn = self.draw_next(frame);
        self.frames.presented(frame);
        self.shown[turn] = Some(self.presents);
        self.presents += 1;
        let words: Vec<u8> = self.buffers[turn]
            .iter()
            .flat_map(|word| {
                let [alpha, red, green, blue] = word.to_be_bytes();
                [red, green, blue, if self.clear { alpha } else { 255 }]
            })
            .collect();
        let what = format!("buffer {turn} of {}", self.buffers.len());
        compare(&words, full.pixels(), width, &what, &moves);
        moves
    }

    /// Draws a frame into the buffer whose turn it is, and returns its index.
    fn draw_next(&mut self, frame: &FrameOutput<'_>) -> usize {
        let turn = self.presents % self.buffers.len();
        let age = self.shown[turn].map_or(0, |at| (self.presents - at) as u8);
        self.frames.draw(frame, None, age, &mut self.buffers[turn]);
        self.copied += usize::from(!self.frames.moves.copies.is_empty());
        turn
    }

    /// Leaves a frame out of every target. One that `failed` was drawn into a
    /// buffer, but the window never showed it.
    fn skip(&mut self, frame: &FrameOutput<'_>, failed: bool) {
        if frame.damage.is_empty() {
            return;
        }
        if failed {
            self.draw_next(frame);
        }
        self.behind = true;
    }
}

fn compare(shown: &[u8], full: &[u8], width: u32, what: &str, moves: &Option<FrameMoves>) {
    let differs = |(shown, full): (&[u8; 4], &[u8; 4])| shown != full;
    let (shown, full) = (shown.as_chunks::<4>().0, full.as_chunks::<4>().0);
    if let Some(at) = shown.iter().zip(full).position(differs) {
        let (x, y) = (at as u32 % width, at as u32 / width);
        panic!(
            "{what} differs at {x}, {y}: {:?} instead of {:?}, moves {moves:?}",
            shown[at], full[at]
        );
    }
}

#[derive(Clone, Debug)]
enum Step {
    Scroll(f32),
    ScrollTo(f32),
    ScrollInner(f32),
    ScrollBoth(f32, f32),
    /// Scrolls, shows or hides the badge in the content, and scrolls again.
    ScrollTwice(f32, f32),
    ScrollAnd(f32, Box<Step>),
    ToggleOver,
    Nudge(f32),
    Recolor(u8),
    Resize(f32),
    Clear(ColorScheme),
    /// Scrolls in a frame that is never drawn.
    Skip(f32),
    /// Scrolls in a frame whose present fails.
    Fail(f32),
    Rest,
}

impl Step {
    fn apply(&self, app: &mut App, controls: &Controls, scale: f32) {
        let scroll = |signal: &RwSignal<f32>, by: f32| signal.update(|offset| *offset += by);
        match self {
            Step::Scroll(by) | Step::Skip(by) | Step::Fail(by) => scroll(&controls.outer, *by),
            Step::ScrollTo(to) => controls.outer.set(*to),
            Step::ScrollInner(by) => scroll(&controls.inner, *by),
            Step::ScrollBoth(outer, inner) => {
                scroll(&controls.outer, *outer);
                scroll(&controls.inner, *inner);
            }
            Step::ScrollTwice(first, then) => {
                scroll(&controls.outer, *first);
                reactive::flush();
                controls.badge.update(|shown| *shown = !*shown);
                reactive::flush();
                scroll(&controls.outer, *then);
            }
            Step::ScrollAnd(by, other) => {
                scroll(&controls.outer, *by);
                other.apply(app, controls, scale);
            }
            Step::ToggleOver => controls.over.update(|shown| *shown = !*shown),
            Step::Nudge(by) => scroll(&controls.nudge, *by),
            Step::Recolor(red) => controls.row.set(Color::rgb(*red, 40, 40)),
            Step::Resize(width) => app.set_viewport(
                Size {
                    width: *width,
                    ..VIEWPORT
                },
                scale,
            ),
            Step::Clear(scheme) => app.set_color_scheme(Some(*scheme)),
            Step::Rest => {}
        }
    }
}

/// Runs a script and returns how many frames moved pixels.
fn run(look: &Look, scale: f32, buffers: usize, script: &[Step]) -> usize {
    run_all(look, scale, buffers, script).0
}

/// Runs a script and returns how many frames moved pixels in the surface that
/// the renderer keeps, and how many did in the buffers.
fn run_all(look: &Look, scale: f32, buffers: usize, script: &[Step]) -> (usize, usize) {
    let (mut app, controls) = app(look, scale);
    let mut targets = Targets::new(&app, buffers);
    for _ in 0..3 {
        targets.draw(&app.frame());
    }
    controls.outer.set(60.0);
    controls.inner.set(20.0);
    targets.draw(&app.frame());
    let (mut moved, mut copied) = (0, 0);
    targets.copied = 0;
    for step in script {
        step.apply(&mut app, &controls, scale);
        if let Step::Skip(_) | Step::Fail(_) = step {
            targets.skip(&app.frame(), matches!(step, Step::Fail(_)));
            continue;
        }
        if (targets.kept.width(), targets.kept.height()) != app.surface_size() {
            copied += targets.copied;
            targets = Targets::new(&app, buffers);
        }
        moved += usize::from(targets.draw(&app.frame()).is_some());
    }
    (moved, copied + targets.copied)
}

fn plain() -> Look {
    Look {
        at: (4.0, 6.0),
        row: 16.0,
        view: None,
        radius: 0.0,
        page: (None, 0.0, false),
        edge: 0.0,
        opacity: 1.0,
        turn: 0.0,
        rows: 0,
        second: Second::None,
        over: Over::Nothing,
    }
}

fn any_color() -> impl Strategy<Value = Color> {
    prop_oneof![
        Just(Color::rgb(250, 240, 200)),
        Just(Color::rgba(30, 60, 200, 90)),
        Just(Color::rgba(200, 0, 0, 200)),
    ]
}

fn any_look() -> impl Strategy<Value = Look> {
    let over = prop_oneof![
        4 => Just(Over::Nothing),
        2 => any_color().prop_map(Over::Header),
        1 => any_color().prop_map(Over::Sheet),
        2 => any_color().prop_map(Over::Rounded),
        1 => Just(Over::Shadowed),
        1 => Just(Over::Faded),
        1 => Just(Over::FadedSheet),
        1 => Just(Over::Turned),
    ];
    let second = prop_oneof![
        3 => Just(Second::None),
        1 => Just(Second::Inside),
        1 => Just(Second::Beside),
    ];
    let place = prop_oneof![Just(4.0f32), Just(4.5), Just(-20.0), Just(23.3)];
    let page = (
        proptest::option::of(any_color()),
        prop_oneof![5 => Just(0.0f32), 1 => Just(14.0)],
        any::<bool>(),
        prop_oneof![3 => Just(0.0f32), 1 => Just(1.0), 1 => Just(2.5)],
    );
    (
        (place.clone(), place),
        prop_oneof![4 => Just(16.0f32), 4 => Just(20.0), 1 => Just(16.4), 1 => Just(15.2)],
        proptest::option::of(any_color()),
        prop_oneof![9 => Just(0.0f32), 1 => Just(9.0)],
        page,
        (
            prop_oneof![12 => Just(1.0f32), 1 => Just(0.5)],
            prop_oneof![12 => Just(0.0f32), 1 => Just(7.0), 1 => Just(90.0)],
        ),
        prop_oneof![2 => Just(0u8), 1 => Just(1), 1 => 0u8..64],
        second,
        over,
    )
        .prop_map(
            |(at, row, view, radius, page, (opacity, turn), rows, second, over)| {
                let (color, round, clips, edge) = page;
                Look {
                    at,
                    row,
                    view,
                    radius,
                    page: (color, round, clips),
                    edge,
                    opacity,
                    turn,
                    rows,
                    second,
                    over,
                }
            },
        )
}

fn any_step() -> impl Strategy<Value = Step> {
    let by = || {
        prop_oneof![
            8 => (-14i32..14).prop_map(|by| by as f32),
            2 => (-60i32..60).prop_map(|by| by as f32 / 4.0),
            1 => (-400i32..400).prop_map(|by| by as f32),
            1 => -30.0f32..30.0,
        ]
    };
    let other = prop_oneof![
        Just(Step::ToggleOver),
        by().prop_map(Step::Nudge),
        any::<u8>().prop_map(Step::Recolor),
        (240.0f32..340.0).prop_map(Step::Resize),
        prop_oneof![Just(ColorScheme::Light), Just(ColorScheme::Dark)].prop_map(Step::Clear),
        by().prop_map(Step::ScrollInner),
    ];
    prop_oneof![
        12 => by().prop_map(Step::Scroll),
        1 => prop_oneof![Just(0.0f32), Just(900.0)].prop_map(Step::ScrollTo),
        2 => by().prop_map(Step::ScrollInner),
        1 => (by(), by()).prop_map(|(outer, inner)| Step::ScrollBoth(outer, inner)),
        1 => (by(), by()).prop_map(|(first, then)| Step::ScrollTwice(first, then)),
        4 => (by(), other.clone()).prop_map(|(by, other)| Step::ScrollAnd(by, Box::new(other))),
        2 => other,
        1 => by().prop_map(Step::Skip),
        1 => by().prop_map(Step::Fail),
        1 => Just(Step::Rest),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn moved_pixels_match_a_full_repaint(
        look in any_look(),
        scale in prop_oneof![
            3 => Just(1.0f32), 1 => Just(1.25), 1 => Just(1.5), 1 => Just(2.0), 1 => Just(1.1),
        ],
        buffers in prop_oneof![1 => Just(1usize), 3 => Just(2), 1 => Just(3)],
        script in proptest::collection::vec(any_step(), 1..14),
    ) {
        run(&look, scale, buffers, &script);
    }
}

fn scrolls(by: &[f32]) -> Vec<Step> {
    by.iter().map(|by| Step::Scroll(*by)).collect()
}

/// Scrolls by 8 pixels and returns the moves and the size of the damage.
fn one_scroll(look: &Look) -> (Option<FrameMoves>, u64) {
    let (mut app, controls) = app(look, 1.0);
    let mut targets = Targets::new(&app, 1);
    controls.outer.set(20.0);
    for _ in 0..3 {
        targets.draw(&app.frame());
    }
    controls.outer.set(28.0);
    let frame = app.frame();
    let damage = frame.damage.iter().map(|rect| rect.area()).sum();
    (targets.draw(&frame), damage)
}

#[test]
fn a_scroll_draws_only_the_new_strip_and_its_bar() {
    let (moves, damage) = one_scroll(&plain());
    let moves = moves.expect("nothing hinders the move");
    let [copy] = moves.copies[..] else {
        panic!("one view moves: {moves:?}");
    };
    assert_eq!((copy.dx, copy.dy), (0, -8));
    assert_eq!((copy.source.y, copy.source.height), (14, 202));
    let raster: u64 = moves.raster.iter().map(|rect| rect.area()).sum();
    assert!(raster * 4 < damage, "{raster} of {damage} in {moves:?}");
}

#[test]
fn scrolls_both_ways_and_by_any_distance_move_pixels() {
    let look = plain();
    assert_eq!(
        run(&look, 1.0, 1, &scrolls(&[10.0, 7.0, -5.0, 30.0, -12.0])),
        5
    );
    assert_eq!(run(&look, 2.0, 1, &scrolls(&[10.5, 7.0, -5.5])), 3);
    assert_eq!(run(&look, 1.25, 1, &scrolls(&[8.0, 4.0, -4.0])), 3);
    assert_eq!(run(&look, 1.0, 1, &scrolls(&[10.0, 0.3])), 1);
}

#[test]
fn content_over_and_around_a_view_keeps_its_pixels() {
    let clear = Color::rgba(30, 60, 200, 90);
    for over in [
        Over::Header(Color::WHITE),
        Over::Header(clear),
        Over::Sheet(clear),
        Over::Rounded(clear),
        Over::Shadowed,
        Over::Faded,
        Over::FadedSheet,
        Over::Turned,
    ] {
        let look = Look { over, ..plain() };
        let script = [
            Step::Scroll(9.0),
            Step::Scroll(-4.0),
            Step::ScrollAnd(5.0, Box::new(Step::ToggleOver)),
            Step::ScrollAnd(3.0, Box::new(Step::ToggleOver)),
            Step::ScrollAnd(6.0, Box::new(Step::Nudge(5.0))),
        ];
        assert!(run(&look, 1.0, 1, &script) >= 2, "{over:?}");
    }
}

#[test]
fn a_view_in_a_rounded_container_moves_but_for_the_rows_of_the_corners() {
    let rounded = Look {
        page: (Some(Color::WHITE), 14.0, true),
        ..plain()
    };
    let script = scrolls(&[10.0, 7.0, -5.0, 30.0, -12.0]);
    for scale in [1.0, 2.0] {
        assert_eq!(run(&rounded, scale, 1, &script), 5);
    }
    let (moves, damage) = one_scroll(&rounded);
    let moves = moves.expect("nothing hinders the move");
    let raster: u64 = moves.raster.iter().map(|rect| rect.area()).sum();
    assert!(raster * 3 < damage, "{raster} of {damage} in {moves:?}");
}

#[test]
fn a_page_in_a_round_window_with_a_frame_scrolls_as_cheap_as_in_a_square_one() {
    let raster = |round: bool| {
        TextSystem::bundled_only().install();
        let offset = RwSignal::new(20.0);
        let held = offset.clone();
        let config = AppConfig {
            viewport: Size::new(600.0, 500.0),
            scale: 1.0,
            clear_color: ColorToken::WINDOW.into(),
            repaint: RepaintMode::Damage,
        };
        let mut app = App::new(config, move || {
            let mut list = column();
            for index in 0..60 {
                list = list.child(label(format!("Row {index}")).height(px(20.0)));
            }
            scroll(list)
                .offset(held)
                .width(pct(100.0))
                .height(pct(100.0))
        });
        app.set_window_frame(Some(Rc::new(move |content| {
            let frame = smudge_widgets::window_frame(content);
            let frame = if round { frame.floating() } else { frame };
            frame.into_any()
        })));
        let mut targets = Targets::new(&app, 1);
        if round {
            targets = targets.see_through();
        }
        for _ in 0..3 {
            targets.draw(&app.frame());
        }
        assert_eq!(app.frame_shape().borrow().is_some(), round);
        offset.set(28.0);
        let moves = targets.draw(&app.frame());
        let moves = moves.expect("nothing hinders the move");
        moves.raster.iter().map(|rect| rect.area()).sum::<u64>()
    };
    let (round, square) = (raster(true), raster(false));
    assert!(round < square + 600 * 32, "{round} beside {square}");
}

#[test]
fn a_view_in_a_faded_or_turned_container_draws_its_damage() {
    let faded = Look {
        opacity: 0.5,
        ..plain()
    };
    assert_eq!(one_scroll(&faded).0, None);
    let turned = Look {
        turn: 90.0,
        ..plain()
    };
    assert_eq!(one_scroll(&turned).0, None);
}

#[test]
fn two_views_scroll_in_one_frame_beside_or_inside_each_other() {
    let both = [Step::ScrollBoth(6.0, 7.0), Step::ScrollBoth(-2.0, 3.0)];
    for (second, moved) in [(Second::Beside, 2), (Second::Inside, 2)] {
        let look = Look { second, ..plain() };
        assert_eq!(run(&look, 1.0, 1, &both), moved, "{second:?}");
    }
}

#[test]
fn a_frame_that_was_never_drawn_or_another_background_moves_nothing() {
    let look = plain();
    let script = [Step::Scroll(9.0), Step::Skip(9.0), Step::Scroll(9.0)];
    assert_eq!(run(&look, 1.0, 1, &script), 1);
    let script = [Step::ScrollAnd(
        9.0,
        Box::new(Step::Clear(ColorScheme::Dark)),
    )];
    assert_eq!(run(&look, 1.0, 1, &script), 0);
}

#[test]
fn rows_at_fractional_edges_match_at_a_fractional_scale() {
    for row in [16.4, 15.2, 17.0] {
        let look = Look {
            at: (33.3, 4.5),
            row,
            rows: 7,
            view: Some(Color::rgba(30, 60, 200, 90)),
            ..plain()
        };
        for scale in [1.1, 1.25, 1.5] {
            run(&look, scale, 1, &scrolls(&[8.0, 4.0, 11.0, -4.0, 0.8]));
        }
    }
}

#[test]
fn text_without_a_box_matches_after_a_fractional_scroll() {
    let look = Look { rows: 8, ..plain() };
    run(&look, 1.0, 1, &scrolls(&[7.5, 3.25, -5.5, 0.75, 0.5, -9.4]));
    assert_eq!(run(&look, 1.0, 1, &scrolls(&[7.0, 3.0])), 2);
}

#[test]
fn a_faded_sheet_over_shadows_keeps_them_in_place() {
    let look = Look {
        rows: 2,
        over: Over::FadedSheet,
        ..plain()
    };
    run(&look, 1.0, 1, &scrolls(&[7.0, 3.0, -4.0, 9.0]));
}

#[test]
fn content_that_goes_away_between_two_scrolls_leaves_nothing_behind() {
    let script = [
        Step::ScrollTwice(5.0, 6.0),
        Step::ScrollTwice(4.0, 3.0),
        Step::ScrollTwice(-9.0, 2.0),
    ];
    run(&plain(), 1.0, 1, &script);
}

#[test]
fn a_surface_that_missed_a_frame_is_whole_after_the_next_ones() {
    let (mut app, controls) = app(&plain(), 1.0);
    let mut targets = Targets::new(&app, 1);
    targets.kept.render(&app.frame());
    controls.outer.set(40.0);
    app.frame();
    controls.row.set(Color::rgb(9, 9, 200));
    targets.kept.render(&app.frame());
    controls.outer.set(47.0);
    targets.draw(&app.frame());
}

#[test]
fn rows_whose_edges_round_apart_are_drawn_again() {
    let look = Look {
        at: (4.0, 4.5),
        ..plain()
    };
    run(&look, 1.1, 1, &scrolls(&[0.0, 10.0, -10.0]));
}

#[test]
fn a_header_that_moves_over_a_nested_view_leaves_no_copy() {
    let look = Look {
        at: (4.0, 4.0),
        row: 16.4,
        second: Second::Inside,
        over: Over::Header(Color::rgb(250, 240, 200)),
        ..plain()
    };
    let script = [
        Step::Scroll(9.0),
        Step::Scroll(-11.0),
        Step::Nudge(7.0),
        Step::ScrollAnd(6.0, Box::new(Step::Nudge(0.0))),
        Step::ScrollBoth(6.0, 0.0),
    ];
    run(&look, 1.5, 1, &script);
}

#[test]
fn a_nested_view_that_comes_into_view_scrolls_without_a_stale_row() {
    let look = Look {
        second: Second::Inside,
        ..plain()
    };
    for both in [(-6.0, -5.0), (-6.0, 5.0), (6.0, -5.0), (-9.0, -9.0)] {
        let script = [Step::ScrollTo(70.0), Step::ScrollBoth(both.0, both.1)];
        run(&look, 1.0, 1, &script);
    }
}

#[test]
fn two_buffers_that_take_turns_move_pixels_too() {
    let look = plain();
    for by in [
        [6.0, 6.0, 6.0, 6.0],
        [6.0, -6.0, 6.0, -6.0],
        [3.0, 11.0, -4.0, 9.0],
    ] {
        let copied = run_all(&look, 1.0, 2, &scrolls(&by)).1;
        assert!(copied >= 3, "{by:?}: {copied}");
        assert_eq!(run_all(&look, 1.0, 3, &scrolls(&by)).1, 0);
    }
}

#[test]
fn an_older_buffer_matches_when_only_one_of_two_frames_scrolls() {
    let recolor = || Box::new(Step::Recolor(9));
    let script = [
        Step::Scroll(6.0),
        Step::Recolor(200),
        Step::Scroll(-7.0),
        Step::Scroll(5.0),
        Step::ToggleOver,
        Step::ScrollAnd(4.0, Box::new(Step::ToggleOver)),
        Step::ScrollAnd(4.0, Box::new(Step::Nudge(3.0))),
        Step::Nudge(3.0),
        Step::Scroll(8.0),
        Step::ScrollAnd(-3.0, recolor()),
        Step::Rest,
        Step::Scroll(6.0),
        Step::Scroll(6.0),
        Step::Scroll(0.3),
        Step::Scroll(7.0),
    ];
    for over in [
        Over::Nothing,
        Over::Header(Color::rgba(30, 60, 200, 90)),
        Over::Rounded(Color::rgba(200, 0, 0, 200)),
        Over::Shadowed,
    ] {
        for second in [Second::None, Second::Inside, Second::Beside] {
            let look = Look {
                over,
                second,
                ..plain()
            };
            let copied = run_all(&look, 1.0, 2, &script).1;
            assert!(copied >= 3, "{over:?} {second:?}: {copied}");
        }
    }
}

#[test]
fn a_frame_that_a_window_never_showed_leaves_no_stale_pixel_in_two_buffers() {
    for lost in [Step::Skip(5.0), Step::Fail(5.0)] {
        let mut script = scrolls(&[6.0, 6.0]);
        script.push(lost);
        script.extend(scrolls(&[6.0, 6.0, 6.0, 6.0, 6.0]));
        assert!(run_all(&plain(), 1.0, 2, &script).1 >= 3);
    }
}
