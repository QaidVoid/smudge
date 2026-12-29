//! The fixed scenes the benchmark measures.
//!
//! A scene is a tree of panels plus a driver that advances it by frame index.
//! A window run mounts once, so a scene whose state outlives a repeat resets
//! it at the start of the next, or documents the exception when the state is
//! not the driver's to reset.
//! The driver's step runs before the frame and receives the app, so the
//! scenes that script input deliver it through the same
//! [`App::handle_event`](smudge_core::app::App::handle_event) path a real
//! event takes. Variation comes from a small xorshift generator seeded per
//! scene, so no random-number dependency is needed.

#[cfg(feature = "images")]
mod photos;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use smudge_core::app::App;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers, PointerButton};
use smudge_core::path::{Path, Stroke};
use smudge_core::reactive::{self, RwSignal, prelude::*};
use smudge_core::style::{Align, Edges, FontFamilies, FontFamily, Length, Shadow, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorToken;
use smudge_core::widget::{Panel, panel};
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown, markdown_blocks};
use smudge_text::{LabelExt, TextInputExt, TextSystem, label, text_area, text_input};
use smudge_widgets::chart::{LiveSeries, live_line};
use smudge_widgets::{
    ScrollExt, canvas, checkbox, collapsible, column, number_field, progress, radio_group, row,
    scroll, slider, spinner, switch, virtual_list, virtual_list_keyed,
};

/// The columns and rows that set the wrapped grid's dimensions.
const GRID: (usize, usize) = (30, 20);

/// The boxes the grid holds.
const BOXES: usize = GRID.0 * GRID.1;

/// The side of one box in logical pixels.
const BOX_SIZE: f32 = 38.0;

/// The space between adjacent boxes in logical pixels.
const GAP: f32 = 2.0;

/// The width of the box grid in logical pixels, so it wraps after
/// [`GRID`]'s column count whatever the viewport.
const GRID_WIDTH: f32 = GRID.0 as f32 * BOX_SIZE + (GRID.0 - 1) as f32 * GAP;

/// The size of the animated box of the counter scene, in logical pixels.
const COUNTER_SIZE: (f32, f32) = (80.0, 24.0);

/// The variation seed of each scene, reused as the base of its per-frame
/// seeds.
const S1_SEED: u64 = 0x5EED_0001;
const S2_SEED: u64 = 0x5EED_0002;
const S3_SEED: u64 = 0x5EED_0003;
const S5_SEED: u64 = 0x5EED_0005;
const S7_SEED: u64 = 0x5EED_0007;
const S8_SEED: u64 = 0x5EED_0008;
const S15_SEED: u64 = 0x5EED_0015;
const S16_SEED: u64 = 0x5EED_0016;
const S25_SEED: u64 = 0x5EED_0025;

/// How many bars the plot under the crosshair has.
const CROSSHAIR_BARS: usize = 64;

const SCATTERED_WIDTH: u64 = 1920;
const SCATTERED_HEIGHT: u64 = 1080;
const SCATTERED_SIDE: u64 = 20;
const SCATTERED_GROUPS: usize = 10;
const SCATTERED_CHANGES: usize = 50;
const SCATTERED_COLORS: [Color; 2] = [Color::rgb(84, 152, 220), Color::rgb(224, 140, 72)];

/// The shared scene viewport, in logical pixels.
const VIEWPORT: (f32, f32) = (1280.0, 800.0);

/// How many labels each label grid holds.
const LABELS: usize = 300;

/// The number of rows in the settings form.
const SETTINGS_ROWS: u64 = 50;

/// The height of a settings row in logical pixels.
const SETTINGS_ROW_HEIGHT: f32 = 40.0;

/// How often the pointer moves to the next settings row.
const SETTINGS_HOVER_FRAMES: u64 = 10;

/// How many rows the scroll scene's content holds.
const SCROLL_ROWS: usize = 1000;

/// How many rows the long scroll scene mounts.
const LONG_SCROLL_ROWS: usize = 20_000;

/// How many lines the text scroll scene shows.
const TEXT_SCROLL_LINES: usize = 2000;

/// How many rows the fixed list scene's list holds.
const LIST_ROWS: usize = 100_000;

/// How many rows the keyed list scene's list holds.
const KEYED_ROWS: usize = 100_000;

/// The height the keyed list scene's index starts from, about the seeded
/// average row height.
const KEYED_ESTIMATE: f32 = 110.0;

/// How far one wheel event of the keyed list scene scrolls, about the seeded
/// average row height, so the window shifts about one row per frame.
const KEYED_WHEEL_STEP: f32 = 110.0;

/// How many frames one direction of the keyed list scene's wheel script
/// lasts.
const KEYED_SWEEP_FRAMES: u64 = 150;

/// How many frames the keyed list scene appends a row per frame, after its
/// two sweeps.
const KEYED_APPEND_FRAMES: u64 = 150;

/// The tallest height a seeded row of the keyed list scene can have.
const KEYED_MAX_ROW_HEIGHT: f32 = 200.0;

/// The height of one row of the scroll scene and one row of the fixed list
/// scene, in logical pixels.
const ROW_HEIGHT: f32 = 24.0;

/// How many frames one direction of the scroll scene's wheel script lasts.
const SWEEP_FRAMES: u64 = 50;

/// How far one wheel event of the scroll scene scrolls, in logical pixels.
const WHEEL_STEP: f32 = 48.0;

/// The size and position of the text field of the input scene.
const FIELD_SIZE: (f32, f32) = (480.0, 36.0);

/// Where the input scene clicks to focus its field, in logical pixels.
const FIELD_POINT: Point = Point { x: 40.0, y: 40.0 };

/// The color of the caret while the caret scene shows it.
const CARET_INK: Color = Color::rgb(230, 232, 238);

/// The size of the text area that takes the typing of one line.
const AREA_SIZE: (f32, f32) = (1200.0, 300.0);

/// Where the text area scene clicks to put its caret at the end of a line.
const AREA_POINT: Point = Point {
    x: 1200.0,
    y: 140.0,
};

/// How many letters the text area scene types before it takes them back.
const AREA_RUN: u64 = 60;

/// The side of the spinner of the corner scene, in logical pixels.
const SPINNER_SIDE: f32 = 32.0;

/// How many lines the long text scrolls in one direction.
const LONG_TEXT_SWEEP: u64 = 400;

/// Sets the color of one animated part of a scene.
type SetColor = Box<dyn Fn(Color)>;

/// Sets the text of one animated label of a scene.
type SetText = Box<dyn Fn(String)>;

/// The state one mounted scene drives.
///
/// The setters are the signals' write ends, in the order the scene mounted
/// them. [`Scene::step`] writes the values the current frame needs.
pub(crate) struct Driver {
    /// The number of steps before each repeat's measurements.
    warmup: u64,
    /// The ink and shadow switches of the large static tree.
    display_list: Option<DisplayListScene>,
    /// The grid of photos, once it mounted.
    #[cfg(feature = "images")]
    photos: Option<photos::Photos>,
    /// Where the crosshair of the plot is, once it mounted.
    crosshair: Option<RwSignal<Point>>,
    /// The samples of the live chart, once it mounted.
    chart: Option<LiveSeries>,
    /// The write ends of the animated colors, in mount order.
    colors: Vec<SetColor>,
    /// The write ends of the animated texts, in mount order.
    texts: Vec<SetText>,
    /// The clock time the last scripted event was injected at, for the
    /// latency record of the input and transcript scenes.
    injected_at: Option<Instant>,
    /// The signals the keyed list scene writes, once it mounted.
    keyed: Option<KeyedScene>,
    /// The document the transcript scene grows, once it mounted.
    transcript: Option<TranscriptScene>,
    /// The open code block the code-streaming scene grows.
    code: Option<CodeScene>,
    /// The volume signal of the first slider in the settings form.
    settings_volume: Option<RwSignal<f64>>,
    /// The width of the form that is resized.
    form_width: Option<RwSignal<f32>>,
    /// The entries the agent transcript scene grows, once it mounted.
    agent: Option<AgentScene>,
    /// Whether each group of scattered boxes shows its alternate color.
    scattered_alternate: [bool; SCATTERED_GROUPS],
}

/// How many samples the live chart shows, which are ten seconds of them.
const CHART_SAMPLES: u64 = 600;

/// The paint switches of the large static tree.
struct DisplayListScene {
    alternate_ink: RwSignal<bool>,
    shadow: RwSignal<bool>,
}

/// One entry of the agent transcript scene.
#[derive(Clone)]
enum AgentEntry {
    /// A reply rendered from its own markdown source.
    Reply(MarkdownSource),
    /// A tool card: a header row and the tool's open output.
    Tool,
    /// A diff of [`AGENT_DIFF_ROWS`] truncated rows.
    Diff,
}

/// The state the agent transcript scene's driver writes.
struct AgentScene {
    /// The entries the list shows, keyed by their index.
    entries: RwSignal<Rc<[(u64, AgentEntry)]>>,
    /// Whether the list follows its end.
    following: RwSignal<bool>,
    /// The entries every repeat starts from.
    original: Rc<[(u64, AgentEntry)]>,
    /// The source of the last initial reply, which the first frames grow.
    last_reply: MarkdownSource,
    /// The text the last initial reply starts every repeat with.
    last_reply_text: String,
}

/// The state the transcript scene's driver writes.
struct TranscriptScene {
    /// The document the view shows.
    source: MarkdownSource,
    /// The seeded blocks the transcript grows to, each ending in a blank
    /// line.
    blocks: Vec<String>,
}

/// The state the code-streaming scene resets at each repeat.
struct CodeScene {
    /// The document containing the open fence.
    source: MarkdownSource,
    /// Whether the document follows the appended lines.
    following: RwSignal<bool>,
}

/// The signals the keyed list scene's driver writes.
struct KeyedScene {
    /// The items the list shows.
    items: RwSignal<Rc<[u64]>>,
    /// Whether the list follows its end.
    following: RwSignal<bool>,
    /// The items every repeat starts from.
    original: Rc<[u64]>,
}

impl Driver {
    /// Creates an empty driver.
    fn new(warmup: u32) -> Driver {
        Driver {
            warmup: u64::from(warmup),
            display_list: None,
            #[cfg(feature = "images")]
            photos: None,
            crosshair: None,
            chart: None,
            colors: Vec::new(),
            texts: Vec::new(),
            injected_at: None,
            keyed: None,
            transcript: None,
            code: None,
            settings_volume: None,
            form_width: None,
            agent: None,
            scattered_alternate: [false; SCATTERED_GROUPS],
        }
    }

    /// Records the write end of one animated color.
    fn register_color(&mut self, set_color: SetColor) {
        self.colors.push(set_color);
    }

    /// Records the write end of one animated text.
    fn register_text(&mut self, set_text: SetText) {
        self.texts.push(set_text);
    }

    /// Stamps the scripted event the step is about to inject.
    fn note_injection(&mut self) {
        self.injected_at = Some(Instant::now());
    }

    /// Returns the stamp of the injected event, and clears it.
    pub(crate) fn take_injection(&mut self) -> Option<Instant> {
        self.injected_at.take()
    }
}

/// A shared driver, so the app's build closure and the frame tick can reach
/// the same scene state.
pub(crate) type Shared = Rc<RefCell<Driver>>;

fn dispatch_measured<const N: usize>(
    driver: &Shared,
    app: &mut App,
    events: [InputEvent; N],
    now: impl FnOnce() -> Instant,
    mut dispatch: impl FnMut(&mut App, InputEvent),
) {
    let events = events.into_iter();
    let start = now();
    for event in events {
        dispatch(app, event);
    }
    driver.borrow_mut().injected_at = Some(start);
}

/// One fixed scene: how to mount it and how to advance one frame.
pub(crate) struct Scene {
    /// The key the command line selects the scene with.
    pub(crate) key: &'static str,
    /// The viewport of the scene in logical pixels.
    pub(crate) viewport: Size,
    /// Mounts the element tree and records the animated state.
    mount: fn(&mut Driver) -> Element<Panel>,
    /// Advances one frame: writes the animated state and injects any scripted
    /// event into `app`.
    step: fn(&Shared, &mut App, u64),
}

impl Scene {
    /// The scenes of the suite, in the order the protocol runs them.
    pub(crate) fn all() -> &'static [Scene] {
        SCENES
    }

    /// Returns the scene the command line key selects.
    pub(crate) fn by_key(key: &str) -> Option<&'static Scene> {
        Scene::all().iter().find(|scene| scene.key == key)
    }

    /// Mounts the scene's element tree and returns it with its driver.
    ///
    /// The returned closure creates the scene's signals, so it must run where
    /// the reactive runtime expects a build closure. Pass it to
    /// [`smudge_core::app::App::new`] or the platform's run functions as the
    /// build closure, and give the driver to the frame tick.
    pub(crate) fn mount(&self, warmup: u32) -> (impl FnOnce() -> Element<Panel>, Shared) {
        let driver: Shared = Rc::new(RefCell::new(Driver::new(warmup)));
        let fill = Rc::clone(&driver);
        let mount = self.mount;
        let build = move || (mount)(&mut fill.borrow_mut());
        (build, driver)
    }

    /// Writes the state of `frame` into the scene and injects its scripted
    /// event into `app`.
    ///
    /// The step runs before the frame, so the frame it precedes shows what
    /// it wrote. The seed and step sequence make a run reproducible.
    pub(crate) fn step(&self, driver: &Shared, app: &mut App, frame: u64) {
        (self.step)(driver, app, frame);
    }
}

/// The scenes of the suite, keyed as the command line names them.
///
/// The first scene is the raster-heavy case: 600 rounded, bordered boxes in a
/// 30 by 20 grid, and every box changes color every frame. The second is the
/// best case for damage: the same 600 boxes, static, plus one small box that
/// changes color every frame. The third is the worst case for damage: the
/// root background changes every frame and covers everything. The fourth
/// lays out and repaints 300 labels whose text changes every frame. The
/// fifth and sixth scroll long content with scripted wheel events: a
/// thousand mixed rows, and a virtual list of a hundred thousand rows. The
/// seventh scrolls a keyed list of a hundred thousand rows of seeded
/// heights, then follows its end while a row is appended every frame. The
/// eighth streams markdown into a transcript of 300, then 1,000, then 3,000
/// blocks, 20 bytes a frame. The ninth types into a focused text field, one
/// keystroke per frame. The next three vary every label's width, only the
/// labels' colors, and one label's width, respectively. The settings scene
/// changes one slider and moves hover across its rows. The next scene
/// streams 2,000 lines into one open fenced code block, 20 bytes per frame.
/// The agent transcript follows the end of a keyed list of 5,000 replies,
/// tool cards and diffs while its newest reply streams. The scattered boxes
/// scene changes the colors of 50 boxes at a time across a large surface.
/// The large static tree repaints one label and periodically adds or removes
/// a shadow before a long run of unchanged operations. The live chart gets a
/// sample in every frame. The text scroll scene moves one long text by a line
/// per frame. The long scroll view holds 20,000 mounted rows, and
/// a marker beside it changes color in every frame while the rows scroll in
/// every other one. `s30` to `s33` are the small updates of an ordinary
/// window: a caret that blinks, typing into one line of a text area, a spinner
/// in a corner, and a long text that scrolls by one line.
static SCENES: &[Scene] = &[
    Scene {
        key: "s1",
        viewport: Size {
            width: 1280.0,
            height: 800.0,
        },
        mount: mount_boxes,
        step: step_boxes,
    },
    Scene {
        key: "s2",
        viewport: Size {
            width: 1920.0,
            height: 1080.0,
        },
        mount: mount_counter,
        step: step_counter,
    },
    Scene {
        key: "s3",
        viewport: Size {
            width: 1280.0,
            height: 800.0,
        },
        mount: mount_full_change,
        step: step_full_change,
    },
    Scene {
        key: "s4",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_labels,
        step: step_labels,
    },
    Scene {
        key: "s5",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_scroll,
        step: step_scroll,
    },
    Scene {
        key: "s6",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_fixed_list,
        step: step_fixed_list,
    },
    Scene {
        key: "s7",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_keyed_list,
        step: step_keyed_list,
    },
    Scene {
        key: "s8",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_transcript,
        step: step_transcript,
    },
    Scene {
        key: "s9",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_input,
        step: step_input,
    },
    Scene {
        key: "s10",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_labels,
        step: step_label_widths,
    },
    Scene {
        key: "s11",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_label_colors,
        step: step_label_colors,
    },
    Scene {
        key: "s12",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_one_live_label,
        step: step_one_live_label,
    },
    Scene {
        key: "s13",
        viewport: Size {
            width: 640.0,
            height: SETTINGS_ROWS as f32 * SETTINGS_ROW_HEIGHT,
        },
        mount: mount_settings,
        step: step_settings,
    },
    Scene {
        key: "s14",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_code,
        step: step_code,
    },
    Scene {
        key: "s15",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_agent,
        step: step_agent,
    },
    Scene {
        key: "s16",
        viewport: Size {
            width: SCATTERED_WIDTH as f32,
            height: SCATTERED_HEIGHT as f32,
        },
        mount: mount_scattered_boxes,
        step: step_scattered_boxes,
    },
    Scene {
        key: "s17",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_large_display_list,
        step: step_large_display_list,
    },
    Scene {
        key: "s18",
        viewport: Size::new(360.0, 160.0),
        mount: mount_live_chart,
        step: step_live_chart,
    },
    Scene {
        key: "s21",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_text_scroll,
        step: step_text_scroll,
    },
    Scene {
        key: "s22",
        viewport: Size {
            width: VIEWPORT.0,
            height: VIEWPORT.1,
        },
        mount: mount_long_scroll,
        step: step_long_scroll,
    },
    Scene {
        key: "s23",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_resized_form,
        step: step_resized_form,
    },
    Scene {
        key: "s24",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_labels,
        step: step_cells,
    },
    Scene {
        key: "s26",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_dashboard,
        step: step_dashboard,
    },
    Scene {
        key: "s25",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_crosshair,
        step: step_crosshair,
    },
    Scene {
        key: "s30",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_caret,
        step: step_caret,
    },
    Scene {
        key: "s31",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_area,
        step: step_area,
    },
    Scene {
        key: "s32",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_spinner,
        step: step_spinner,
    },
    Scene {
        key: "s33",
        viewport: Size::new(VIEWPORT.0, VIEWPORT.1),
        mount: mount_long_text,
        step: step_long_text,
    },
    #[cfg(feature = "images")]
    photos::DISPLAY,
    #[cfg(feature = "images")]
    photos::PREVIEW,
];

/// Mounts a plot whose lines, bars and crosshair one canvas draws.
fn mount_crosshair(driver: &mut Driver) -> Element<Panel> {
    let at = RwSignal::new(Point::default());
    driver.crosshair = Some(at.clone());
    let mut rng = Xorshift::new(S25_SEED);
    let bars: Vec<f32> = (0..CROSSHAIR_BARS)
        .map(|_| (rng.next() % 500) as f32 + 100.0)
        .collect();
    panel().child(
        canvas(move |painter| {
            let Size { width, height } = painter.size();
            for line in 0..10 {
                let y = height * line as f32 / 10.0;
                let rect = Rect::new(0.0, y, width, y + 1.0);
                painter.fill_rect(rect, Corners::ZERO, Color::rgb(60, 60, 60));
            }
            let slot = width / bars.len() as f32;
            for (index, bar) in bars.iter().enumerate() {
                let x = slot * index as f32;
                let rect = Rect::new(x + 2.0, height - bar, x + slot - 2.0, height);
                painter.fill_rect(rect, Corners::all(3.0), Color::rgb(84, 152, 220));
            }
            let point = |(index, bar): (usize, &f32)| Point {
                x: slot * (index as f32 + 0.5),
                y: height - bar - 40.0,
            };
            let line = Path::polyline(bars.iter().enumerate().map(point));
            painter.stroke(&line, Stroke::new(2.0, Color::rgb(224, 140, 72)));
            let Point { x, y } = at.get();
            for rect in [
                Rect::new(x, 0.0, x + 1.0, height),
                Rect::new(0.0, y, width, y + 1.0),
            ] {
                painter.fill_rect(rect, Corners::ZERO, Color::WHITE);
            }
        })
        .grow(1.0),
    )
}

/// Moves the crosshair over the plot, as a pointer that crosses it would.
fn step_crosshair(driver: &Shared, _app: &mut App, frame: u64) {
    let driver = driver.borrow();
    let at = driver.crosshair.as_ref().expect("the plot mounted");
    at.set(Point {
        x: ((frame * 7) % VIEWPORT.0 as u64) as f32,
        y: ((frame * 3) % VIEWPORT.1 as u64) as f32,
    });
}

/// Mounts the animated box grid of the first scene.
fn mount_boxes(driver: &mut Driver) -> Element<Panel> {
    let mut rng = Xorshift::new(S1_SEED);
    let mut grid = box_grid();
    for _ in 0..BOXES {
        let (color, set_color) = reactive::signal_local(rng.color());
        driver.register_color(Box::new(move |color| set_color.set(color)));
        grid = grid.child(bordered_box().background(move || color.get().into()));
    }
    panel().align_items(Align::Start).child(grid)
}

/// Writes one fresh color to every box of the first scene.
fn step_boxes(driver: &Shared, _app: &mut App, frame: u64) {
    let mut rng = Xorshift::new(frame_seed(S1_SEED, frame));
    let driver = &mut *driver.borrow_mut();
    for set_color in &driver.colors {
        set_color(rng.color());
    }
}

/// Places nonoverlapping boxes in a seeded order independent of frame timing.
fn mount_scattered_boxes(driver: &mut Driver) -> Element<Panel> {
    let mut rng = Xorshift::new(S16_SEED);
    let count = SCATTERED_GROUPS * SCATTERED_CHANGES;
    let mut placed = Vec::with_capacity(count);
    let mut root = panel();
    let side = SCATTERED_SIDE as f32;
    while placed.len() < count {
        let x = (rng.next() % (SCATTERED_WIDTH - SCATTERED_SIDE + 1)) as f32;
        let y = (rng.next() % (SCATTERED_HEIGHT - SCATTERED_SIDE + 1)) as f32;
        let rect = Rect::new(x, y, x + side, y + side);
        if placed
            .iter()
            .any(|&other| !rect.intersect(other).is_empty())
        {
            continue;
        }
        placed.push(rect);
        let (color, set_color) = reactive::signal_local(SCATTERED_COLORS[0]);
        driver.register_color(Box::new(move |color| set_color.set(color)));
        root = root.child(
            panel()
                .absolute()
                .inset(Edges {
                    top: px(y),
                    right: Length::Auto,
                    bottom: Length::Auto,
                    left: px(x),
                })
                .width(px(side))
                .height(px(side))
                .background(move || color.get().into()),
        );
    }
    root
}

/// Cycles through groups in seeded placement order. Window repeats keep
/// each group's current color so even the first step changes only one group.
fn step_scattered_boxes(driver: &Shared, _app: &mut App, frame: u64) {
    let mut driver = driver.borrow_mut();
    let group = (frame % SCATTERED_GROUPS as u64) as usize;
    let alternate = &mut driver.scattered_alternate[group];
    *alternate = !*alternate;
    let color = SCATTERED_COLORS[usize::from(*alternate)];
    let start = group * SCATTERED_CHANGES;
    for set_color in &driver.colors[start..start + SCATTERED_CHANGES] {
        set_color(color);
    }
}

/// Mounts the static box grid and the animated counter box of the second
/// scene.
fn mount_counter(driver: &mut Driver) -> Element<Panel> {
    let mut rng = Xorshift::new(S2_SEED);
    let mut grid = box_grid();
    for _ in 0..BOXES {
        grid = grid.child(bordered_box().background(rng.color()));
    }
    let (color, set_color) = reactive::signal_local(rng.color());
    driver.register_color(Box::new(move |color| set_color.set(color)));
    let counter = bordered_box()
        .width(px(COUNTER_SIZE.0))
        .height(px(COUNTER_SIZE.1))
        .background(move || color.get().into());
    panel()
        .align_items(Align::Start)
        .column()
        .gap(Size {
            width: 0.0,
            height: 16.0,
        })
        .child(counter)
        .child(grid)
}

/// Writes one fresh color to the counter box of the second scene.
fn step_counter(driver: &Shared, _app: &mut App, frame: u64) {
    let mut rng = Xorshift::new(frame_seed(S2_SEED, frame));
    let driver = driver.borrow_mut();
    if let Some(set_color) = driver.colors.first() {
        set_color(rng.color());
    }
}

/// Mounts the scene whose root background covers everything and changes every
/// frame.
fn mount_full_change(driver: &mut Driver) -> Element<Panel> {
    let (color, set_color) = reactive::signal_local(Xorshift::new(S3_SEED).color());
    driver.register_color(Box::new(move |color| set_color.set(color)));
    panel().background(move || color.get().into())
}

/// Writes one fresh color to the root background of the third scene.
fn step_full_change(driver: &Shared, _app: &mut App, frame: u64) {
    let mut rng = Xorshift::new(frame_seed(S3_SEED, frame));
    let driver = driver.borrow_mut();
    if let Some(set_color) = driver.colors.first() {
        set_color(rng.color());
    }
}

/// Mounts the wrapped label grid of the text scene.
fn mount_labels(driver: &mut Driver) -> Element<Panel> {
    let mut grid = box_grid();
    for _ in 0..LABELS {
        let (text, set_text) = reactive::signal_local(String::new());
        driver.register_text(Box::new(move |text| set_text.set(text)));
        grid = grid.child(label(move || text.get()));
    }
    panel().align_items(Align::Start).child(grid)
}

/// Writes one fresh text into every label of the text scene.
fn step_labels(driver: &Shared, _app: &mut App, frame: u64) {
    let driver = &mut *driver.borrow_mut();
    for (index, set_text) in driver.texts.iter().enumerate() {
        set_text(label_text(index, frame));
    }
}

/// Returns the text of one label of the text scene at one frame.
fn label_text(index: usize, frame: u64) -> String {
    format!("Label {index:03} frame {frame:05}")
}

/// Gives each label new text that changes both its width and the grid's wrap.
fn step_label_widths(driver: &Shared, _app: &mut App, frame: u64) {
    for (index, set_text) in driver.borrow().texts.iter().enumerate() {
        set_text(reflow_label_text(index, frame));
    }
}

/// Uses narrow and wide prefixes of the same length to reflow the grid
/// without changing the font or the prefix's character count.
fn reflow_label_text(index: usize, frame: u64) -> String {
    let prefix = if frame.is_multiple_of(2) {
        "iiiii"
    } else {
        "WWWWW"
    };
    format!("{prefix} {index:03} frame {frame:05}")
}

/// Mounts the label grid with constant text and a bound color per label.
fn mount_label_colors(driver: &mut Driver) -> Element<Panel> {
    let mut grid = box_grid();
    for index in 0..LABELS {
        let (color, set_color) = reactive::signal_local(label_color(1));
        driver.register_color(Box::new(move |color| set_color.set(color)));
        grid = grid.child(label(label_text(index, 0)).text_color(move || color.get().into()));
    }
    panel().align_items(Align::Start).child(grid)
}

/// Updates the ink color without invalidating text layout.
fn step_label_colors(driver: &Shared, _app: &mut App, frame: u64) {
    let color = label_color(frame);
    for set_color in &driver.borrow().colors {
        set_color(color);
    }
}

/// Alternates two colors that remain visible against the dark background.
fn label_color(frame: u64) -> Color {
    if frame.is_multiple_of(2) {
        Color::rgb(120, 180, 255)
    } else {
        Color::rgb(255, 180, 120)
    }
}

/// Mounts the grid with one changing label and otherwise constant text.
fn mount_one_live_label(driver: &mut Driver) -> Element<Panel> {
    let (text, set_text) = reactive::signal_local(label_text(0, 0));
    driver.register_text(Box::new(move |text| set_text.set(text)));
    let mut grid = box_grid().child(label(move || text.get()));
    for index in 1..LABELS {
        grid = grid.child(label(label_text(index, 0)));
    }
    panel().align_items(Align::Start).child(grid)
}

/// Reflows the first row by changing just its first label's width.
fn step_one_live_label(driver: &Shared, _app: &mut App, frame: u64) {
    if let Some(set_text) = driver.borrow().texts.first() {
        set_text(reflow_label_text(0, frame));
    }
}

/// Mounts the scroll scene: a thousand mixed rows in a scroll view.
fn mount_scroll(_driver: &mut Driver) -> Element<Panel> {
    panel().child(
        scroll(mixed_rows(SCROLL_ROWS))
            .width(px(VIEWPORT.0))
            .height(px(VIEWPORT.1)),
    )
}

/// Returns a column of `rows` rows of a colored box and a label.
fn mixed_rows(rows: usize) -> Element<Panel> {
    let mut rng = Xorshift::new(S5_SEED);
    let mut list = column();
    for index in 0..rows {
        list = list.child(
            row()
                .gap(Size {
                    width: 12.0,
                    height: 0.0,
                })
                .height(px(ROW_HEIGHT))
                .align_items(Align::Center)
                .child(
                    panel()
                        .width(px(24.0))
                        .height(px(24.0))
                        .corner_radius(6.0)
                        .background(rng.color()),
                )
                .child(label(format!("Row {index}"))),
        );
    }
    list
}

/// Mounts the text scroll scene: one text of two thousand lines in a scroll
/// view.
fn mount_text_scroll(_driver: &mut Driver) -> Element<Panel> {
    let mut rng = Xorshift::new(S5_SEED);
    let lines: Vec<String> = (0..TEXT_SCROLL_LINES)
        .map(|line| {
            let words = 6 + rng.next() % 12;
            let words = (0..words).map(|_| TRANSCRIPT_WORDS[(rng.next() % 16) as usize]);
            format!("{line:04} {}", words.collect::<Vec<_>>().join(" "))
        })
        .collect();
    panel().child(
        scroll(
            label(lines.join("\n"))
                .font_size(16.0)
                .line_height(ROW_HEIGHT / 16.0),
        )
        .width(px(VIEWPORT.0))
        .height(px(VIEWPORT.1)),
    )
}

/// Scrolls the text one line down in every frame.
fn step_text_scroll(driver: &Shared, app: &mut App, frame: u64) {
    if frame == 0 {
        start_scroll_repeat(app, TEXT_SCROLL_LINES as f32 * ROW_HEIGHT);
    }
    dispatch_measured(
        driver,
        app,
        [InputEvent::Wheel {
            delta: Point {
                x: 0.0,
                y: ROW_HEIGHT,
            },
        }],
        Instant::now,
        App::handle_event,
    );
}

/// Mounts the long scroll scene: twenty thousand mixed rows, all of them
/// mounted, and a marker over the end of the view.
fn mount_long_scroll(driver: &mut Driver) -> Element<Panel> {
    let (color, set_color) = reactive::signal_local(SCATTERED_COLORS[0]);
    driver.register_color(Box::new(move |color| set_color.set(color)));
    panel()
        .child(
            scroll(mixed_rows(LONG_SCROLL_ROWS))
                .width(px(VIEWPORT.0))
                .height(px(VIEWPORT.1)),
        )
        .child(
            panel()
                .absolute()
                .inset(display_list_inset(VIEWPORT.0 - 40.0, 8.0))
                .width(px(16.0))
                .height(px(16.0))
                .background(move || color.get().into()),
        )
}

/// Changes the marker, and scrolls the rows in every even frame.
fn step_long_scroll(driver: &Shared, app: &mut App, frame: u64) {
    driver.borrow().colors[0](SCATTERED_COLORS[(frame % 2) as usize]);
    if frame.is_multiple_of(2) {
        step_scroll(driver, app, frame / 2);
    }
}

/// Scrolls the scroll scene with one scripted wheel event per frame.
///
/// The script scrolls down for [`SWEEP_FRAMES`] frames and back up for the
/// same, from the top at the start of every repeat.
fn step_scroll(driver: &Shared, app: &mut App, frame: u64) {
    step_scroll_with(driver, app, frame, Instant::now, App::handle_event);
}

fn step_scroll_with(
    driver: &Shared,
    app: &mut App,
    frame: u64,
    now: impl FnOnce() -> Instant,
    mut dispatch: impl FnMut(&mut App, InputEvent),
) {
    if frame == 0 {
        for event in scroll_repeat_events(SCROLL_ROWS as f32 * ROW_HEIGHT) {
            dispatch(app, event);
        }
    }
    let down = (frame / SWEEP_FRAMES).is_multiple_of(2);
    let delta = if down { WHEEL_STEP } else { -WHEEL_STEP };
    dispatch_measured(
        driver,
        app,
        [InputEvent::Wheel {
            delta: Point { x: 0.0, y: delta },
        }],
        now,
        dispatch,
    );
}

/// Mounts the fixed list scene: a hundred thousand rows of one height.
fn mount_fixed_list(_driver: &mut Driver) -> Element<Panel> {
    panel().child(
        virtual_list(
            move || LIST_ROWS,
            ROW_HEIGHT,
            |index| label(format!("Item {index:06}")),
        )
        .width(px(VIEWPORT.0))
        .height(px(VIEWPORT.1)),
    )
}

/// Scrolls the fixed list scene one row height per frame.
fn step_fixed_list(_driver: &Shared, app: &mut App, frame: u64) {
    if frame == 0 {
        start_scroll_repeat(app, LIST_ROWS as f32 * ROW_HEIGHT);
    }
    app.handle_event(InputEvent::Wheel {
        delta: Point {
            x: 0.0,
            y: ROW_HEIGHT,
        },
    });
}

/// Mounts the keyed list scene: a hundred thousand rows of seeded heights,
/// in a list that follows its end while the driver says so.
///
/// The items sit in a signal the driver writes. Between appends the closure
/// that reads them hands back the same `Rc`, so the list skips walking it.
///
/// A window run mounts once, so its first repeat carries the rows' first
/// measurements and the later repeats reuse them; headless repeats mount
/// fresh and measure identical work.
fn mount_keyed_list(driver: &mut Driver) -> Element<Panel> {
    let heights: Rc<[f32]> = keyed_heights().into();
    let original: Rc<[u64]> = (0..KEYED_ROWS as u64).collect();
    let items = RwSignal::new(Rc::clone(&original));
    let following = RwSignal::new(false);
    driver.keyed = Some(KeyedScene {
        items: items.clone(),
        following: following.clone(),
        original,
    });
    panel().child(
        virtual_list_keyed(
            move || items.get(),
            |item| *item,
            KEYED_ESTIMATE,
            move |item| {
                panel()
                    .height(px(heights[*item as usize]))
                    .child(label(format!("Item {item:06}")))
            },
        )
        .follow_end(following)
        .width(px(VIEWPORT.0))
        .height(px(VIEWPORT.1)),
    )
}

/// Drives the keyed list scene: a sweep down, the same sweep up, then an
/// append phase.
///
/// One repeat starts from the original items at the top, sweeps down for
/// [`KEYED_SWEEP_FRAMES`] frames and up for as many, then follows the end
/// while it appends one row per frame for [`KEYED_APPEND_FRAMES`] frames.
/// The new items are built here, before the frame, so the frame's time is
/// the list's alone. Frames past the append phase change nothing.
fn step_keyed_list(driver: &Shared, app: &mut App, frame: u64) {
    let driver = driver.borrow();
    let scene = driver
        .keyed
        .as_ref()
        .expect("the keyed list scene mounted before its first step");
    let sweeps = 2 * KEYED_SWEEP_FRAMES;
    if frame == 0 {
        scene.following.set(false);
        if !Rc::ptr_eq(&scene.items.read(Rc::clone), &scene.original) {
            scene.items.set(Rc::clone(&scene.original));
        }
        // The tallest seeded row bounds the content height, so this rewind
        // passes the top from anywhere in the list.
        start_scroll_repeat(app, KEYED_ROWS as f32 * KEYED_MAX_ROW_HEIGHT);
    }
    if frame < sweeps {
        let down = (frame / KEYED_SWEEP_FRAMES).is_multiple_of(2);
        let delta = if down {
            KEYED_WHEEL_STEP
        } else {
            -KEYED_WHEEL_STEP
        };
        app.handle_event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: delta },
        });
    } else if frame < sweeps + KEYED_APPEND_FRAMES {
        if frame == sweeps {
            scene.following.set(true);
        }
        let next = scene.items.read(|items| {
            let mut next = Vec::with_capacity(items.len() + 1);
            next.extend_from_slice(items);
            next.push(items.len() as u64);
            Rc::<[u64]>::from(next)
        });
        scene.items.set(next);
    }
}

/// The seeded height of every row of the keyed list scene, between 20 and
/// 200, the rows its append phase adds included.
fn keyed_heights() -> Vec<f32> {
    let mut rng = Xorshift::new(S7_SEED);
    (0..KEYED_ROWS + KEYED_APPEND_FRAMES as usize)
        .map(|_| 20.0 + (rng.next() % 181) as f32)
        .collect()
}

/// Starts one repeat of a scrolling scene by rewinding `distance` pixels.
///
/// It places the pointer over the view, because a wheel event goes to the
/// chain under the pointer, and scrolls back past the top. A window run
/// mounts once, so without the rewind a repeat would start where the last
/// one ended and show other rows.
fn start_scroll_repeat(app: &mut App, distance: f32) {
    for event in scroll_repeat_events(distance) {
        app.handle_event(event);
    }
}

fn scroll_repeat_events(distance: f32) -> [InputEvent; 2] {
    [
        InputEvent::pointer_moved(Point {
            x: VIEWPORT.0 / 2.0,
            y: VIEWPORT.1 / 2.0,
        }),
        InputEvent::Wheel {
            delta: Point {
                x: 0.0,
                y: -distance,
            },
        },
    ]
}

/// The transcript length, in blocks, of each phase of the transcript scene.
const TRANSCRIPT_BLOCKS: [usize; 3] = [300, 1_000, 3_000];

/// How many frames each phase of the transcript scene lasts, so that with
/// the default warmup a run of 420 frames measures all three.
const TRANSCRIPT_PHASE_FRAMES: u64 = 150;

/// The bytes each frame of the transcript scene appends.
const TRANSCRIPT_APPEND: usize = 20;

/// How many appends a streamed paragraph takes before the next one starts.
const TRANSCRIPT_PARAGRAPH: u64 = 10;

/// The words the transcript scene writes with.
const TRANSCRIPT_WORDS: [&str; 16] = [
    "the", "list", "follows", "its", "end", "while", "a", "reply", "streams", "into", "blocks",
    "that", "close", "and", "keep", "layout",
];

/// Mounts the transcript scene: a markdown view following the end of a
/// seeded transcript of [`TRANSCRIPT_BLOCKS`]'s first length.
fn mount_transcript(driver: &mut Driver) -> Element<Panel> {
    let blocks = transcript_blocks();
    let source = MarkdownSource::new();
    source.push(&blocks[..TRANSCRIPT_BLOCKS[0]].concat());
    let shown = source.clone();
    driver.transcript = Some(TranscriptScene { source, blocks });
    panel().child(
        markdown(
            &shown,
            MarkdownOptions::default().follow_end(RwSignal::new(true)),
        )
        .width(px(VIEWPORT.0))
        .height(px(VIEWPORT.1)),
    )
}

/// Drives the transcript scene.
///
/// Each phase lasts [`TRANSCRIPT_PHASE_FRAMES`] frames. A phase opens by
/// growing the transcript to its length of [`TRANSCRIPT_BLOCKS`] in one push,
/// which costs that one frame, and every other frame appends
/// [`TRANSCRIPT_APPEND`] bytes to the streamed paragraph at the end, which
/// ends every [`TRANSCRIPT_PARAGRAPH`] appends so the next one opens. One
/// repeat starts again from the first length. Frames past the last phase
/// keep appending.
fn step_transcript(driver: &Shared, _app: &mut App, frame: u64) {
    let (source, pushes) = {
        let driver = driver.borrow();
        let scene = driver
            .transcript
            .as_ref()
            .expect("the transcript scene mounted before its first step");
        (scene.source.clone(), transcript_pushes(scene, frame))
    };
    if frame == 0 {
        source.clear();
    }
    // The stamp precedes the pushes, so the latency covers the parse they
    // run as well as the frame that shows it.
    driver.borrow_mut().note_injection();
    for text in &pushes {
        source.push(text);
    }
}

/// The text the transcript scene pushes at `frame`: the first phase's blocks
/// at frame 0, the next phase's blocks where a phase starts, and otherwise
/// one streamed chunk, which ends its paragraph every tenth frame.
fn transcript_pushes(scene: &TranscriptScene, frame: u64) -> Vec<String> {
    let phase = (frame / TRANSCRIPT_PHASE_FRAMES) as usize;
    if frame == 0 {
        return vec![scene.blocks[..TRANSCRIPT_BLOCKS[0]].concat()];
    }
    if frame.is_multiple_of(TRANSCRIPT_PHASE_FRAMES) && phase < TRANSCRIPT_BLOCKS.len() {
        let grown = &scene.blocks[TRANSCRIPT_BLOCKS[phase - 1]..TRANSCRIPT_BLOCKS[phase]];
        return vec![String::from("\n\n"), grown.concat()];
    }
    let mut rng = Xorshift::new(frame_seed(S8_SEED, frame));
    let mut chunk = String::with_capacity(TRANSCRIPT_APPEND + 2);
    while chunk.len() < TRANSCRIPT_APPEND {
        chunk.push_str(TRANSCRIPT_WORDS[(rng.next() % 16) as usize]);
        chunk.push(' ');
    }
    chunk.truncate(TRANSCRIPT_APPEND);
    if frame.is_multiple_of(TRANSCRIPT_PARAGRAPH) {
        chunk.push_str("\n\n");
    }
    vec![chunk]
}

/// The seeded blocks of the transcript scene: paragraphs, lists and code
/// fences, as many as its longest phase shows.
fn transcript_blocks() -> Vec<String> {
    let mut rng = Xorshift::new(S8_SEED);
    let words = |count: u64, rng: &mut Xorshift| {
        (0..count)
            .map(|_| TRANSCRIPT_WORDS[(rng.next() % 16) as usize])
            .collect::<Vec<_>>()
            .join(" ")
    };
    (0..TRANSCRIPT_BLOCKS[TRANSCRIPT_BLOCKS.len() - 1])
        .map(|_| match rng.next() % 4 {
            0 => {
                let items = 2 + rng.next() % 4;
                let mut list = String::new();
                for _ in 0..items {
                    let length = 3 + rng.next() % 8;
                    list.push_str(&format!("- {}\n", words(length, &mut rng)));
                }
                list.push('\n');
                list
            }
            1 => {
                let lines = 3 + rng.next() % 6;
                let mut code = String::from("```rust\n");
                for line in 0..lines {
                    code.push_str(&format!("let value_{line} = {};\n", rng.next() % 1000));
                }
                code.push_str("```\n\n");
                code
            }
            _ => {
                let length = 12 + rng.next() % 50;
                format!("{}.\n\n", words(length, &mut rng))
            }
        })
        .collect()
}

/// The number of line pushes in one code-streaming repeat.
const CODE_LINES: u64 = 2_000;

/// One ASCII code line, exactly 20 bytes including its newline.
const CODE_LINE: &str = "let value = 123456;\n";

/// Mounts an open fenced code block whose view follows appended lines.
fn mount_code(driver: &mut Driver) -> Element<Panel> {
    let source = MarkdownSource::new();
    source.push("```rust\n");
    let following = RwSignal::new(true);
    let view = markdown(
        &source,
        MarkdownOptions::default().follow_end(following.clone()),
    )
    .width(px(VIEWPORT.0))
    .height(px(VIEWPORT.1));
    driver.code = Some(CodeScene { source, following });
    panel().child(view)
}

/// Appends one line per frame, resetting the open fence before each repeat.
///
/// The injection stamp immediately precedes the line push, so latency includes
/// parsing and reactive work as well as the frame and its rasterization.
/// Steps beyond the 2,000th line neither append nor report an injection.
fn step_code(driver: &Shared, _app: &mut App, frame: u64) {
    let source = {
        let mut driver = driver.borrow_mut();
        driver.injected_at = None;
        if frame >= CODE_LINES {
            return;
        }
        let scene = driver
            .code
            .as_ref()
            .expect("the code-streaming scene mounted before its first step");
        if frame == 0 {
            scene.source.clear();
            scene.source.push("```rust\n");
            scene.following.set(true);
        }
        scene.source.clone()
    };
    driver.borrow_mut().note_injection();
    source.push(CODE_LINE);
}

/// How many entries the agent transcript starts with.
const AGENT_ENTRIES: u64 = 5_000;

/// How many frames pass between two new entries of the agent transcript.
const AGENT_ENTRY_FRAMES: u64 = 120;

/// The bytes each frame appends to the newest reply of the agent transcript.
const AGENT_APPEND: usize = 20;

/// How many lines the code block of a code reply holds.
const AGENT_CODE_LINES: u64 = 40;

/// How many output labels a tool card shows.
const AGENT_TOOL_LINES: u64 = 10;

/// How many rows a diff holds.
const AGENT_DIFF_ROWS: u64 = 30;

/// The height the agent transcript's list starts from for unmeasured rows.
const AGENT_ESTIMATE: f32 = 300.0;

/// The background of an added diff row.
const AGENT_ADDED: Color = Color::rgb(24, 56, 36);

/// The background of a removed diff row.
const AGENT_REMOVED: Color = Color::rgb(64, 28, 30);

/// The bundled COLR face that supplies emoji for the transcript benchmark.
const AGENT_COLOR_FONT: &[u8] = include_bytes!("../../smudge-test/assets/fonts/SmudgeColrTest.ttf");

/// Mounts the agent transcript scene: a keyed list of [`AGENT_ENTRIES`]
/// seeded entries that follows its end.
///
/// The entries rotate through a prose reply, a code reply, a tool card and
/// a diff. Each reply renders its own source with [`markdown_blocks`].
fn mount_agent(driver: &mut Driver) -> Element<Panel> {
    TextSystem::bundled_only().install();
    TextSystem::with(|system| {
        system
            .register_font(AGENT_COLOR_FONT)
            .expect("the benchmark color font parses");
    });
    let original: Rc<[(u64, AgentEntry)]> = (0..AGENT_ENTRIES)
        .map(|id| {
            let entry = match id % 4 {
                0 => AgentEntry::Reply(agent_source(&agent_prose(id))),
                1 => AgentEntry::Reply(agent_source(&agent_code(id))),
                2 => AgentEntry::Tool,
                _ => AgentEntry::Diff,
            };
            (id, entry)
        })
        .collect();
    let last_reply = original
        .iter()
        .rev()
        .find_map(|(_, entry)| match entry {
            AgentEntry::Reply(source) => Some(source.clone()),
            _ => None,
        })
        .expect("the initial entries hold a reply");
    let entries = RwSignal::new(Rc::clone(&original));
    let following = RwSignal::new(true);
    driver.agent = Some(AgentScene {
        entries: entries.clone(),
        following: following.clone(),
        original,
        last_reply_text: last_reply.text(),
        last_reply,
    });
    panel()
        .font_family(FontFamilies::from([
            FontFamily::named("Noto Sans"),
            FontFamily::named("Smudge COLR Test"),
        ]))
        .child(
            virtual_list_keyed(
                move || entries.get(),
                |(id, _)| *id,
                AGENT_ESTIMATE,
                |(id, entry)| match entry {
                    AgentEntry::Reply(source) => {
                        markdown_blocks(source, MarkdownOptions::default())
                    }
                    AgentEntry::Tool => agent_tool(*id),
                    AgentEntry::Diff => agent_diff(*id),
                },
            )
            .follow_end(following)
            .width(px(VIEWPORT.0))
            .height(px(VIEWPORT.1)),
        )
}

/// Drives the agent transcript scene.
///
/// Every [`AGENT_ENTRY_FRAMES`] frames, from the first, a new prose reply
/// starts, and every frame appends [`AGENT_APPEND`] seeded bytes to the
/// newest reply, which before the first new entry is the last initial
/// reply. Frame 0 restores the initial entries, the last initial reply's
/// text and following, so a window run's repeats measure the same work.
fn step_agent(driver: &Shared, _app: &mut App, frame: u64) {
    let newest = {
        let driver = driver.borrow();
        let scene = driver
            .agent
            .as_ref()
            .expect("the agent transcript scene mounted before its first step");
        if frame == 0 {
            scene.following.set(true);
            if !Rc::ptr_eq(&scene.entries.read(Rc::clone), &scene.original) {
                scene.entries.set(Rc::clone(&scene.original));
            }
            if scene.last_reply.text() != scene.last_reply_text {
                scene.last_reply.clear();
                scene.last_reply.push(&scene.last_reply_text);
            }
        }
        if frame > 0 && frame.is_multiple_of(AGENT_ENTRY_FRAMES) {
            let source = MarkdownSource::new();
            let id = AGENT_ENTRIES + frame / AGENT_ENTRY_FRAMES - 1;
            let next = scene.entries.read(|entries| {
                let mut next = Vec::with_capacity(entries.len() + 1);
                next.extend_from_slice(entries);
                next.push((id, AgentEntry::Reply(source.clone())));
                Rc::<[(u64, AgentEntry)]>::from(next)
            });
            scene.entries.set(next);
            source
        } else {
            scene.entries.read(|entries| {
                entries
                    .iter()
                    .rev()
                    .find_map(|(_, entry)| match entry {
                        AgentEntry::Reply(source) => Some(source.clone()),
                        _ => None,
                    })
                    .expect("the transcript holds a reply")
            })
        }
    };
    let mut rng = Xorshift::new(frame_seed(S15_SEED, frame));
    let mut chunk = String::with_capacity(AGENT_APPEND + 8);
    while chunk.len() < AGENT_APPEND {
        chunk.push_str(TRANSCRIPT_WORDS[(rng.next() % 16) as usize]);
        chunk.push(' ');
    }
    chunk.truncate(AGENT_APPEND);
    if frame.is_multiple_of(AGENT_ENTRY_FRAMES) {
        chunk.replace_range(..5, "😀 ");
    }
    driver.borrow_mut().note_injection();
    newest.push(&chunk);
}

/// Creates a source holding `text`.
fn agent_source(text: &str) -> MarkdownSource {
    let source = MarkdownSource::new();
    source.push(text);
    source
}

/// Joins `count` seeded words.
fn agent_words(count: u64, rng: &mut Xorshift) -> String {
    (0..count)
        .map(|_| TRANSCRIPT_WORDS[(rng.next() % 16) as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

/// The seeded source of prose reply `id`: three paragraphs.
fn agent_prose(id: u64) -> String {
    let mut rng = Xorshift::new(frame_seed(S15_SEED, id));
    (0..3)
        .map(|_| {
            let length = 20 + rng.next() % 40;
            format!("{}. 😀\n\n", agent_words(length, &mut rng))
        })
        .collect()
}

/// The seeded source of code reply `id`: one sentence and a fenced block of
/// [`AGENT_CODE_LINES`] lines.
fn agent_code(id: u64) -> String {
    let mut rng = Xorshift::new(frame_seed(S15_SEED, id));
    let mut text = format!("{} 😀:\n\n```rust\n", agent_words(8, &mut rng));
    for line in 0..AGENT_CODE_LINES {
        text.push_str(&format!("let value_{line} = {};\n", rng.next() % 100_000));
    }
    text.push_str("```\n\n");
    text
}

/// Builds tool card `id`: a header row and an open section of
/// [`AGENT_TOOL_LINES`] monospace output labels.
fn agent_tool(id: u64) -> Element<Panel> {
    let mut rng = Xorshift::new(frame_seed(S15_SEED, id));
    let lines: Vec<String> = (0..AGENT_TOOL_LINES)
        .map(|_| format!("test {} ... ok", agent_words(3, &mut rng)))
        .collect();
    column()
        .child(row().child(label(format!("Ran cargo test, call {id}"))))
        .child(collapsible(
            RwSignal::new(true),
            label("Output"),
            move || {
                lines.iter().fold(column(), |output, line| {
                    output.child(label(line.clone()).font_family(FontFamily::Monospace))
                })
            },
        ))
}

/// Builds diff `id`: [`AGENT_DIFF_ROWS`] rows, each a background panel
/// holding one monospace label truncated to one line.
fn agent_diff(id: u64) -> Element<Panel> {
    let mut rng = Xorshift::new(frame_seed(S15_SEED, id));
    (0..AGENT_DIFF_ROWS).fold(column(), |diff, _| {
        let added = rng.next().is_multiple_of(2);
        let (sign, background) = if added {
            ('+', AGENT_ADDED)
        } else {
            ('-', AGENT_REMOVED)
        };
        let text = format!("{sign} {}", agent_words(40, &mut rng));
        diff.child(
            panel().background(background).child(
                label(text)
                    .font_family(FontFamily::Monospace)
                    .max_lines(Some(1)),
            ),
        )
    })
}

/// Mounts the input scene: one text field with room for its caret.
fn mount_input(driver: &mut Driver) -> Element<Panel> {
    let value = reactive::RwSignal::new(String::new());
    let writer = value.clone();
    driver.register_text(Box::new(move |text| writer.set(text)));
    panel().padding(px(24.0)).child(
        text_input(value)
            .width(px(FIELD_SIZE.0))
            .height(px(FIELD_SIZE.1))
            .placeholder(String::from("Type here")),
    )
}

/// Types into the input scene's field, one keystroke per frame.
///
/// The first frame empties the field and clicks it, which is how a user's
/// focus arrives, and every later frame presses one letter. Emptying it makes
/// every repeat of a window run type into the same field a fresh headless
/// repeat does. The events go through the app's event path; the press alone
/// stands for a keystroke, since a handler acts on the press and ignores the
/// release.
fn step_input(driver: &Shared, app: &mut App, frame: u64) {
    step_input_with(driver, app, frame, Instant::now, App::handle_event);
}

fn step_input_with(
    driver: &Shared,
    app: &mut App,
    frame: u64,
    now: impl FnOnce() -> Instant,
    dispatch: impl FnMut(&mut App, InputEvent),
) {
    if frame == 0 {
        if let Some(set_text) = driver.borrow().texts.first() {
            set_text(String::new());
        }
        dispatch_measured(
            driver,
            app,
            [
                InputEvent::pointer_moved(FIELD_POINT),
                InputEvent::pointer_down(FIELD_POINT, PointerButton::Primary),
                InputEvent::pointer_up(FIELD_POINT, PointerButton::Primary),
            ],
            now,
            dispatch,
        );
    } else {
        dispatch_measured(
            driver,
            app,
            [InputEvent::Key(pressed_key(frame))],
            now,
            dispatch,
        );
    }
}

/// Returns the key press of one frame: the letters in cycling order.
fn pressed_key(frame: u64) -> KeyEvent {
    let character = (b'a' + (frame % 26) as u8) as char;
    let text = character.to_string();
    KeyEvent {
        key: Key::Character(text.clone()),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: Some(text),
    }
}

/// Mounts a settings form with one named control per row.
fn mount_settings(driver: &mut Driver) -> Element<Panel> {
    let names = ["Backup", "Sync", "Volume", "Mode", "Limit", "Storage"];
    let control_width = px(160.0);
    let mut form = column();
    for index in 0..SETTINGS_ROWS as usize {
        let kind = index % names.len();
        let name = format!("{} {:02}", names[kind], index + 1);
        let setting = row()
            .height(px(SETTINGS_ROW_HEIGHT))
            .shrink(0.0)
            .padding_xy(Size {
                width: 8.0,
                height: 0.0,
            })
            .align_items(Align::Center)
            .hover(|p| p.background(ColorToken::SURFACE_HOVER))
            .child(label(name.clone()).width(px(160.0)));
        let setting = match kind {
            0 => setting.child(checkbox("Enabled", RwSignal::new(false)).accessible_label(name)),
            1 => setting.child(switch("Enabled", RwSignal::new(true)).accessible_label(name)),
            2 => {
                let volume = RwSignal::new(25.0);
                if driver.settings_volume.is_none() {
                    driver.settings_volume = Some(volume.clone());
                }
                setting.child(
                    slider(volume, 0.0..=100.0, 1.0)
                        .width(control_width)
                        .accessible_label(name),
                )
            }
            3 => setting.child(
                radio_group(RwSignal::new(false))
                    .option(false, "Auto")
                    .option(true, "Manual")
                    .horizontal()
                    .accessible_label(name),
            ),
            4 => setting.child(column().width(control_width).child(number_field(
                name,
                RwSignal::new(20.0),
                0.0..=100.0,
                1.0,
            ))),
            _ => setting.child(progress(0.5).width(control_width).accessible_label(name)),
        };
        form = form.child(setting);
    }
    form
}

/// Drives the first slider every frame and hovers a new row every tenth frame.
fn step_settings(driver: &Shared, app: &mut App, frame: u64) {
    if let Some(volume) = &driver.borrow().settings_volume {
        let value = match frame {
            // The first step must differ from either value left by a preceding repeat.
            0 => 50.0,
            n if n.is_multiple_of(2) => 25.0,
            _ => 75.0,
        };
        volume.set(value);
    }
    if frame.is_multiple_of(SETTINGS_HOVER_FRAMES) {
        let index = (frame / SETTINGS_HOVER_FRAMES) % SETTINGS_ROWS;
        app.handle_event(InputEvent::pointer_moved(Point {
            x: 16.0,
            y: (index as f32 + 0.5) * SETTINGS_ROW_HEIGHT,
        }));
    }
}

/// Creates the wrapped grid shared by the box and label scenes.
fn box_grid() -> Element<Panel> {
    panel().row().wrap(true).width(px(GRID_WIDTH)).gap(Size {
        width: GAP,
        height: GAP,
    })
}

/// Creates one rounded, bordered box of the box grid.
fn bordered_box() -> Element<Panel> {
    panel()
        .width(px(BOX_SIZE))
        .height(px(BOX_SIZE))
        .corner_radius(8.0)
        .border(2.0)
        .border_color(Color::rgb(70, 74, 88))
}

/// A small deterministic generator for the scenes' color variation.
struct Xorshift(u64);

impl Xorshift {
    /// Creates a generator from a seed, which may be zero.
    fn new(seed: u64) -> Xorshift {
        Xorshift(seed | 1)
    }

    /// Returns the next value.
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Returns the next value as an opaque sRGB color.
    fn color(&mut self) -> Color {
        let value = self.next();
        Color::rgb(value as u8, (value >> 8) as u8, (value >> 16) as u8)
    }
}

/// Derives the generator seed of one frame from the scene's seed.
///
/// The mix is the splitmix64 finalizer, so consecutive frame indices give
/// unrelated seeds.
fn frame_seed(scene_seed: u64, frame: u64) -> u64 {
    let mut z = frame.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    scene_seed ^ (z ^ (z >> 31))
}

/// Mounts the fixed tree with a long tail of unchanged drawing operations.
fn mount_large_display_list(driver: &mut Driver) -> Element<Panel> {
    const NODES: usize = 100_000;
    const COLUMNS: usize = 400;
    const SIDE: f32 = 3.0;

    let alternate_ink = RwSignal::new(false);
    let shadow = RwSignal::new(false);
    driver.display_list = Some(DisplayListScene {
        alternate_ink: alternate_ink.clone(),
        shadow: shadow.clone(),
    });

    let shadow_on = Rc::<[Shadow]>::from([Shadow::new(
        Point { x: 4.0, y: 4.0 },
        0.0,
        Color::rgb(120, 180, 255),
    )]);
    let shadow_off = Rc::<[Shadow]>::from([]);
    let front = panel()
        .absolute()
        .inset(display_list_inset(8.0, 8.0))
        .width(px(32.0))
        .height(px(24.0))
        .background(Color::rgb(84, 152, 220))
        .shadows(move || {
            if shadow.get() {
                Rc::clone(&shadow_on)
            } else {
                Rc::clone(&shadow_off)
            }
        });
    let live_label = label("Live")
        .absolute()
        .inset(display_list_inset(56.0, 8.0))
        .width(px(96.0))
        .height(px(32.0))
        .text_color(move || label_color(u64::from(alternate_ink.get())).into());

    panel()
        .child(front)
        .child(live_label)
        .children((0..NODES - 3).map(|index| {
            let x = (index % COLUMNS) as f32 * SIDE;
            let y = 50.0 + (index / COLUMNS) as f32 * SIDE;
            panel()
                .absolute()
                .inset(display_list_inset(x, y))
                .width(px(SIDE))
                .height(px(SIDE))
                .background(Color::rgb(70, 74, 88))
        }))
}

/// Positions an absolute child from the top left of the scene.
fn display_list_inset(x: f32, y: f32) -> Edges<Length> {
    Edges {
        top: px(y),
        right: Length::Auto,
        bottom: Length::Auto,
        left: px(x),
    }
}

/// Changes the label ink and toggles the first shadow every tenth step.
fn step_large_display_list(driver: &Shared, _app: &mut App, frame: u64) {
    let driver = driver.borrow();
    if let Some(scene) = &driver.display_list {
        scene
            .alternate_ink
            .update(|alternate| *alternate = !*alternate);
        if frame % 10 == (driver.warmup + 9) % 10 {
            scene.shadow.update(|shown| *shown = !*shown);
        }
    }
}

/// Mounts a live chart that is full with ten seconds of a pulse wave.
fn mount_live_chart(driver: &mut Driver) -> Element<Panel> {
    let series = LiveSeries::new(CHART_SAMPLES as usize);
    fill_chart(&series);
    let chart = live_line(&series)
        .accessible_label("Pulse")
        .width(px(360.0))
        .height(px(160.0));
    driver.chart = Some(series);
    panel().child(chart)
}

fn fill_chart(series: &LiveSeries) {
    for at in 0..CHART_SAMPLES {
        series.push(Some(pulse_wave(at)));
    }
}

/// Adds one sample to the live chart, as 60 of them a second do. The first step
/// of a repeat starts from the same samples as the mount.
fn step_live_chart(driver: &Shared, _app: &mut App, frame: u64) {
    if let Some(series) = &driver.borrow().chart {
        if frame == 0 {
            fill_chart(series);
        }
        series.push(Some(pulse_wave(CHART_SAMPLES + frame)));
    }
}

/// Returns a sample of a pulse of 75 beats a minute, which drifts slowly and
/// is small against its offset.
fn pulse_wave(at: u64) -> f32 {
    let bump = |center: f32, width: f32| (-(((at % 48) as f32 - center) / width).powi(2)).exp();
    let drift = (at as f32 * 0.002).sin();
    512.0 + drift + 4.0 * bump(12.0, 4.0) + 1.5 * bump(26.0, 6.0)
}

/// Mounts one focused, empty text field whose ink the steps show and hide.
///
fn mount_caret(driver: &mut Driver) -> Element<Panel> {
    let (ink, set_ink) = reactive::signal_local(CARET_INK);
    driver.register_color(Box::new(move |color| set_ink.set(color)));
    panel().padding(px(24.0)).child(
        text_input(RwSignal::new(String::new()))
            .width(px(FIELD_SIZE.0))
            .height(px(FIELD_SIZE.1))
            .text_color(move || ink.get().into()),
    )
}

/// Hides the caret on even frames and shows it on odd ones. The first step
/// focuses the field and turns the timer of the caret off, so that every step
/// changes the caret, whatever the time between two frames.
fn step_caret(driver: &Shared, app: &mut App, frame: u64) {
    if frame == 0 {
        app.add_stylesheet(Stylesheet::parse(
            "bench",
            "text-caret { animation-duration: 0s; }",
        ));
        click(app, FIELD_POINT);
    }
    if let Some(set_ink) = driver.borrow().colors.first() {
        set_ink(if frame.is_multiple_of(2) {
            Color::TRANSPARENT
        } else {
            CARET_INK
        });
    }
}

/// Mounts a text area of ten lines.
fn mount_area(driver: &mut Driver) -> Element<Panel> {
    let value = RwSignal::new(area_text());
    let writer = value.clone();
    driver.register_text(Box::new(move |text| writer.set(text)));
    panel().padding(px(24.0)).child(
        text_area(value)
            .line_height(1.5)
            .width(px(AREA_SIZE.0))
            .height(px(AREA_SIZE.1)),
    )
}

/// Types at the end of one line of the area for [`AREA_RUN`] frames and takes
/// the letters back in as many, so that the line never wraps. The first step
/// of a repeat restores the text and puts the caret there.
fn step_area(driver: &Shared, app: &mut App, frame: u64) {
    if frame == 0 {
        if let Some(set_text) = driver.borrow().texts.first() {
            set_text(area_text());
        }
        click(app, AREA_POINT);
        return;
    }
    let key = if ((frame - 1) / AREA_RUN).is_multiple_of(2) {
        pressed_key(frame)
    } else {
        KeyEvent {
            key: Key::Backspace,
            text: None,
            ..pressed_key(frame)
        }
    };
    app.handle_event(InputEvent::Key(key));
}

/// Returns the ten lines the text area starts from.
fn area_text() -> String {
    ["The quick brown fox jumps over the lazy dog"; 10].join("\n")
}

/// Mounts the static box grid beside a spinner in the corner.
fn mount_spinner(_driver: &mut Driver) -> Element<Panel> {
    let mut rng = Xorshift::new(S2_SEED);
    let mut grid = box_grid();
    for _ in 0..BOXES {
        grid = grid.child(bordered_box().background(rng.color()));
    }
    panel()
        .align_items(Align::Start)
        .row()
        .child(spinner().width(px(SPINNER_SIDE)).height(px(SPINNER_SIDE)))
        .child(grid)
}

/// Does nothing, because the spinner turns with the time of the frame.
fn step_spinner(_driver: &Shared, _app: &mut App, _frame: u64) {}

/// Mounts one text of a thousand lines in a scroll view.
fn mount_long_text(_driver: &mut Driver) -> Element<Panel> {
    let text: Vec<String> = (0..SCROLL_ROWS)
        .map(|line| format!("{line:04} The quick brown fox jumps over the lazy dog"))
        .collect();
    let text = label(text.join("\n"))
        .font_size(16.0)
        .line_height(ROW_HEIGHT / 16.0);
    panel().child(scroll(text).width(px(VIEWPORT.0)).height(px(VIEWPORT.1)))
}

/// Scrolls the text by one line per frame, from its top in every repeat.
fn step_long_text(_driver: &Shared, app: &mut App, frame: u64) {
    if frame == 0 {
        start_scroll_repeat(app, SCROLL_ROWS as f32 * ROW_HEIGHT);
    }
    let down = (frame / LONG_TEXT_SWEEP).is_multiple_of(2);
    app.handle_event(InputEvent::Wheel {
        delta: Point {
            x: 0.0,
            y: if down { ROW_HEIGHT } else { -ROW_HEIGHT },
        },
    });
}

/// Moves the pointer to `at` and clicks there.
fn click(app: &mut App, at: Point) {
    app.handle_event(InputEvent::pointer_moved(at));
    app.handle_event(InputEvent::pointer_down(at, PointerButton::Primary));
    app.handle_event(InputEvent::pointer_up(at, PointerButton::Primary));
}

#[cfg(test)]
#[path = "scenes_tests.rs"]
mod tests;

/// How many panels of a fixed size the dashboard shows.
const DASHBOARD_PANELS: usize = 40;

/// Mounts a grid of panels of a fixed size, each with a title, a live value
/// and four rows of details.
fn mount_dashboard(driver: &mut Driver) -> Element<Panel> {
    let mut grid = row().wrap(true).gap(px(10.0)).padding(px(10.0));
    for index in 0..DASHBOARD_PANELS {
        let (text, set_text) = reactive::signal_local(reflow_label_text(index, 0));
        driver.register_text(Box::new(move |text| set_text.set(text)));
        let mut content = column()
            .size(Size::new(145.0, 145.0))
            .shrink(0.0)
            .gap(px(4.0))
            .padding(px(8.0))
            .child(label(format!("Panel {index:02}")))
            .child(label(move || text.get()));
        for detail in 0..4 {
            content = content.child(
                row()
                    .justify_content(smudge_core::style::Justify::SpaceBetween)
                    .child(label(format!("Detail {detail}")))
                    .child(label(format!("{}", index * 7 + detail))),
            );
        }
        grid = grid.child(content);
    }
    grid
}

/// Gives the value of one panel another width, the next panel in each frame.
fn step_dashboard(driver: &Shared, _app: &mut App, frame: u64) {
    let driver = driver.borrow();
    let index = frame as usize % driver.texts.len();
    let round = frame / driver.texts.len() as u64;
    (driver.texts[index])(reflow_label_text(index, round + 1));
}

/// How many settings the resized form shows.
const FORM_ROWS: usize = 24;

/// The narrowest width of the resized form in logical pixels.
const FORM_WIDTH: f32 = 700.0;

/// Mounts a form of settings in cards, each with a name, an explanation that
/// wraps and a control.
fn mount_resized_form(driver: &mut Driver) -> Element<Panel> {
    let mut rng = Xorshift::new(23);
    let form_width = RwSignal::new(FORM_WIDTH);
    driver.form_width = Some(form_width.clone());
    let mut form = row().wrap(true).gap(px(12.0)).padding(px(12.0));
    for index in 0..FORM_ROWS {
        let name = format!("Setting {:02}", index + 1);
        let mut card = column()
            .grow(1.0)
            .basis(px(200.0))
            .gap(px(6.0))
            .padding(px(10.0))
            .child(label(name.clone()).font_weight(600))
            .child(label(agent_words(14, &mut rng)));
        card = match index % 3 {
            0 => card.child(checkbox("Enabled", RwSignal::new(false)).accessible_label(name)),
            1 => card.child(switch("Enabled", RwSignal::new(true)).accessible_label(name)),
            _ => {
                card.child(text_input(RwSignal::new(String::from("Value"))).accessible_label(name))
            }
        };
        form = form.child(card);
    }
    panel()
        .align_items(Align::Start)
        .child(form.width(move || px(form_width.get())))
}

/// Makes the form three pixels wider in each frame, and narrower again after
/// 100 frames, as a person does who drags the edge of a window.
fn step_resized_form(driver: &Shared, _app: &mut App, frame: u64) {
    let step = frame % 200;
    let from_narrow = step.min(200 - step);
    let driver = driver.borrow();
    let width = driver.form_width.as_ref().expect("the scene has a width");
    width.set(FORM_WIDTH + 3.0 * from_narrow as f32);
}

/// Gives every label the next of ten values, so 30 labels show each of them.
fn step_cells(driver: &Shared, _app: &mut App, frame: u64) {
    for (index, set_text) in driver.borrow().texts.iter().enumerate() {
        set_text(format!("Sensor value {:05}", (index as u64 + frame) % 10));
    }
}
