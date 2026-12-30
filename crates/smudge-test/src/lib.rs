//! Headless test harness, damage equivalence checks and snapshot helpers.
//!
//! Tests drive the same frame pipeline a window does, so behavior observed here
//! matches what a running application shows. [`Harness`] runs an [`App`] and a
//! [`CpuRenderer`] together without a window, and draws every frame into a
//! window buffer through an [`XrgbRenderer`] as well.
//!
//! # Failure images
//!
//! A failed surface comparison writes both images to
//! `smudge-test-failures/<project>/<test name>/` in the target directory of
//! the project that runs the test, and its panic names the full path. The
//! target directory is the `CARGO_TARGET_DIR` the test process sees, taken
//! from its working directory when it is relative, and `target` in the working
//! directory when it is unset or empty. Cargo runs tests in the directory of
//! their package. A target directory set through Cargo's configuration or its
//! command line does not reach the test process, so it is not used.
//!
//! `<project>` is the name of the working directory with a hash of its full
//! path, so projects that share a target directory keep separate images.
//! `<test name>` is the name of the thread that compares, which the standard
//! test runner names after the test.

#![deny(unsafe_code)]

#[expect(unsafe_code, reason = "a global allocator is an unsafe trait")]
pub mod allocations;
pub mod drawn;
mod editor;
pub mod gradients;
mod made_font;
pub mod pieces;
pub mod places;

pub use editor::TestEditor;
pub use made_font::{MadeFont, font_collection};

use std::cell::Cell;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use web_time::Instant;

use smudge_core::app::{App, AppConfig, FrameOutput, RepaintMode, SurfaceMut};
use smudge_core::dropped_file::DroppedFile;
use smudge_core::dropped_text::DroppedText;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, PixelRect, Point, Rect, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, PointerId};
use smudge_core::paint::{DisplayList, ExternalTable};
use smudge_core::selector::{NodeRef, Selector, SelectorError};
use smudge_core::theme::ColorValue;
use smudge_core::timer::VirtualClock;
use smudge_core::window::SurfaceId;
use smudge_cpu::{CpuRenderer, XrgbRenderer};

/// A variable font for tests: the basic Latin letters of Noto Sans, with
/// its weight axis from 100 to 900 and nothing else variable.
///
/// Its family is [`VARIABLE_FAMILY`], so registering it never adds a face
/// to the bundled Noto Sans. It is licensed under the SIL Open Font License,
/// in `assets/fonts/OFL.txt` beside it.
pub const VARIABLE_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeVariableTest.ttf");

/// The family name of [`VARIABLE_FONT`].
pub const VARIABLE_FAMILY: &str = "Smudge Variable Test";

/// The lowercase stem of a variable font with a slant axis and no italic axis.
///
/// Licensed under the SIL Open Font License in `assets/fonts/OFL-Roboto-Flex.txt`.
pub const SLANT_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeSlantTest.ttf");

/// The family name of [`SLANT_FONT`].
pub const SLANT_FAMILY: &str = "Smudge Slant Test";

/// Measures the rightward shift from the bottom quarter of one black stem
/// to its top quarter, in physical pixels on an opaque white RGBA surface.
///
/// Returns `None` if fewer than four rows contain ink.
pub fn stem_lean(pixels: &[u8], width: usize) -> Option<f32> {
    let row_bytes = width.checked_mul(4)?;
    if row_bytes == 0 {
        return None;
    }
    let rows: Vec<f32> = pixels
        .chunks_exact(row_bytes)
        .filter_map(|row| {
            let (sum, count) = row
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(_, pixel)| pixel[0] < 128)
                .fold((0usize, 0usize), |(sum, count), (x, _)| {
                    (sum + x, count + 1)
                });
            (count != 0).then_some(sum as f32 / count as f32)
        })
        .collect();
    (rows.len() >= 4).then(|| rows[rows.len() / 4] - rows[3 * rows.len() / 4])
}

/// A COLR color font for tests: U+1F600 and U+2764 of Noto Color Emoji's
/// COLRv1 build as COLRv1 glyphs, and U+2B50 as a COLRv0 glyph whose first
/// layer uses the text color. U+2764 also has a COLRv0 record with the
/// star's layers, which draws only when its COLRv1 paint fails, and the
/// star's outline is the shape of its first layer, which draws only when
/// its color data fails. U+E000 is a square filled with a COLRv1 sweep
/// gradient around its center, from red at 0 degrees, pointing right, to
/// blue at 270 degrees, counter-clockwise with y up, and blue past that.
///
/// Its family is [`COLR_FAMILY`]. It is licensed under the SIL Open Font
/// License, in `assets/fonts/OFL-Emoji.txt` beside it, and built by
/// `assets/fonts/build_color_test_fonts.py`.
pub const COLR_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeColrTest.ttf");

/// The family name of [`COLR_FONT`].
pub const COLR_FAMILY: &str = "Smudge COLR Test";

/// A bitmap color font for tests: U+1F600 and U+2764 of Noto Color Emoji
/// as CBDT bitmaps in one 109 pixel strike, with no outlines.
///
/// Its family is [`CBDT_FAMILY`]. It is licensed under the SIL Open Font
/// License, in `assets/fonts/OFL-Emoji.txt` beside it, and built by
/// `assets/fonts/build_color_test_fonts.py`.
pub const CBDT_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeCbdtTest.ttf");

/// The family name of [`CBDT_FONT`].
pub const CBDT_FAMILY: &str = "Smudge CBDT Test";

/// Returns the bytes of the table `tag` of `font`, or `None` when the font
/// has no such table or its directory does not fit the bytes.
pub fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    font.get(table_range(font, tag)?)
}

/// Returns a copy of `font` with the bytes of its table `tag` inverted,
/// every `step`-th byte from the table's `start`-th, or `None` when the
/// font has no such table or `step` is zero.
///
/// The table directory is left alone, so the font still parses and only
/// reads of the table see the damage, which is how a test builds a font with
/// corrupt optional tables.
pub fn flip_table_bytes(font: &[u8], tag: &[u8; 4], start: usize, step: usize) -> Option<Vec<u8>> {
    if step == 0 {
        return None;
    }
    let range = table_range(font, tag)?;
    let mut flipped = font.to_vec();
    for byte in flipped.get_mut(range)?.iter_mut().skip(start).step_by(step) {
        *byte = !*byte;
    }
    Some(flipped)
}

/// Returns a copy of the bitmap font `font` whose every PNG image in its
/// `CBDT` table declares `width` by `height` pixels in its header, with the
/// header's checksum kept valid, so a decoder reads the claimed size before
/// it finds the image data does not match.
///
/// Returns `None` when the font has no `CBDT` table.
pub fn resize_cbdt_images(font: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let range = table_range(font, b"CBDT")?;
    let mut changed = font.to_vec();
    let table = changed.get_mut(range)?;
    let headers: Vec<usize> = table
        .windows(4)
        .enumerate()
        .filter(|(_, bytes)| *bytes == b"IHDR")
        .map(|(at, _)| at)
        .collect();
    for at in headers {
        let header = table.get_mut(at..at + 21)?;
        header[4..8].copy_from_slice(&width.to_be_bytes());
        header[8..12].copy_from_slice(&height.to_be_bytes());
        let crc = crc32(&header[..17]);
        header[17..21].copy_from_slice(&crc.to_be_bytes());
    }
    Some(changed)
}

/// The CRC-32 a PNG chunk carries over its type and data.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// Returns a copy of `font` whose table directory claims `length` bytes for
/// the table `tag`, leaving the table's bytes alone. A length shorter than
/// the table's fixed fields makes the table fail to parse while the face
/// itself still does.
///
/// Returns `None` when the font has no such table.
pub fn set_table_length(font: &[u8], tag: &[u8; 4], length: u32) -> Option<Vec<u8>> {
    let record = table_record(font, tag)?;
    let mut changed = font.to_vec();
    changed
        .get_mut(record + 12..record + 16)?
        .copy_from_slice(&length.to_be_bytes());
    Some(changed)
}

/// Returns a copy of the bitmap font `font` with one byte of every PNG
/// image in its `CBDT` table inverted, inside the image data, so each image
/// fails its checksum when decoded while the bitmap metrics stay readable.
///
/// Returns `None` when the font has no `CBDT` table.
pub fn break_cbdt_images(font: &[u8]) -> Option<Vec<u8>> {
    let images: Vec<usize> = table(font, b"CBDT")?
        .windows(4)
        .enumerate()
        .filter(|(_, bytes)| *bytes == b"IDAT")
        .map(|(at, _)| at + 8)
        .collect();
    images.into_iter().try_fold(font.to_vec(), |font, at| {
        flip_table_bytes(&font, b"CBDT", at, usize::MAX)
    })
}

/// Finds where the table `tag` of `font` lies, from the table directory.
fn table_range(font: &[u8], tag: &[u8; 4]) -> Option<std::ops::Range<usize>> {
    let read_u32 = |at: usize| Some(u32::from_be_bytes(font.get(at..at + 4)?.try_into().ok()?));
    let record = table_record(font, tag)?;
    let offset = read_u32(record + 8)? as usize;
    let length = read_u32(record + 12)? as usize;
    Some(offset..offset.checked_add(length)?)
}

/// Returns the offset of the table directory record of `tag` in `font`.
fn table_record(font: &[u8], tag: &[u8; 4]) -> Option<usize> {
    let count = u16::from_be_bytes(font.get(4..6)?.try_into().ok()?);
    (0..usize::from(count))
        .map(|index| 12 + index * 16)
        .find(|&record| font.get(record..record + 4) == Some(tag.as_slice()))
}

/// The color the harness clears the surface with before it replays a frame.
const CLEAR_COLOR: Color = Color::WHITE;

/// The most frames [`Harness::settle`] runs before it gives up on the app
/// settling.
const SETTLE_FRAMES: u32 = 8;

/// What one frame did, copied out of the app so the harness stays usable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameReport {
    /// The physical rectangles the frame repainted.
    pub damage: Vec<PixelRect>,
    /// Whether the frame repainted the whole surface.
    pub full: bool,
    /// How many nodes the paint pass regenerated.
    pub nodes_painted: u32,
    /// Whether the layout pass ran the layout engine.
    pub layout_ran: bool,
    /// The color the surface started from this frame.
    pub clear_color: Color,
}

/// An app and a CPU renderer driven together without a window.
///
/// Every frame runs [`App::frame`] and then hands its output to the renderer,
/// so the surface holds what a window would show. The same damage is also
/// drawn into a buffer of `0x00RRGGBB` words by an [`XrgbRenderer`], the way a
/// window whose buffer showed the previous frame receives it. The harness
/// keeps the last
/// display list and its settings so that
/// [`Harness::assert_matches_full_repaint`] can compare the damaged surface
/// with a full repaint.
///
/// # Examples
///
/// ```
/// use smudge_core::geometry::Color;
/// use smudge_core::reactive::{prelude::*, signal_local};
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
/// use smudge_test::Harness;
///
/// let (color, set_color) = signal_local(Color::BLACK);
/// let mut harness = Harness::new(120.0, 80.0, 1.0, move || {
///     panel()
///         .width(px(20.0))
///         .height(px(10.0))
///         .background(move || color.get().into())
/// });
///
/// assert!(harness.frame().full, "the first frame repaints everything");
///
/// set_color.set(Color::WHITE);
/// let changed = harness.frame();
/// assert_eq!(changed.nodes_painted, 1);
///
/// harness.assert_matches_full_repaint();
/// ```
pub struct Harness {
    /// The app whose frames the harness runs.
    app: App,
    /// What the root surface shows.
    screen: Screen,
    /// What the other surfaces show that a test has asked for.
    others: Vec<(SurfaceId, Screen)>,
    /// The clock the app's timers read, which only
    /// [`Harness::advance`] moves.
    clock: VirtualClock,
}

/// What one surface shows, and the frame it shows it from.
struct Screen {
    /// The renderer that accumulates the damaged rectangles.
    renderer: CpuRenderer,
    /// The renderer that draws the damaged rectangles into `buffer`.
    direct: XrgbRenderer,
    /// The window buffer the damaged rectangles are drawn into, one
    /// `0x00RRGGBB` word per pixel.
    buffer: Vec<u32>,
    /// Whether a frame has run, so there is a display list to compare.
    framed: bool,
    /// The display list of the last frame, kept for the comparison.
    list: DisplayList,
    /// External content retained with the last frame's display list.
    externals: ExternalTable,
    /// The damage of the last frame, kept for the failure message.
    damage: Vec<PixelRect>,
    /// The scale of the last frame.
    scale: f32,
    /// The clear color of the last frame.
    clear_color: Color,
    /// Whether a signal write woke the surface since its last frame began.
    woken: Rc<Cell<bool>>,
}

impl Harness {
    /// Creates a harness for a surface of `width` by `height` logical pixels at
    /// `scale` physical pixels per logical pixel.
    ///
    /// `build` runs once, exactly as it does in [`App::new`], and the first
    /// call to [`Harness::frame`] lays the tree out and repaints the whole
    /// surface. The app runs on a virtual clock that only
    /// [`Harness::advance`] moves, including for timers `build` creates.
    pub fn new<E: IntoElement>(
        width: f32,
        height: f32,
        scale: f32,
        build: impl FnOnce() -> E,
    ) -> Harness {
        Harness::with_clear_color(width, height, scale, CLEAR_COLOR, build)
    }

    /// Creates a harness like [`Harness::new`], whose app starts from `clear`
    /// instead of plain white. A token resolves at the first frame, so a
    /// test can install the stylesheet that defines it through [`Harness::app`]
    /// after constructing the harness.
    ///
    /// A test that switches the color the surface starts from compares its
    /// frames against a harness that starts from the switched color.
    pub fn with_clear_color<E: IntoElement>(
        width: f32,
        height: f32,
        scale: f32,
        clear: impl Into<ColorValue>,
        build: impl FnOnce() -> E,
    ) -> Harness {
        Harness::start(Size { width, height }, scale, clear.into(), |_| {}, build)
    }

    /// Creates a harness like [`Harness::new`], and runs `prepare` with the
    /// app before `build`, as [`App::prepared`] does.
    ///
    /// A test ends an app and starts it again with this, by handing what
    /// [`App::save_state`] returned to [`App::restore_state`].
    pub fn prepared<E: IntoElement>(
        width: f32,
        height: f32,
        scale: f32,
        prepare: impl FnOnce(&mut App),
        build: impl FnOnce() -> E,
    ) -> Harness {
        let clear = CLEAR_COLOR.into();
        Harness::start(Size { width, height }, scale, clear, prepare, build)
    }

    fn start<E: IntoElement>(
        viewport: Size,
        scale: f32,
        clear: ColorValue,
        prepare: impl FnOnce(&mut App),
        build: impl FnOnce() -> E,
    ) -> Harness {
        let clock = VirtualClock::new(Instant::now());
        let app = App::prepared(
            AppConfig {
                viewport,
                scale,
                clear_color: clear,
                repaint: RepaintMode::Damage,
            },
            clock.clone().into(),
            prepare,
            build,
        );
        let mut screen = Screen::new(&app);
        if let ColorValue::Literal(color) = clear {
            screen.clear_color = color;
        }
        Harness {
            app,
            screen,
            others: Vec::new(),
            clock,
        }
    }

    /// Lends a surface of the app, so a test can frame it, drive it and read
    /// what it shows. What it shows stays with the harness from one loan to
    /// the next, until the surface closes. The root shows what the methods of
    /// the harness itself show.
    ///
    /// # Panics
    ///
    /// Panics when the app has no such surface or it has closed.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::widget::panel;
    /// use smudge_core::window::WindowAttributes;
    /// use smudge_test::Harness;
    ///
    /// let mut harness = Harness::new(120.0, 80.0, 1.0, panel);
    /// let small = WindowAttributes::new().size(Size::new(20.0, 10.0));
    /// let tools = harness
    ///     .app()
    ///     .open_surface(small, || panel().background(Color::BLACK));
    ///
    /// let mut tools = harness.surface(tools.id());
    /// assert!(tools.frame().full);
    /// assert_eq!(tools.pixel(0, 0), Some([0, 0, 0, 255]));
    /// ```
    pub fn surface(&mut self, surface: SurfaceId) -> SurfaceHarness<'_> {
        let open: Vec<SurfaceId> = self.app.surfaces().collect();
        self.others.retain(|(id, _)| open.contains(id));
        let is_root = surface == self.app.root_surface();
        let app = self.app.surface_mut(surface);
        let app = app.expect("the app has a surface of this name");
        if is_root {
            return SurfaceHarness {
                app,
                screen: &mut self.screen,
            };
        }
        let known = self.others.iter().position(|(id, _)| *id == surface);
        let at = known.unwrap_or_else(|| {
            self.others.push((surface, Screen::new(&app)));
            self.others.len() - 1
        });
        SurfaceHarness {
            app,
            screen: &mut self.others[at].1,
        }
    }

    /// Runs one frame of the root surface and repaints its damage into it.
    ///
    /// The [tasks](smudge_core::task) that are ready are polled once before, as
    /// in a turn of a window's event loop.
    ///
    /// The renderer is resized first when the app's surface no longer matches
    /// it, which happens after [`Harness::app`] changes the viewport. A
    /// viewport change forces a full frame, so the resized surface is repainted
    /// in full.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when the update queue does not settle, or when a
    /// binding keeps waking itself. A clear token must be defined by this
    /// frame or the lookup also panics in debug builds. See [`App::frame`].
    pub fn frame(&mut self) -> FrameReport {
        self.screen.frame(&mut self.app)
    }

    /// Returns whether a signal write woke the app since the last frame
    /// began, which is how a window learns that it needs another frame.
    ///
    /// A write between frames wakes the app, and so does a write made while
    /// a frame paints, for example a size a widget reports, which the next
    /// frame applies. A write the frame applies itself, from a timer, the
    /// tick or a bind function, wakes nothing, as
    /// [`App::set_wake_callback`] describes. The harness installs the app's
    /// wake callback
    /// itself, so a test that replaces it through [`Harness::app`] turns this
    /// off.
    pub fn woken(&self) -> bool {
        self.screen.woken.get()
    }

    /// Runs frames until the app asks for no more, as a window would, and
    /// returns how many ran.
    ///
    /// The app asks for a frame when a signal write woke it, see
    /// [`Harness::woken`], or when [`App::needs_frame`] reports work.
    ///
    /// # Panics
    ///
    /// Panics when the app still asks for a frame after eight frames, which
    /// means something wakes it on every frame.
    pub fn settle(&mut self) -> u32 {
        let mut frames = 0;
        while self.woken() || self.app.needs_frame() {
            assert!(
                frames < SETTLE_FRAMES,
                "the app still asked for a frame after {SETTLE_FRAMES} frames, \
                 so something wakes it on every frame"
            );
            self.frame();
            frames += 1;
        }
        frames
    }

    /// Returns the app, so a test can change the viewport, the repaint mode or
    /// the tick callback.
    pub fn app(&mut self) -> &mut App {
        &mut self.app
    }

    /// Returns the one node that `selector` names, over all the windows of the
    /// app, as the last frames left them. [`smudge_core::selector`] describes
    /// how a selector is written.
    ///
    /// # Errors
    ///
    /// Returns an error when the text is no selector, and when no node or
    /// several nodes match it.
    ///
    /// ```
    /// use smudge_core::semantics::Role;
    /// use smudge_core::widget::panel;
    /// use smudge_test::Harness;
    ///
    /// # fn main() -> Result<(), smudge_core::selector::SelectorError> {
    /// let mut harness = Harness::new(120.0, 80.0, 1.0, || {
    ///     panel().role(Role::Button).accessible_label("Save")
    /// });
    /// harness.frame();
    /// let save = harness.find("role:button[Save]")?;
    /// assert_eq!(save.surface, harness.app().root_surface());
    /// # Ok(())
    /// # }
    /// ```
    pub fn find(&self, selector: &str) -> Result<NodeRef, SelectorError> {
        self.app.find(&Selector::parse(selector)?)
    }

    /// Presses the node that `selector` names, as Enter, Space and a screen
    /// reader do. The next frame shows what that changed.
    ///
    /// # Errors
    ///
    /// Returns what [`Selector::press`] returns.
    pub fn press(&mut self, selector: &str) -> Result<NodeRef, SelectorError> {
        Selector::parse(selector)?.press(&mut self.app)
    }

    /// Focuses the node that `selector` names and types `text` there. The next
    /// frame shows it.
    ///
    /// # Errors
    ///
    /// Returns what [`Selector::type_text`] returns.
    pub fn type_into(&mut self, selector: &str, text: &str) -> Result<NodeRef, SelectorError> {
        Selector::parse(selector)?.type_text(&mut self.app, text)
    }

    /// Runs up to `frames` frames of every window until `selector` names a
    /// node, and returns it.
    ///
    /// # Errors
    ///
    /// Returns what [`Harness::find`] returns after the last frame, and at
    /// once when the text is no selector or several nodes match it.
    pub fn wait_for(&mut self, selector: &str, frames: u32) -> Result<NodeRef, SelectorError> {
        let selector = Selector::parse(selector)?;
        for _ in 0..frames {
            match self.app.find(&selector) {
                Err(SelectorError::NotFound { .. }) => self.frame_all(),
                found => return found,
            }
        }
        self.app.find(&selector)
    }

    /// Runs one frame of every window of the app.
    pub fn frame_all(&mut self) {
        let root = self.app.root_surface();
        let open: Vec<SurfaceId> = self.app.surfaces().collect();
        for surface in open {
            if surface == root {
                self.frame();
            } else if self.app.surfaces().any(|open| open == surface) {
                self.surface(surface).frame();
            }
        }
    }

    /// Injects one input event into the app, between frames.
    ///
    /// The event goes through [`App::handle_event`], exactly as a window
    /// delivers it. A handler's change to the tree becomes visible in the
    /// next call to [`Harness::frame`], which a test calls itself.
    pub fn event(&mut self, event: InputEvent) {
        self.app.handle_event(event);
    }

    /// Injects a pointer move to `position`, in logical pixels.
    pub fn move_to(&mut self, position: Point) {
        self.event(InputEvent::pointer_moved(position));
    }

    /// Injects a primary-button click at `position`, in logical pixels.
    ///
    /// The pointer moves there first, then the button goes down and up at
    /// that position, the three events a real click delivers in order.
    pub fn click(&mut self, position: Point) {
        self.move_to(position);
        self.event(InputEvent::pointer_down(position, PointerButton::Primary));
        self.event(InputEvent::pointer_up(position, PointerButton::Primary));
    }

    /// Injects a press and release of `key`, without modifiers or repeat.
    pub fn press_key(&mut self, key: Key) {
        self.press_key_with(key, Modifiers::default());
    }

    /// Injects a press and release of `key` with `modifiers` held, without
    /// repeat.
    pub fn press_key_with(&mut self, key: Key, modifiers: Modifiers) {
        self.event(InputEvent::Key(KeyEvent {
            key: key.clone(),
            pressed: true,
            repeat: false,
            modifiers,
            text: None,
        }));
        self.event(InputEvent::Key(KeyEvent {
            key,
            pressed: false,
            repeat: false,
            modifiers,
            text: None,
        }));
    }

    /// Injects `text` as typed input, one key press and release per character.
    ///
    /// Every press carries its character as the event's text, so an editor
    /// can insert it without reading the key name.
    pub fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            let key = Key::Character(character.to_string());
            self.event(InputEvent::Key(KeyEvent {
                key: key.clone(),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
                text: Some(character.to_string()),
            }));
            self.event(InputEvent::Key(KeyEvent {
                key,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::default(),
                text: None,
            }));
        }
    }

    /// Injects a primary-button press at `position`, in logical pixels.
    ///
    /// The pointer moves there first. Pair with
    /// [`Harness::button_up`](Self::button_up) and
    /// [`Harness::move_to`](Self::move_to) to drag.
    pub fn button_down(&mut self, position: Point) {
        self.move_to(position);
        self.event(InputEvent::pointer_down(position, PointerButton::Primary));
    }

    /// Injects the release of a primary-button press at `position`, in
    /// logical pixels.
    pub fn button_up(&mut self, position: Point) {
        self.event(InputEvent::pointer_up(position, PointerButton::Primary));
    }

    /// Injects a finger that comes down at `position`, in logical pixels.
    ///
    /// Every method that takes `finger` names the same finger by the same
    /// number until it is lifted. Its moves happen at the time of the app's
    /// clock, so step the clock with [`Harness::advance`](Self::advance)
    /// between them to give the finger a speed.
    pub fn touch_down(&mut self, finger: u64, position: Point) {
        self.event(InputEvent::PointerDown {
            position,
            button: PointerButton::Primary,
            pointer: Pointer::touch(PointerId(finger)),
        });
    }

    /// Injects a move of `finger` to `position`, in logical pixels.
    pub fn touch_move(&mut self, finger: u64, position: Point) {
        self.event(InputEvent::PointerMoved {
            position,
            pointer: Pointer::touch(PointerId(finger)),
        });
    }

    /// Injects `finger` being lifted at `position`, in logical pixels.
    pub fn touch_up(&mut self, finger: u64, position: Point) {
        self.event(InputEvent::PointerUp {
            position,
            button: PointerButton::Primary,
            pointer: Pointer::touch(PointerId(finger)),
        });
    }

    /// Injects the system taking `finger` away without lifting it.
    pub fn touch_cancel(&mut self, finger: u64) {
        self.event(InputEvent::PointerCancelled {
            pointer: Pointer::touch(PointerId(finger)),
        });
    }

    /// Injects a hover of `paths` over the window at `position`, in logical
    /// pixels.
    ///
    /// The zone under the position hears the paths through
    /// [`Element::on_file_hover`](smudge_core::element::Element::on_file_hover),
    /// and the zone that heard them before hears `None`. Pair with
    /// [`Harness::drop_files`](Self::drop_files) or a
    /// [`InputEvent::FileHoverCancelled`] to end
    /// the gesture.
    pub fn hover_files(&mut self, paths: Vec<PathBuf>, position: Point) {
        self.event(InputEvent::FileHovered {
            files: paths.into_iter().map(DroppedFile::from_path).collect(),
            position,
        });
    }

    /// Injects a drop of `paths` at `position`, in logical pixels.
    ///
    /// The zone under the position hears the paths through
    /// [`Element::on_file_drop`](smudge_core::element::Element::on_file_drop),
    /// and the hover of the zone that heard it ends with a `None`.
    pub fn drop_files(&mut self, paths: Vec<PathBuf>, position: Point) {
        self.event(InputEvent::FileDropped {
            files: paths.into_iter().map(DroppedFile::from_path).collect(),
            position,
        });
    }

    /// Injects a hover of text or links over the window at `position`, in logical pixels.
    ///
    /// The zone under the position hears it through
    /// [`Element::on_text_hover`](smudge_core::element::Element::on_text_hover). Pair
    /// with [`Harness::drop_text`](Self::drop_text) or a
    /// [`InputEvent::FileHoverCancelled`] to end the gesture.
    pub fn hover_text(&mut self, position: Point) {
        self.event(InputEvent::TextHovered { position });
    }

    /// Injects a drop of `text` at `position`, in logical pixels.
    ///
    /// The zone under the position receives it through
    /// [`Element::on_text_drop`](smudge_core::element::Element::on_text_drop), and the
    /// hover ends.
    pub fn drop_text(&mut self, text: DroppedText, position: Point) {
        self.event(InputEvent::TextDropped { text, position });
    }

    /// Moves the app's clock forward by `by` and runs one frame, which is
    /// when timers due in that time run.
    ///
    /// The harness keeps the app on a virtual clock, so timers, caret
    /// blinking and other timing behave exactly as their durations say,
    /// without the test sleeping.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`App::frame`].
    pub fn advance(&mut self, by: Duration) -> FrameReport {
        self.clock.advance(by);
        self.frame()
    }

    /// Returns the premultiplied RGBA8 pixel at `x`, `y` in physical pixels
    /// of the current surface, or `None` outside it.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        self.screen.pixel(x, y)
    }

    /// Returns the display list of the last frame.
    pub fn list(&self) -> &DisplayList {
        &self.screen.list
    }

    /// Returns the smallest rectangle, in physical pixels of the current
    /// surface, around every pixel that differs from the clear color of the
    /// last frame, or `None` when every pixel equals it.
    ///
    /// A test reads where something drew, such as the ink of a text, without
    /// depending on the exact pixels a snapshot would pin.
    pub fn ink_bounds(&self) -> Option<Rect> {
        self.screen.ink_bounds()
    }

    /// Encodes the current surface as a PNG image.
    ///
    /// # Panics
    ///
    /// Panics when the PNG encoder fails, which it cannot when encoding into
    /// memory. See [`CpuRenderer::encode_png`].
    pub fn png(&self) -> Vec<u8> {
        self.screen.renderer.encode_png()
    }

    /// Asserts that the surface equals a full repaint of the last frame.
    ///
    /// Call it after at least one call to [`Harness::frame`], because it
    /// compares against the display list and settings that frame left. A fresh
    /// renderer replays that list over the whole surface, and its bytes must
    /// match the surface the damaged frames produced. Its color channels must
    /// also match the window buffer the damaged frames were drawn into.
    ///
    /// # Panics
    ///
    /// Panics at the first pixel whose bytes differ, naming the pixel, both
    /// values and the damage of the last frame. It also writes the damaged and
    /// the full image to the directory the [crate documentation](crate#failure-images)
    /// describes. A difference in the window buffer panics the same way,
    /// without images.
    ///
    /// Also panics when no frame has run yet, because there is nothing to
    /// compare.
    pub fn assert_matches_full_repaint(&self) {
        self.screen.assert_matches_full_repaint();
    }

    /// Asserts that the surface equals the surface of `expected`, byte for
    /// byte.
    ///
    /// Both harnesses must have run at least one frame on surfaces of one size,
    /// which a fresh mount of the same scene at the same viewport and scale
    /// gives. Where [`Harness::assert_matches_full_repaint`] repaints the
    /// display list the frame left and so cannot see a stale list, this
    /// comparison fails whenever the two trees disagree about what the screen
    /// shows.
    ///
    /// # Panics
    ///
    /// Panics at the first pixel whose bytes differ, naming the pixel, both
    /// values and the damage of the last frame of `self`. It also writes both
    /// images to the directory the [crate documentation](crate#failure-images)
    /// describes.
    ///
    /// Also panics when either harness has not run a frame yet, because there
    /// is nothing to compare, or when the two surfaces differ in size, because
    /// the frames were made for different viewports.
    pub fn assert_matches(&self, expected: &Harness) {
        assert!(
            self.screen.framed && expected.screen.framed,
            "assert_matches compares two surfaces, so call Harness::frame on \
             both harnesses first"
        );
        assert_eq!(
            self.screen.size(),
            expected.screen.size(),
            "assert_matches compares surfaces of one size, so both harnesses \
             must run at the same viewport and scale"
        );
        assert_surfaces_equal(
            &self.screen.renderer,
            &expected.screen.renderer,
            &self.screen.damage,
            "the surface differs from the expected surface",
            "expected.png",
        );
    }

    /// Returns one line per visible node: its depth as indentation, the name of
    /// its widget type without the path or generic arguments, and its absolute
    /// rectangle.
    ///
    /// The root is at depth zero and each level indents by two spaces. The
    /// rectangle is printed as its two corners, `x0, y0, x1, y1`, in logical
    /// pixels. A hidden node and its subtree are left out, because they are
    /// laid out as empty and paint nothing.
    pub fn layout_dump(&self) -> String {
        let mut dump = String::new();
        self.app.visit_nodes(|depth, type_name, rect| {
            let path = type_name.split('<').next().unwrap_or(type_name);
            let name = path.rsplit("::").next().unwrap_or(path);
            let _ = writeln!(
                dump,
                "{:indent$}{name} [{}, {}, {}, {}]",
                "",
                rect.x0,
                rect.y0,
                rect.x1,
                rect.y1,
                indent = depth * 2
            );
        });
        dump
    }
}

impl Screen {
    /// Creates what the lent surface of `app` shows before its first frame,
    /// and watches for its wakes.
    fn new(app: &App) -> Screen {
        let woken = Rc::new(Cell::new(false));
        app.set_wake_callback({
            let woken = Rc::clone(&woken);
            move || woken.set(true)
        });
        let (width, height) = app.surface_size();
        Screen {
            renderer: CpuRenderer::new(width, height),
            direct: XrgbRenderer::new(width, height),
            buffer: vec![0; width as usize * height as usize],
            framed: false,
            list: DisplayList::new(),
            externals: ExternalTable::default(),
            damage: Vec::new(),
            scale: 1.0,
            clear_color: Color::TRANSPARENT,
            woken,
        }
    }

    fn size(&self) -> (u32, u32) {
        (self.renderer.width(), self.renderer.height())
    }

    /// Runs one frame of the lent surface of `app` and draws its damage.
    fn frame(&mut self, app: &mut App) -> FrameReport {
        let Screen {
            renderer,
            direct,
            buffer,
            framed,
            list,
            externals,
            damage,
            scale,
            clear_color,
            woken,
        } = self;
        woken.set(false);
        app.run_tasks();
        let (width, height) = app.surface_size();
        if (renderer.width(), renderer.height()) != (width, height) {
            renderer.resize(width, height);
            direct.resize(width, height);
            buffer.resize(width as usize * height as usize, 0);
        }
        let full = {
            let output = app.frame();
            let held = renderer.held();
            renderer.render_moved(&output);
            direct.render_into_moved(&output, buffer, held);
            *list = output.list.clone();
            externals.clone_from(output.externals);
            *damage = output.damage.to_vec();
            *scale = output.scale;
            *clear_color = output.clear_color;
            *framed = true;
            output.full
        };

        let stats = app.stats();
        FrameReport {
            damage: damage.clone(),
            full,
            nodes_painted: stats.nodes_painted,
            layout_ran: stats.layout_ran,
            clear_color: *clear_color,
        }
    }

    fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.renderer.width() || y >= self.renderer.height() {
            return None;
        }
        let at = (y as usize * self.renderer.width() as usize + x as usize) * 4;
        let bytes = self.renderer.pixels().get(at..at + 4)?;
        Some([bytes[0], bytes[1], bytes[2], bytes[3]])
    }

    fn ink_bounds(&self) -> Option<Rect> {
        // The surface holds premultiplied pixels, rounded as the renderer
        // rounds them.
        let clear = self.clear_color;
        let alpha = u32::from(clear.a);
        let premultiply = |channel: u8| ((u32::from(channel) * alpha + 127) / 255) as u8;
        let clear = [
            premultiply(clear.r),
            premultiply(clear.g),
            premultiply(clear.b),
            clear.a,
        ];
        let (width, height) = (self.renderer.width(), self.renderer.height());
        let mut bounds: Option<(u32, u32, u32, u32)> = None;
        for y in 0..height {
            for x in 0..width {
                if self.pixel(x, y) == Some(clear) {
                    continue;
                }
                let (x0, y0, x1, y1) = bounds.unwrap_or((x, y, x, y));
                bounds = Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
            }
        }
        bounds.map(|(x0, y0, x1, y1)| {
            Rect::new(x0 as f32, y0 as f32, (x1 + 1) as f32, (y1 + 1) as f32)
        })
    }

    fn assert_matches_full_repaint(&self) {
        assert!(
            self.framed,
            "assert_matches_full_repaint compares against the last frame, so call \
             Harness::frame first"
        );
        let width = self.renderer.width();
        let height = self.renderer.height();
        let mut full = CpuRenderer::new(width, height);
        full.render(&FrameOutput {
            list: &self.list,
            externals: &self.externals,
            damage: &[PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            }],
            full: true,
            clear_color: self.clear_color,
            scale: self.scale,
        });
        assert_surfaces_equal(
            &self.renderer,
            &full,
            &self.damage,
            "the damaged surface differs from a full repaint",
            "full.png",
        );
        let expected = full.pixels().as_chunks::<4>().0;
        if let Some(pixel) =
            self.buffer
                .iter()
                .zip(expected)
                .position(|(&shown, &[red, green, blue, _])| {
                    shown != u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue)
                })
        {
            let (x, y) = (pixel % width as usize, pixel / width as usize);
            panic!(
                "the window buffer drawn from damage differs from a full repaint at \
                 pixel ({x}, {y}): drawn {:#08x}, expected premultiplied RGBA {:?}. \
                 The damage of the last frame was {:?}.",
                self.buffer[pixel], expected[pixel], self.damage
            );
        }
    }
}

/// A surface next to the root of a [`Harness`], lent by [`Harness::surface`].
pub struct SurfaceHarness<'a> {
    app: SurfaceMut<'a>,
    screen: &'a mut Screen,
}

impl SurfaceHarness<'_> {
    /// Returns the app, whose methods act on this surface.
    pub fn app(&mut self) -> &mut App {
        &mut self.app
    }

    /// Runs one frame like [`Harness::frame`].
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`App::frame`].
    pub fn frame(&mut self) -> FrameReport {
        self.screen.frame(&mut self.app)
    }

    /// Returns whether a signal write woke the surface since its last frame
    /// began, like [`Harness::woken`]. Writes from before the first loan do
    /// not count.
    pub fn woken(&self) -> bool {
        self.screen.woken.get()
    }

    /// Sends one input event to the surface.
    pub fn event(&mut self, event: InputEvent) {
        self.app.handle_event(event);
    }

    /// Moves the pointer to `position` and clicks the primary button there.
    pub fn click(&mut self, position: Point) {
        let button = PointerButton::Primary;
        self.event(InputEvent::pointer_moved(position));
        self.event(InputEvent::pointer_down(position, button));
        self.event(InputEvent::pointer_up(position, button));
    }

    /// Returns a pixel like [`Harness::pixel`].
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        self.screen.pixel(x, y)
    }

    /// Encodes the surface as a PNG image, like [`Harness::png`].
    ///
    /// # Panics
    ///
    /// Panics when the PNG encoder fails.
    pub fn png(&self) -> Vec<u8> {
        self.screen.renderer.encode_png()
    }

    /// Asserts that the surface equals a full repaint of its last frame, like
    /// [`Harness::assert_matches_full_repaint`].
    ///
    /// # Panics
    ///
    /// Panics at the first pixel that differs, or when no frame has run yet.
    pub fn assert_matches_full_repaint(&self) {
        self.screen.assert_matches_full_repaint();
    }
}

/// Panics when the two surfaces differ, at the first pixel that does.
///
/// The panic names the pixel, both values and `damage`, which is the damage of
/// the frame that produced `damaged`, and writes both images to
/// [`failure_directory`] with the damaged image called `damaged.png` and the
/// expected one `expected_name`.
fn assert_surfaces_equal(
    damaged: &CpuRenderer,
    expected: &CpuRenderer,
    damage: &[PixelRect],
    note: &str,
    expected_name: &str,
) {
    let width = damaged.width();
    let damaged_bytes = damaged.pixels();
    let expected_bytes = expected.pixels();
    let (damaged_pixels, _) = damaged_bytes.as_chunks::<4>();
    let (expected_pixels, _) = expected_bytes.as_chunks::<4>();
    let Some(pixel) = damaged_pixels
        .iter()
        .zip(expected_pixels)
        .position(|(damaged, expected)| damaged != expected)
    else {
        return;
    };
    let x = pixel % width as usize;
    let y = pixel / width as usize;
    let damaged_pixel = damaged_pixels[pixel];
    let expected_pixel = expected_pixels[pixel];
    let written = write_failure_images(damaged, expected, expected_name);
    panic!(
        "{note} at pixel ({x}, {y}): damaged {damaged_pixel:?}, expected \
         {expected_pixel:?}. The damage of the last frame was {damage:?}. \
         {written}"
    );
}

/// Writes both surfaces to [`failure_directory`] and returns a sentence
/// describing the result, for the panic message.
fn write_failure_images(
    damaged: &CpuRenderer,
    expected: &CpuRenderer,
    expected_name: &str,
) -> String {
    let directory = failure_directory();
    if let Err(error) = std::fs::create_dir_all(&directory) {
        return format!("Could not create {}: {error}.", directory.display());
    }
    let directory = std::fs::canonicalize(&directory).unwrap_or(directory);
    for (name, renderer) in [("damaged.png", damaged), (expected_name, expected)] {
        let path = directory.join(name);
        if let Err(error) = std::fs::write(&path, renderer.encode_png()) {
            return format!("Could not write {}: {error}.", path.display());
        }
    }
    format!("Wrote both images to {}.", directory.display())
}

/// Returns the directory that holds the images of a failed comparison for the
/// test that is running, as the crate documentation describes it.
fn failure_directory() -> PathBuf {
    let project = std::env::current_dir().unwrap_or_default();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .filter(|target| !target.is_empty())
        .unwrap_or_else(|| "target".into());
    let mut hasher = DefaultHasher::new();
    project.hash(&mut hasher);
    let name = project.file_name().unwrap_or_default().to_string_lossy();
    let caller = format!("{}-{:016x}", path_component(&name), hasher.finish());
    project
        .join(target)
        .join("smudge-test-failures")
        .join(caller)
        .join(path_component(
            std::thread::current().name().unwrap_or("unknown"),
        ))
}

/// Returns `name` as one path component, with every character that a path
/// might not hold replaced.
fn path_component(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
                character
            } else {
                '-'
            }
        })
        .collect()
}

/// A bundled color test face with different small and large bitmap strikes.
///
/// The 40 px strike is red and the 20 px strike is blue. The heart's large
/// bitmap is deliberately damaged. The source is the OFL color test face.
pub const COLOR_STRIKES_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeColorStrikesTest.ttf");

/// The bundled bitmap test face with a synthetic premultiplied soft fill.
pub const BGRA_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeBgraTest.ttf");

/// Same COLR test face, with an unused record before its first palette.
pub const OFFSET_PALETTE_FONT: &[u8] =
    include_bytes!("../assets/fonts/SmudgeOffsetPaletteTest.ttf");

/// Bundled sbix fixture tagged with the platform font name to test its fixed offset.
pub const SBIX_BASELINE_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeSbixBaselineTest.ttf");

/// A COLR fixture whose declared first palette extends beyond its color records.
pub const INVALID_PALETTE_FONT: &[u8] =
    include_bytes!("../assets/fonts/SmudgeInvalidPaletteTest.ttf");

/// A COLR fixture whose heart paints nothing in COLRv1 but has a visible fallback.
pub const EMPTY_PAINT_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeEmptyPaintTest.ttf");

/// A COLRv1 glyph whose paint names an unreadable outline, with a COLRv0 fallback.
pub const MISSING_PAINT_OUTLINE_FONT: &[u8] =
    include_bytes!("../assets/fonts/SmudgeMissingPaintOutlineTest.ttf");

/// A COLRv0 glyph with matching red palette and foreground silhouettes.
pub const COLR_ALPHA_OVERLAP_FONT: &[u8] =
    include_bytes!("../assets/fonts/SmudgeColrAlphaOverlapTest.ttf");

/// An OFL subset with square and asymmetric EBDT masks beside CBDT and sbix.
pub const MONO_STRIKES_FONT: &[u8] = include_bytes!("../assets/fonts/SmudgeMonochromeTest.ttf");

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
