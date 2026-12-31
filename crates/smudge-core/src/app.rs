//! The application: the single entry point that runs a frame from reactive
//! effects to damage.
//!
//! An [`App`] owns the reactive runtime and one or more surfaces, each with a
//! widget tree, an update queue and damage of its own. [`App::frame`] runs the
//! whole pipeline in order, so a window, a headless test and a benchmark all
//! drive the same code.
//!
//! The surface the app was created with is its root. [`App::surface_mut`]
//! lends another one, on which every method then acts.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use web_time::Instant;

use crate::editor::EditorOrigin;
use crate::element::IntoElement;
use crate::geometry::{Color, PixelRect, Point, Rect, Size};
use crate::input::{EventTime, Handled, InputEvent, Key, Modifiers, Pointer, PointerKind};
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
use crate::moves;
use crate::paint::{DisplayList, ExternalTable, FrameKey, FrameMoves};
use crate::reactive::runtime::Scope;
use crate::reactive::{self, DeferredWakes, Owner, Read, RenderEffect};
use crate::semantics::{A11yChanges, Announcement, SemanticsNode};
use crate::style::{Direction, WritingDirection};
use crate::theme::{ColorScheme, ColorValue, Theme};
use crate::timer::{self, Clock, TimerBook};
use crate::tree::paint_pass::LateClipRetest;
use crate::tree::picture::Canvas;
use crate::tree::{WidgetId, WidgetTree};
use crate::widget_text::WidgetText;
use crate::window::{PopupPlace, SurfaceId};

mod activation;
#[cfg(not(target_arch = "wasm32"))]
mod drags;
mod editor;
#[cfg(not(target_arch = "wasm32"))]
mod open;
#[cfg(not(target_arch = "wasm32"))]
mod pictures;
mod surfaces;

pub use crate::restore::{on_save_state, restored_state};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use activation::Activations;
pub use activation::{Activation, on_activate};
#[cfg(not(target_arch = "wasm32"))]
pub use drags::{DragOut, DragPreview};
pub use surfaces::SurfaceMut;
use surfaces::{Held, Others, Surface, SurfaceOwner};

/// How many flush and apply rounds can run without settling or reducing a rejected batch.
const MAX_FLUSH_ROUNDS: u32 = 16;

enum RevealSettlement {
    Settled,
    Pending,
    Rejected,
}

/// How much of the surface a frame repaints.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum RepaintMode {
    /// Repaint only the pixels that changed since the previous frame.
    #[default]
    Damage,
    /// Repaint the whole surface on every frame.
    Full,
}

/// What [`App::remount`] kept of the build it replaced.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Remounted {
    /// Whether the node that held the keyboard focus has a counterpart in
    /// the new build that took the focus back.
    pub focus_restored: bool,
    /// How many signals of the new build took the value of their
    /// counterpart in the old one, during the remount itself. Only a remount
    /// after a hot patch carries values, so it is zero otherwise.
    pub signals_kept: usize,
    /// How many values of the old build no signal of the new one claimed
    /// during the remount. Rows and branches that mount in the frames after
    /// it may still claim them, and the rest start from their initial
    /// values.
    pub signals_left: usize,
}

/// The settings an [`App`] starts with.
#[derive(Clone, Debug)]
pub struct AppConfig {
    /// The size of the window in logical pixels.
    pub viewport: Size,
    /// The number of physical pixels per logical pixel. Non-finite or
    /// non-positive values are replaced with 1.0 when the app starts.
    pub scale: f32,
    /// The color a renderer fills the surface with before replaying the display list.
    /// Tokens resolve in the root scope after bindings settle and must be defined
    /// before the first frame. Translucent token colors are rendered opaque.
    pub clear_color: ColorValue,
    /// How much of the surface each frame repaints.
    pub repaint: RepaintMode,
}

/// What a renderer draws for one frame.
#[derive(Debug)]
pub struct FrameOutput<'a> {
    /// The operations to replay, in paint order.
    pub list: &'a DisplayList,
    /// External content referenced by the list, for replay on the calling thread.
    pub externals: &'a ExternalTable,
    /// The physical rectangles that changed since the previous frame.
    pub damage: &'a [PixelRect],
    /// Whether the frame repaints the whole surface.
    pub full: bool,
    /// The color the surface starts from, before `list` is replayed.
    pub clear_color: Color,
    /// The number of physical pixels per logical pixel.
    pub scale: f32,
}

impl FrameOutput<'_> {
    /// Returns the key of the frame that this draws, while it still is what the
    /// app handed out.
    ///
    /// It is `None` when the app did not build the list or something changed it
    /// since. It is also `None` when another field differs from what the app
    /// handed out, except that the damage may cover more: each of the frame's
    /// rectangles has to lie inside one of [`FrameOutput::damage`]. A frame that
    /// changed no pixel has no key either.
    ///
    /// Code that keeps the pixels of earlier frames compares the keys with
    /// [`FrameKey::follows`] before it draws less than the whole frame.
    pub fn key(&self) -> Option<FrameKey> {
        self.list.key(self)
    }

    /// Returns [`DisplayList::moves`] when this output still is the frame they
    /// lead to, with no more damage than it had, and `held` is the frame they
    /// start from.
    #[doc(hidden)]
    pub fn moves_from(&self, held: Option<FrameKey>) -> Option<&FrameMoves> {
        let moves = self.list.moves()?;
        let same = held == Some(moves.from)
            && self.key() == Some(moves.to)
            && self.list.recorded_damage() == self.damage;
        same.then_some(moves)
    }
}

/// How long each step of the last frame took and how much work it did.
///
/// New measurements may be added, so the struct cannot be built with a
/// literal outside this crate.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FrameStats {
    /// Time spent running reactive effects and applying their updates.
    pub flush: Duration,
    /// Time spent in the layout pass.
    pub layout: Duration,
    /// Time spent in the paint pass.
    pub paint: Duration,
    /// Time spent rebuilding the display list.
    pub list: Duration,
    /// Time spent converting and merging the damage.
    pub damage: Duration,
    /// Whether the layout pass ran the layout engine.
    pub layout_ran: bool,
    /// How many nodes the paint pass regenerated.
    pub nodes_painted: u32,
    /// How many physical rectangles the damage holds.
    pub damage_rects: u32,
    /// How many physical pixels the damage covers, counting an overlap once per
    /// rectangle.
    pub damage_pixels: u64,
    /// How many physical pixels the damage covered before the merge step
    /// collapsed the rectangles, counting an overlap once per rectangle and
    /// saturating at `u64::MAX`.
    ///
    /// Together with [`FrameStats::damage_pixels`] this shows what the merge
    /// step traded: rectangles for area.
    pub damage_pixels_before_merge: u64,
    /// How many flush and apply rounds the frame ran, saturating at `u32::MAX`.
    pub flush_rounds: u32,
    /// How many times the layout pass asked a widget for its size, counting
    /// a question it answered from the sizes the widget gave before.
    ///
    /// Nested containers that ask a child for its size under several
    /// constraints show here as several questions per child.
    pub measure_queries: u32,
    /// How many of [`FrameStats::measure_queries`] the layout pass answered
    /// from the sizes that the widgets gave before, without asking them.
    pub layout_cache_hits: u32,
    /// How many tasks the last call to [`App::run_tasks`] polled.
    pub tasks_polled: u32,
    /// How many ready tasks the last call to [`App::run_tasks`] left to the
    /// next one, because it reached its limit.
    pub tasks_deferred: u32,
}

/// One window's widget tree, reactive runtime and frame pipeline.
///
/// The app owns everything the frame touches. [`App::frame`] is the only method
/// that mutates the tree, and it does so in one fixed order, so an effect never
/// observes a half-applied frame.
///
/// Window setting changes store the effective value in the window book and
/// tree before notifying widgets. A widget can read the new value directly
/// or through a memo. The change delivers redraw wakes after widget dispatch.
/// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
///
/// # Examples
///
/// ```
/// use smudge_core::app::{App, AppConfig, RepaintMode};
/// use smudge_core::geometry::{Color, Size};
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
///
/// let mut app = App::new(
///     AppConfig {
///         viewport: Size {
///             width: 320.0,
///             height: 200.0,
///         },
///         scale: 1.0,
///         clear_color: Color::WHITE.into(),
///         repaint: RepaintMode::Damage,
///     },
///     || panel().width(px(120.0)).height(px(40.0)).background(Color::BLACK),
/// );
///
/// let full = app.frame().full;
/// assert!(full, "the first frame repaints the whole surface");
/// assert_eq!(app.stats().damage_rects, 1);
///
/// let empty = app.frame().damage.is_empty();
/// assert!(empty, "a frame with no changes damages nothing");
/// ```
pub struct App {
    /// The surfaces other than the one in `surface`, which go before it.
    others: Others,
    /// The surface the methods act on: the root, unless a [`SurfaceMut`]
    /// lends another one.
    surface: Held,
    /// What the surfaces share: the commands and requests their code queued,
    /// and the bindings that reach all of them.
    shared: Rc<RefCell<crate::window::SharedBook>>,
    #[cfg(feature = "devtools")]
    desktop_theme: Option<crate::stylesheet::cascade::DesktopLoad>,
    #[cfg(feature = "devtools")]
    desktop_load_revision: u64,
    /// The callback that runs at the start of every frame of the root
    /// surface.
    tick: Option<Box<dyn FnMut(Instant)>>,
    /// The timers of the app and the clock they read.
    timers: Rc<RefCell<TimerBook>>,
    /// What animations take for the time.
    motion: MotionTime,
    /// The channels other threads send values through, and the book the
    /// frame drains them from.
    channels: Rc<RefCell<crate::channel::ChannelBook>>,
    /// The hot patch hooks the app registered, which the root owner reaches
    /// through a weak link, like the timers and the channels.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    hooks: Rc<RefCell<crate::hot::HotPatchBook>>,
    /// Whether motion is reduced, as the app itself set it, which wins over
    /// the system's setting.
    reduced_motion_app: Option<bool>,
    /// Whether the system asks for reduced motion, as the windowing layer
    /// last reported it.
    reduced_motion_system: bool,
    /// The languages that the app has texts in.
    languages: Vec<String>,
    /// The owner of the root surface, whichever surface is lent. The theme
    /// bindings and everything [`App::configure`] creates live under it,
    /// across every remount.
    root: Owner,
    /// The name of the root surface.
    root_id: SurfaceId,
    /// The clipboard the app's handlers copy and paste through, when one is
    /// installed.
    clipboard: Option<crate::clipboard::Slot>,
    /// A drag that began and that nobody took yet.
    #[cfg(not(target_arch = "wasm32"))]
    leaving: Option<DragOut>,
    /// The drag that the window system runs.
    #[cfg(not(target_arch = "wasm32"))]
    carried: Option<drags::Carried>,
    /// Whether a surface closed that is not dropped yet.
    #[cfg(not(target_arch = "wasm32"))]
    any_closed: bool,
    /// How many flushes there were, which decides whose waiting updates are
    /// applied next.
    #[cfg(not(target_arch = "wasm32"))]
    flushes: usize,
}

/// How many flushes a surface without frames queues updates from before its
/// tree takes them.
#[cfg(not(target_arch = "wasm32"))]
const MAX_BACKLOG: usize = 32;

/// The time that the animations of every surface move by. It stands still
/// while the app is not active, so they go on where they were.
struct MotionTime {
    /// How long it stood still before.
    lost: Duration,
    /// Since when it stands still, or `None` while it runs.
    still: Option<Instant>,
    /// When code of the app last ran for an input, a message, a timer or a frame.
    /// The tick gets no time before it, while animations keep the even steps
    /// of the frames.
    handled: Instant,
}

impl MotionTime {
    /// Returns the times that a frame at `time` counts as, for the app, for
    /// the flings and for the animations of its surface.
    fn of_frame(&self, time: Instant) -> [Instant; 3] {
        let moving = self.still.unwrap_or(time).min(time);
        let motion = moving.checked_sub(self.lost).unwrap_or(moving);
        [time.max(self.handled), moving, motion]
    }
}

impl App {
    /// Creates an app and mounts the element that `build` returns.
    ///
    /// Installs the reactive runtime on the calling thread, then runs `build`
    /// and mounts its element inside an owner that lives until the app drops
    /// or [`App::remount`] replaces the tree, so every binding sees the
    /// context that `build` provides. The mounted tree is laid out and
    /// painted by the first call to [`App::frame`], which repaints the whole
    /// surface.
    ///
    /// Conditional children, keyed rows, overlays and kept placements build
    /// their content when their pending mount is applied. Dropping the app
    /// releases pending mounts and their captures without calling the builders
    /// or running a final frame. Captures shared elsewhere keep their usual
    /// lifetimes.
    ///
    /// Each application has an independent owner tree, context and redraw
    /// callback, even when constructed inside another owner. Bindings can
    /// still subscribe to signals shared explicitly between applications.
    /// Dropping the app requests child-first cleanup of its root, even if
    /// another handle to that root survives. If the initial build unwinds,
    /// it requests the same cleanup.
    ///
    /// Timers read the operating system's clock. Use [`App::with_clock`] to
    /// run them on another one.
    pub fn new<E: IntoElement>(config: AppConfig, build: impl FnOnce() -> E) -> App {
        App::with_clock(config, Clock::system(), build)
    }

    /// Creates an app like [`App::new`] whose timers and tick callback read
    /// `clock`.
    ///
    /// The clock is in place before `build` runs, so a timer that `build`
    /// creates is scheduled on it too. A test passes a
    /// [`VirtualClock`](crate::timer::VirtualClock) and advances it by hand.
    pub fn with_clock<E: IntoElement>(
        config: AppConfig,
        clock: Clock,
        build: impl FnOnce() -> E,
    ) -> App {
        App::prepared(config, clock, |_| {}, build)
    }

    /// Creates an app like [`App::with_clock`] and runs `prepare` with it
    /// before `build`.
    ///
    /// The windowing layer reports there what `build` may read already, such
    /// as what [`App::set_capabilities`] tells.
    pub fn prepared<E: IntoElement>(
        mut config: AppConfig,
        clock: Clock,
        prepare: impl FnOnce(&mut App),
        build: impl FnOnce() -> E,
    ) -> App {
        if !config.scale.is_finite() || config.scale <= 0.0 {
            config.scale = 1.0;
        }
        reactive::init();
        let started = clock.now();
        let lifetime = SurfaceOwner(Owner::root());
        let root = &lifetime.0;
        let timers = Rc::new(RefCell::new(TimerBook::new(clock)));
        root.data().timer_book.replace(Some(Rc::downgrade(&timers)));
        let channels = Rc::new(RefCell::new(crate::channel::ChannelBook::default()));
        root.data()
            .channel_book
            .replace(Some(Rc::downgrade(&channels)));
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        let hooks = Rc::new(RefCell::new(crate::hot::HotPatchBook::new()));
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        root.data()
            .hot_patch_book
            .replace(Some(Rc::downgrade(&hooks)));
        let mut tree = WidgetTree::new();
        tree.set_epoch(started);
        let shared = Rc::new(RefCell::new(crate::window::SharedBook::new(root)));
        let root = root.clone();
        let surface = Surface::new(SurfaceId::next(), lifetime, tree, config, started, &shared);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let handle = crate::window::WindowHandle::named(surface.id, &shared);
            handle.report(crate::window::SurfaceState::Open);
            shared.borrow_mut().root = Some(handle);
        }
        let mut app = App {
            others: Others::default(),
            root,
            root_id: surface.id,
            surface: surface.into(),
            shared,
            #[cfg(feature = "devtools")]
            desktop_theme: None,
            #[cfg(feature = "devtools")]
            desktop_load_revision: 0,
            tick: None,
            timers,
            motion: MotionTime {
                lost: Duration::ZERO,
                still: None,
                handled: started,
            },
            channels,
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            hooks,
            reduced_motion_app: None,
            reduced_motion_system: false,
            languages: Vec::new(),
            clipboard: None,
            #[cfg(not(target_arch = "wasm32"))]
            leaving: None,
            #[cfg(not(target_arch = "wasm32"))]
            carried: None,
            #[cfg(not(target_arch = "wasm32"))]
            any_closed: false,
            #[cfg(not(target_arch = "wasm32"))]
            flushes: 0,
        };
        prepare(&mut app);
        app.surface.mount(build);
        app
    }

    /// Runs `setup` with the app under its root owner, which lives for as
    /// long as the app does and survives every remount.
    ///
    /// This is the step the window calls once after the first build mounted
    /// and before the first frame. Channels, timers and hot patch hooks that `setup`
    /// creates directly belong to the root owner, so they outlive every build: a
    /// remount cleans up the build's owner and leaves these running. A
    /// repeating timer created here should be detached, so dropping the
    /// `setup` scope does not cancel it.
    ///
    /// Outside the window this gives long-lived registration a scope of its
    /// own, for the same reason.
    pub fn configure(&mut self, setup: impl FnOnce(&mut App)) {
        let root = self.root.clone();
        root.with(|| setup(self));
    }

    /// Returns the name of the surface the app was created with, which lives
    /// as long as the app does.
    pub fn root_surface(&self) -> SurfaceId {
        self.root_id
    }

    /// Throws the whole tree away and mounts the element that `build` returns
    /// in its place.
    ///
    /// Everything the previous build created goes with its tree: the
    /// signals, memos and effects, the timers, and the channels, whose
    /// senders return an error once channel cleanup runs. The node owners'
    /// cleanup functions run as they do when a [`show`](crate::element::show)
    /// child unmounts. What was created outside the build stays: signals
    /// created before the app or with no owner, stylesheet and scheme bindings, the tick callback, the clipboard, the wake
    /// callbacks and the window state. So a build that reads its state from
    /// signals kept outside it draws that state again, through whatever code
    /// `build` runs now.
    ///
    /// The tree's own state starts over. A held press ends as
    /// [`App::release_press`] ends it. Its node hears `on_pointer_cancel`
    /// or, if unset, `on_pointer_up` before it goes. The release that follows
    /// reaches no handler. The old tree loses hover, focus traps and
    /// autofocus requests. The remount hovers the new node under the pointer
    /// before it returns.
    /// The focus moves to the node that sits at the same child indices from
    /// the root as the focused node did, when that node is focusable, can
    /// hold the focus and lies inside the active focus trap, if any. Its
    /// `on_focus` hears `true`, the remount scrolls it into view before it
    /// returns, as [`Element::on_reveal`](crate::element::Element::on_reveal)
    /// describes, and the autofocus requests of the new build's visible
    /// nodes are dropped, so the restored focus stays. A request
    /// whose node is hidden waits as usual. Without a restored focus, an
    /// autofocus request takes it as on a first mount. The keyboard
    /// navigation mode is kept.
    ///
    /// Updates queued before the call reach no node, because every id they
    /// name is gone, except an app-level stylesheet or scheme binding, which
    /// still lands. Pending mounts for the old tree release their captures
    /// without calling their builders. Updates from the new build apply at
    /// once, so the restored focus can find a node that a
    /// [`show`](crate::element::show) or [`for_each`](crate::element::for_each)
    /// mounts. The new tree is laid out before this returns, so input that
    /// arrives before the next frame hits it. The next frame lays it out
    /// again after its flush and scrolls the focused node into view again,
    /// unless a press comes first, so the signals that handlers wrote during
    /// the remount move the layout and the scroll before anything paints.
    /// That frame repaints the whole surface, and the next
    /// [`App::take_a11y_changes`] reports a reset, so an accessibility
    /// backend rebuilds its tree.
    ///
    /// The call needs the app itself, so it happens between frames and
    /// between events, where the windowing layer and a test hold the app.
    /// A handler, a timer, a channel handler, an effect or the tick callback
    /// runs while the app is borrowed for a frame or an event and cannot
    /// reach it, so a remount never interrupts a running frame.
    ///
    /// A remount is how a patched build replaces a running one, and it is
    /// just as useful without that: an action that resets the interface to
    /// its first state keeps the application's data in signals outside the
    /// build and remounts the same build.
    ///
    /// With the `hot-reload` feature on Linux, the remount that follows a
    /// hot patch carries the values of the signals the old build created
    /// into the new one. A signal the new build creates while it mounts
    /// takes over the old build's signal with the same key: the path of its
    /// owner from the build's owner, each owner by its place among its
    /// parent's live children when it was created, the source file that
    /// called [`RwSignal::new`] or [`signal_local`], its ordinal among the
    /// signals of that file and type under that owner, and its type. The
    /// owners of a [`for_each`](crate::element::for_each) row go by the
    /// row's key, so a row finds its values wherever the rows moved, and a
    /// value crosses only to the row of a key equal to its old row's. Two
    /// siblings that stand alike, two rows whose keys hash alike or two
    /// owners that took one place at different times, carry nothing. The
    /// line is not part of the key, so a line added above a signal keeps its
    /// value, while two signals of one type in one owner and file that swap
    /// places swap their values. The new signal adopts the old one's
    /// storage, so a handle kept from the old build names it too.
    ///
    /// A value is carried only when its type kept its size, its alignment
    /// and, as the patch builder reports through `hot::note_kept_types`, the
    /// layout the live values hold. The builder never vouches for a type
    /// that holds a signal, an owner, an effect, a timer or a channel, whose
    /// handles would point into the old build, nor for one that holds a
    /// trait object, whose contents no layout of the holder describes, nor
    /// for a type whose probe
    /// the binary the app started with lacks, such as one first used after
    /// a patch, or one a patch reaches through a copy of the probe no
    /// earlier build compiled. The parts of the new build that mount in the
    /// frames after the remount, such as a list's rows, claim their values
    /// then: the offer lasts until every value was claimed or two frames in
    /// a row claim none. A signal a handler, an effect or a timer creates
    /// never claims a value. Every other remount, and a signal no key
    /// matches, starts from the value the new build gives it.
    ///
    /// [`RwSignal::new`]: crate::reactive::RwSignal::new
    /// [`signal_local`]: crate::reactive::signal_local
    ///
    /// Returns what the remount kept: whether the focus came back, and how
    /// many values the new build's signals took over. See [`Remounted`].
    ///
    /// # Panics
    ///
    /// Panics when `build` panics, or when code the remount runs for the
    /// application panics: a cleanup function, the `on_pointer_cancel` or
    /// `on_pointer_up` handler of a held press, an `on_hover` handler of the
    /// old tree when the press ends or of the new tree under the pointer, an
    /// `on_focus` handler, an
    /// `on_reveal` handler or a widget's bind function.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let width = RwSignal::new(30.0);
    /// let build = {
    ///     let width = width.clone();
    ///     move || panel().child(panel().width(move || px(width.get())).height(px(10.0)))
    /// };
    /// let mut app = App::new(
    ///     AppConfig {
    ///         viewport: Size {
    ///             width: 120.0,
    ///             height: 80.0,
    ///         },
    ///         scale: 1.0,
    ///         clear_color: Color::WHITE.into(),
    ///         repaint: RepaintMode::Damage,
    ///     },
    ///     build.clone(),
    /// );
    /// app.frame();
    ///
    /// width.set(50.0);
    /// app.remount(build);
    /// assert!(app.frame().full, "a remount repaints the whole surface");
    ///
    /// let mut widths = Vec::new();
    /// app.visit_nodes(|_, _, rect| widths.push(rect.x1 - rect.x0));
    /// assert_eq!(widths[1], 50.0, "the signal kept outside the build kept its value");
    /// ```
    pub fn remount<E: IntoElement>(&mut self, build: impl FnOnce() -> E) -> Remounted {
        // The values are taken before the tree is unmounted, which cleans
        // up the owners of the nodes it removes.
        // An offer an earlier remount left ends first, so its values never
        // reach this build. The patch's list of kept types is taken before,
        // since ending the offer drops values whose drop can run any code,
        // a remount of another app included.
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        let carried = {
            let kept = crate::hot::take_kept();
            self.surface.carrying = None;
            kept.map(|kept| crate::reactive::carry::take(self.surface.build_owner.data(), kept))
        };
        let focus = self.surface.tree.focus_path();
        #[cfg(feature = "devtools")]
        self.surface
            .remounted_externals
            .get_or_insert_with(|| self.surface.tree.externals().clone());
        self.surface.tree.unmount_root();
        #[cfg(not(target_arch = "wasm32"))]
        self.surface.drop_frame();
        self.surface.build_owner.cleanup();
        self.surface.tree.retire_stale_reveals();
        self.surface.build_owner = self.surface.owner.0.child();
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        {
            self.surface.carrying =
                carried.map(|taken| taken.offer(self.surface.build_owner.data()));
        }
        {
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            let _mounting =
                crate::reactive::carry::Mounting::enter(self.surface.build_owner.data());
            self.surface.mount(build);
            #[cfg(not(target_arch = "wasm32"))]
            self.surface.show_frame();
            self.surface.queue.apply(&mut self.surface.tree, false);
        }
        self.surface.tree.finish_kept_moves();
        let focus_restored = focus.is_some_and(|path| self.surface.tree.restore_focus(&path));
        // Input that arrives before the next frame hits the new tree, so it
        // is laid out now, and that frame lays it out again after its flush.
        self.surface.tree.layout_ahead(self.surface.config.viewport);
        self.surface.force_full = true;
        self.surface.ime_reset = true;
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        let (signals_kept, signals_left) = self
            .surface
            .carrying
            .as_ref()
            .map_or((0, 0), |offer| offer.counts());
        #[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
        let (signals_kept, signals_left) = (0, 0);
        Remounted {
            focus_restored,
            signals_kept,
            signals_left,
        }
    }

    /// Changes the viewport and the scale, and makes the next frame repaint the
    /// whole surface.
    ///
    /// The viewport is in logical pixels and the scale is the number of
    /// physical pixels per logical pixel. A viewport that differs from the last
    /// one also runs the layout pass again. A non-finite or non-positive
    /// scale leaves the current scale unchanged.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_viewport(&mut self, viewport: Size, scale: f32) {
        self.surface.config.viewport = viewport;
        self.surface.force_full = true;
        self.surface.key.epoch = self.surface.key.epoch.wrapping_add(1);
        if scale.is_finite() && scale > 0.0 {
            self.surface.config.scale = scale;
            DeferredWakes::run(|writes| {
                writes.set(&self.surface.window.borrow().scale, scale);
                self.surface.tree.set_scale(scale);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            self.size_picture(shown, viewport);
        }
    }

    #[cfg(test)]
    pub(crate) fn tree(&self) -> &WidgetTree {
        &self.surface.tree
    }

    /// Changes how much of the surface each frame repaints, and makes the next
    /// frame repaint the whole surface.
    pub fn set_repaint_mode(&mut self, mode: RepaintMode) {
        self.surface.config.repaint = mode;
        self.surface.force_full = true;
    }

    /// Says whether the frames of this surface name the areas that changed,
    /// as they do at first. Without them, [`FrameOutput::damage`] is the whole
    /// surface in every frame that changed a pixel, and empty in any other.
    /// With [`RepaintMode::Full`] it is the whole surface in every frame.
    ///
    /// This is for a renderer that draws every changed frame as a whole. It
    /// saves the time that finding a small set of areas takes, and most of all
    /// when many widgets move at once, as they do in a list that scrolls. The
    /// statistics then count the whole surface as well.
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, PixelRect, Size};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let width = RwSignal::new(10.0);
    /// let grown = width.clone();
    /// let config = AppConfig {
    ///     viewport: Size::new(200.0, 100.0),
    ///     scale: 1.0,
    ///     clear_color: Color::WHITE.into(),
    ///     repaint: RepaintMode::Damage,
    /// };
    /// let mut app = App::new(config, move || {
    ///     let bar = panel().background(Color::BLACK).height(px(10.0));
    ///     panel().child(bar.width(move || px(grown.get())))
    /// });
    /// app.set_damage_areas(false);
    /// app.frame();
    /// width.set(20.0);
    /// let whole = PixelRect { x: 0, y: 0, width: 200, height: 100 };
    /// assert_eq!(app.frame().damage, [whole]);
    /// assert!(app.frame().damage.is_empty());
    /// ```
    pub fn set_damage_areas(&mut self, areas: bool) {
        self.surface.damage.set_areas(areas);
    }

    /// Makes the display lists of this surface name the parts that draw the
    /// same as before, as [`DisplayItem::Piece`](crate::paint::DisplayItem::Piece)
    /// describes, from the next one on.
    ///
    /// This is for a renderer that keeps what it made of a part. A part is as
    /// much of the tree as possible that has not changed since the list before.
    /// What a scroll container holds is always parted, so its rows stay the same
    /// while they move.
    pub fn mark_pieces(&mut self) {
        self.surface.tree.mark_pieces();
    }

    /// Adds an app stylesheet after the ones already registered.
    ///
    /// Rules may use style names and classes set by element builders. Within
    /// a state layer, app rules beat desktop rules and yield to inline styles.
    /// A malformed rule does not prevent other rules from being applied.
    ///
    /// ```
    /// use smudge_core::app::App;
    /// use smudge_core::stylesheet::Stylesheet;
    ///
    /// fn setup(app: &mut App) {
    ///     app.add_stylesheet(Stylesheet::parse("app.css",
    ///         ".warning { background: #a94122; }"));
    /// }
    /// ```
    pub fn add_stylesheet(&mut self, sheet: crate::stylesheet::Stylesheet) {
        self.each_surface(|surface| {
            let slot = surface.tree.reserve_app_stylesheet();
            surface.tree.replace_app_stylesheet(slot, sheet.clone());
        });
    }

    /// Adds an app stylesheet whose content follows a reactive closure.
    ///
    /// The sheet keeps its original position in the app's source order even
    /// when it changes. The binding lives on the app, not on a mounted node.
    pub fn bind_stylesheet(&mut self, get: impl Fn() -> crate::stylesheet::Stylesheet + 'static) {
        let mut slot = 0;
        self.each_surface(|surface| slot = surface.tree.reserve_app_stylesheet());
        let get = crate::hot::wrap(get);
        let shared = Rc::downgrade(&self.shared);
        self.root.with(|| {
            RenderEffect::new_unwrapped(move || {
                let sheet = get();
                if let Some(shared) = shared.upgrade() {
                    shared.borrow_mut().bind_stylesheet(slot, sheet);
                }
            });
        });
    }

    /// Replaces the desktop's stylesheets in the order supplied.
    ///
    /// A desktop rule may change appearance, including spacing, minimum
    /// sizes and fonts. Structural declarations are reported and ignored,
    /// even with `!important`. A normal app rule beats a normal desktop
    /// rule in the same interaction layer. An important desktop declaration
    /// outranks an important app declaration. Passing an empty list removes
    /// the previous desktop theme without affecting app or default sheets.
    /// If a desktop custom property cannot supply the color or length
    /// requested by a Rust token, the lookup tries the app value instead.
    /// CSS `var()` still sees the desktop value. The typed stylesheet
    /// builders also make a mismatch known at load time for diagnostics.
    ///
    /// This entry point is for the windowing platform. Applications should
    /// register their own sheets with [`App::add_stylesheet`] instead.
    /// On the web there is no desktop theme loader. Use app sheets there.
    pub fn set_desktop_stylesheets(&mut self, sheets: Vec<crate::stylesheet::Stylesheet>) {
        self.set_desktop_theme_files(Vec::new(), sheets.into_iter().map(Ok).collect());
    }

    /// Replaces the desktop origin from a platform's file load.
    ///
    /// Supply the paths read, including imports, and one result per root
    /// file in cascade order. Omit missing optional files. A failed read
    /// contributes a diagnostic rather than keeping stale rules. The first
    /// twenty warnings share one budget across all files, imports and the
    /// immediate restyle. A count reports the rest at the end of the load.
    /// Later state changes use any remaining slots, then report suppression
    /// once if the load did not already overflow. Devtools retain the full
    /// report. Reusing a parsed sheet across origins or loads keeps its
    /// parse errors in the report without repeating their warnings. A new
    /// parse has its own warnings. See [`Self::set_desktop_stylesheets`] for the
    /// desktop rules and [`Self::add_stylesheet`] for application styles.
    ///
    /// ```
    /// use smudge_core::{App, stylesheet::Stylesheet};
    ///
    /// fn replace_theme(app: &mut App, text: &str) {
    ///     let sheet = Stylesheet::parse("theme.css", text);
    ///     app.set_desktop_theme_files(vec!["theme.css".into()], vec![Ok(sheet)]);
    /// }
    /// ```
    pub fn set_desktop_theme_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        files: Vec<Result<crate::stylesheet::Stylesheet, crate::stylesheet::Diagnostic>>,
    ) {
        let (sheets, load) =
            crate::stylesheet::cascade::DesktopLoad::prepare(paths, files, |sheet| {
                self.surface.tree.first_sheet_announcement(sheet)
            });
        self.each_surface(|surface| {
            surface
                .tree
                .set_desktop_stylesheets(sheets.clone(), load.clone());
        });
        load.finish();
        #[cfg(feature = "devtools")]
        {
            self.desktop_load_revision = self.desktop_theme_revision().wrapping_add(1);
            self.desktop_theme = Some(load);
        }
    }

    /// Returns a change token for [`Self::desktop_theme_status`]. Compare it
    /// only for equality, on the same app. Each replacement, even an empty
    /// load, and each later diagnostic changes the token. It can wrap.
    #[cfg(feature = "devtools")]
    pub fn desktop_theme_revision(&self) -> u64 {
        self.desktop_load_revision.wrapping_add(
            self.desktop_theme
                .as_ref()
                .map_or(0, |load| load.diagnostic_count()),
        )
    }

    /// Returns a change token for the inspector's style information. Compare
    /// it only for equality on the same app. It advances on style resolution
    /// even if an overridden rule changes without causing damage. It can wrap.
    #[cfg(feature = "devtools")]
    pub fn style_revision(&self) -> u64 {
        self.surface.tree.style_revision
    }

    /// Returns the file paths and all diagnostics of the last desktop theme
    /// load. An app that has not loaded a desktop theme returns an empty report.
    #[cfg(feature = "devtools")]
    pub fn desktop_theme_status(&self) -> crate::inspect::DesktopThemeStatus {
        self.desktop_theme
            .as_ref()
            .map(|load| load.status())
            .unwrap_or_default()
    }

    /// Overrides the effective color scheme. Passing `None` follows the
    /// latest system report, or uses light if the platform had no preference.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_color_scheme(&mut self, scheme: Option<ColorScheme>) {
        self.shared.borrow_mut().scheme = Some(scheme);
        self.each_surface(|surface| {
            surface.tree.scheme_override = scheme;
            crate::window::refresh_color_scheme(&mut surface.tree, &surface.window);
        });
    }

    /// Reports the platform's color scheme without replacing an app override.
    /// Passing `None` clears a previous system report.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_system_color_scheme(&mut self, scheme: Option<ColorScheme>) {
        self.each_surface(|surface| {
            surface.tree.scheme_system = scheme;
            crate::window::refresh_color_scheme(&mut surface.tree, &surface.window);
        });
    }

    /// Reports the platform's accent. It is an opaque RGB color, so any
    /// alpha channel is ignored. Passing `None` uses the built-in accent
    /// of the effective color scheme, including after a scheme change.
    ///
    /// Stylesheets can read this color as `AccentColor` and its more
    /// contrasting black or white as `AccentColorText`. To use a brand
    /// accent instead, set `--accent` on `:root` in an app stylesheet.
    /// The default text, hover, pressed and selection colors follow the
    /// token without changing either system color.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    ///
    /// Panics if the reported accent changes during thread shutdown
    /// after the thread has begun destroying the default stylesheet
    /// or palette needed for the update.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::{App, geometry::Color};
    ///
    /// fn report_accent(app: &mut App, rgb: Option<[u8; 3]>) {
    ///     app.set_system_accent(rgb.map(|[r, g, b]| Color::rgb(r, g, b)));
    /// }
    /// ```
    pub fn set_system_accent(&mut self, accent: Option<Color>) {
        self.each_surface(|surface| surface.tree.set_system_accent(accent));
    }

    /// Reports whether the platform requests higher contrast.
    ///
    /// Passing `true` activates the built-in high contrast palette and
    /// matches `(prefers-contrast: more)`. Passing `false` restores the
    /// ordinary palette and matches `(prefers-contrast: no-preference)`.
    /// Desktop and app rules still cascade over the defaults.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    ///
    /// Panics if the reported contrast changes during thread shutdown
    /// after the thread has begun destroying the default stylesheet
    /// or palette needed for the update.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::App;
    ///
    /// fn enable_high_contrast(app: &mut App) {
    ///     app.set_system_contrast(true);
    /// }
    /// ```
    pub fn set_system_contrast(&mut self, more: bool) {
        self.each_surface(|surface| surface.tree.set_system_contrast(more));
    }

    /// Sets whether translucent things shall be nearly opaque, which style sheets
    /// ask for with `(prefers-reduced-transparency: reduce)`.
    ///
    /// The built-in styles do not change. The windowing layer calls it on a
    /// system that cannot blur what lies behind a node, so that a style sheet
    /// can keep the text on a
    /// [`backdrop_filter`](crate::element::Element::backdrop_filter) readable.
    /// An app can call it for a setting of its own.
    ///
    /// ```
    /// use smudge_core::App;
    ///
    /// fn prefer_solid(app: &mut App) {
    ///     app.set_reduced_transparency(true);
    /// }
    /// ```
    pub fn set_reduced_transparency(&mut self, reduced: bool) {
        self.each_surface(|surface| surface.tree.set_reduced_transparency(reduced));
    }

    /// Sets the application's scheme override from a reactive closure.
    /// The binding follows the application across remounts.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn bind_color_scheme(&mut self, get: impl Fn() -> Option<ColorScheme> + 'static) {
        let get = crate::hot::wrap(get);
        let shared = Rc::downgrade(&self.shared);
        self.root.with(|| {
            RenderEffect::new_unwrapped(move || {
                let scheme = get();
                if let Some(shared) = shared.upgrade() {
                    shared.borrow_mut().bind_scheme(scheme);
                }
            });
        });
    }

    /// The computed token scope of the app's root element.
    pub fn root_theme(&self) -> &Theme {
        self.surface.tree.root_theme()
    }

    /// Sets the application's writing direction for the next layout. It
    /// defaults to the direction of the language that
    /// [`App::set_languages`] chooses, and to left to right without one. A
    /// direction set here stays, whatever the language is.
    ///
    /// Subtrees can set their own direction with
    /// [`Element::writing_direction`](crate::element::Element::writing_direction).
    /// Bindings can read the application default via
    /// [`window::writing_direction`](crate::window::writing_direction).
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::style::WritingDirection;
    /// use smudge_core::widget::panel;
    ///
    /// let config = AppConfig {
    ///     viewport: Size { width: 320.0, height: 240.0 },
    ///     scale: 1.0,
    ///     clear_color: Color::WHITE.into(),
    ///     repaint: RepaintMode::Damage,
    /// };
    /// let mut app = App::new(config, panel);
    /// app.set_writing_direction(WritingDirection::RightToLeft);
    /// ```
    pub fn set_writing_direction(&mut self, direction: WritingDirection) {
        self.shared.borrow_mut().direction_app = true;
        DeferredWakes::run(|writes| self.apply_writing_direction(writes, direction));
    }

    /// Returns the direction that the app is laid out in, without a subscription.
    #[doc(hidden)]
    pub fn writing_direction(&self) -> WritingDirection {
        self.surface.tree.default_writing_direction()
    }

    fn apply_writing_direction(&mut self, writes: &mut DeferredWakes, direction: WritingDirection) {
        self.each_surface(|surface| {
            writes.set(&surface.window.borrow().direction, direction);
            surface.tree.set_writing_direction(direction);
        });
    }

    /// Names the languages that the app has texts in, as BCP 47 tags, with the
    /// one to fall back to first.
    ///
    /// The app shows the first of the person's languages that is among them,
    /// which [`window::language`](crate::window::language) returns. A tag
    /// without a region serves every region, and one with a region serves the
    /// others where nothing fits better. Another script does not count as the
    /// same language, so `zh-Hans` is not shown to a person who reads `zh-TW`.
    ///
    /// When the language is written from right to left, the whole app is
    /// mirrored, also when the person changes the language while it runs. An app
    /// that names no languages is laid out from left to right in every language.
    ///
    /// The windowing layer calls this before it builds the first view, with the
    /// languages that the app was started with. A later call replaces them.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::widget::panel;
    ///
    /// let config = AppConfig {
    ///     viewport: Size { width: 320.0, height: 240.0 },
    ///     scale: 1.0,
    ///     clear_color: Color::WHITE.into(),
    ///     repaint: RepaintMode::Damage,
    /// };
    /// let mut app = App::new(config, panel);
    /// app.set_languages(["en", "ar", "pt-BR"]);
    /// ```
    pub fn set_languages(&mut self, languages: impl IntoIterator<Item = impl Into<String>>) {
        self.languages = languages.into_iter().map(Into::into).collect();
        self.shared.borrow_mut().languages = self.languages.clone();
        DeferredWakes::run(|writes| self.refresh_language(writes));
    }

    /// Lets the app choose the language that it shows, from a reactive closure.
    /// The binding follows the application across remounts.
    ///
    /// The tag that `get` returns goes before the languages of the person, so
    /// it counts if it is among those that [`App::set_languages`] named.
    /// `None` leaves the choice to the system. The direction follows as it does
    /// when the person changes the language of the system.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::App;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    ///
    /// fn setup(app: &mut App, chosen: RwSignal<Option<String>>) {
    ///     app.set_languages(["en", "de"]);
    ///     app.bind_language(move || chosen.get());
    /// }
    /// ```
    pub fn bind_language(&mut self, get: impl Fn() -> Option<String> + 'static) {
        let get = crate::hot::wrap(get);
        let shared = Rc::downgrade(&self.shared);
        self.root.with(|| {
            RenderEffect::new_unwrapped(move || {
                let language = get();
                if let Some(shared) = shared.upgrade() {
                    shared.borrow_mut().bind_language(language);
                }
            });
        });
    }

    /// Translates the texts that widgets bring themselves, such as the names of
    /// their buttons for a screen reader.
    ///
    /// `translate` gets a text and the values that belong into it, by name. It
    /// returns `None` for the English one. The signals it reads, such as
    /// [`window::language`](crate::window::language), bring the texts up to
    /// date when they change.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::App;
    /// use smudge_core::widget_text::WidgetText;
    /// use smudge_core::window;
    ///
    /// fn setup(app: &mut App) {
    ///     app.set_languages(["en", "de"]);
    ///     app.set_widget_texts(|text, _| match text {
    ///         WidgetText::CLOSE if window::language()? == "de" => Some("Schließen".into()),
    ///         _ => None,
    ///     });
    /// }
    /// ```
    pub fn set_widget_texts(
        &mut self,
        translate: impl Fn(WidgetText, &[(&'static str, &str)]) -> Option<String> + 'static,
    ) {
        let language = {
            let mut shared = self.shared.borrow_mut();
            shared.widget_texts = Some(Rc::new(translate));
            shared.language.clone()
        };
        if let Some(language) = language {
            reactive::Update::update(&language, |_| {});
        }
    }

    /// Returns the languages that [`App::set_languages`] last named.
    pub fn languages(&self) -> &[String] {
        &self.languages
    }

    /// Reports the languages and the formats that the person chose in the
    /// system, which [`window::locale`](crate::window::locale()) returns.
    ///
    /// The windowing layer calls it at start and whenever the setting changes.
    /// The language that the app shows follows, as [`App::set_languages`] says.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_system_locale(&mut self, locale: crate::window::Locale) {
        let known = self.shared.borrow().locale.clone();
        let same = known
            .as_ref()
            .is_some_and(|known| known.read(|known| *known == locale));
        if same {
            return;
        }
        DeferredWakes::run(|writes| {
            if let Some(known) = known {
                writes.set(&known, locale);
            }
            self.refresh_language(writes);
        });
    }

    fn refresh_language(&mut self, writes: &mut DeferredWakes) {
        self.each_surface(|surface| {
            crate::window::refresh_language(&mut surface.tree, &surface.window, writes);
        });
    }

    /// Makes springs show every new value at once, or move again, and
    /// stills or resumes the widgets that animate, whose pulses arm and
    /// retire with it. Widgets read the setting through
    /// [`crate::window::reduced_motion`].
    ///
    /// With reduced motion, a node with a
    /// [`transition`](crate::element::Element::transition) paints a changed
    /// value in the next frame, as a node without one does. The windowing
    /// layer reports the system's own setting through
    /// [`App::set_system_reduced_motion`], and a call here overrides it for
    /// as long as the app runs.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::widget::panel;
    ///
    /// let config = AppConfig {
    ///     viewport: Size {
    ///         width: 120.0,
    ///         height: 80.0,
    ///     },
    ///     scale: 1.0,
    ///     clear_color: Color::WHITE.into(),
    ///     repaint: RepaintMode::Damage,
    /// };
    /// let mut app = App::new(config, panel);
    /// app.set_reduced_motion(true);
    /// app.set_system_reduced_motion(false);
    /// assert!(app.reduced_motion());
    /// ```
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion_app = Some(reduced);
        self.refresh_reduced_motion();
    }

    /// Sets how long the pointer rests on a node before its
    /// [`tooltip`](crate::element::Element::tooltip) shows, which is
    /// [`TOOLTIP_DELAY`](crate::element::TOOLTIP_DELAY) otherwise.
    ///
    /// It holds for every surface, also for one that opens later, from the
    /// next time the pointer enters a node. A node with a
    /// [`tooltip_delay`](crate::element::Element::tooltip_delay) keeps its own.
    pub fn set_tooltip_delay(&mut self, delay: Duration) {
        self.timers.borrow_mut().tooltip_delay = delay;
    }

    /// Sets how long a finger rests before it is a long press, which is half a
    /// second otherwise. It holds for every surface, also for one that opens
    /// later.
    ///
    /// The windowing layer calls it at start and whenever the setting
    /// changes, on a system that lets people choose the time because they
    /// need longer. A finger that is down already takes the new time too.
    pub fn set_long_press_time(&mut self, time: Duration) {
        self.each_surface(|surface| surface.tree.set_long_press_time(time));
    }

    /// Tells the app that a finger points, until a mouse moves.
    ///
    /// The windowing layer calls it before the first frame on a device that
    /// people use with their fingers.
    #[doc(hidden)]
    pub fn point_by_finger(&mut self) {
        self.each_surface(|surface| surface.set_by_finger(true));
    }

    /// Reports whether the system asks for reduced motion.
    ///
    /// The windowing layer calls it at start and whenever the setting
    /// changes. It takes effect unless the app chose for itself through
    /// [`App::set_reduced_motion`].
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_system_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion_system = reduced;
        self.refresh_reduced_motion();
    }

    fn refresh_reduced_motion(&mut self) {
        let reduced = self.reduced_motion();
        self.each_surface(|surface| {
            DeferredWakes::run(|writes| {
                writes.set(&surface.window.borrow().reduced_motion, reduced);
                surface.tree.set_reduced_motion(reduced);
            });
        });
    }

    /// Whether springs show every new value at once: the app's own choice
    /// when it made one, and the system's setting otherwise.
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion_app
            .unwrap_or(self.reduced_motion_system)
    }

    /// Whether a node of the app has ever mounted with a transition,
    /// variant spring, or animated presence.
    pub fn has_transitions(&self) -> bool {
        self.any_surface(|surface| surface.tree.transitions_mounted())
    }

    /// Whether this app has mounted a transition or read the reduced-motion
    /// preference through [`crate::window::reduced_motion`].
    ///
    /// The windowing layer uses this to start observing the system setting.
    pub fn wants_system_reduced_motion(&self) -> bool {
        self.any_surface(|surface| {
            surface.tree.transitions_mounted()
                || surface.tree.sheet_observes_motion()
                || surface.window.borrow().read_reduced_motion.get()
        })
    }

    /// Whether a mounted element has a file-hover handler.
    ///
    /// A platform can use this before requesting a dropped file list during
    /// hover, since some sources materialize temporary files on first read.
    pub fn wants_file_hover(&self) -> bool {
        self.window().tree.wants_file_hover()
    }

    /// Whether a mounted element has a handler for text or links that hover over it.
    ///
    /// A platform can use this as [`Self::wants_file_hover`], because it has to read the
    /// links of a drag to know that they name no files.
    pub fn wants_text_hover(&self) -> bool {
        self.window().tree.wants_text_hover()
    }

    /// Whether a mounted element takes text or links that another program drags.
    ///
    /// A platform can use this to refuse such a drag where nothing would take it.
    pub fn wants_text_drop(&self) -> bool {
        self.window().tree.wants_text_drop()
    }

    /// Whether anything still moves, so the next frame has motion to
    /// paint: a spring that has not arrived, a scroll that a finger flung, or
    /// a widget whose [`animating`](crate::widget::Widget::animating) reports
    /// true.
    ///
    /// A window keeps drawing paced frames while it is true, as it does for
    /// a tick, and goes idle once every motion has finished.
    pub fn is_animating(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            return self.window().tree.moves_on(shown.canvas);
        }
        self.surface.tree.moves_on(Canvas::WINDOW)
    }

    fn clear_value(&self, required: bool) -> (Color, Option<Color>) {
        let mut color = match self.surface.config.clear_color {
            ColorValue::Literal(color) => color,
            ColorValue::Token(token) => {
                self.surface.tree.root_theme().lookup_color(token, required)
            }
        };
        let transparent = (!color.is_opaque()
            && matches!(self.surface.config.clear_color, ColorValue::Token(_)))
        .then_some(color);
        if transparent.is_some() {
            color.a = 255;
        }
        (color, transparent)
    }

    /// Installs the clipboard the app's widgets copy and paste through.
    ///
    /// Until one is installed, a clipboard read or write finds nothing, so
    /// cut, copy and paste keys do nothing. The windowing layer installs one
    /// that reaches the system clipboard; a test installs a
    /// [`MemoryClipboard`](crate::clipboard::MemoryClipboard) and keeps a
    /// clone to seed or read the text. Installing again replaces the
    /// previous clipboard.
    pub fn set_clipboard(&mut self, clipboard: Box<dyn crate::clipboard::Clipboard>) {
        let slot = crate::clipboard::install(clipboard);
        self.each_surface(|surface| {
            let owner = surface.owner.0.data();
            owner.clipboard.replace(Some(Rc::downgrade(&slot)));
        });
        self.clipboard = Some(slot);
    }

    /// Sets the callback that a wake in this app's tree runs to request a
    /// redraw.
    ///
    /// The first wake after a flush serves this app runs the callback once,
    /// so the platform learns that the next frame has work to do. Every binding of this app reports its wake here, and an app on
    /// another part of the thread neither sees this app's wakes nor hides
    /// them. A write made while [`App::frame`] runs its timers, its tick and
    /// its updates or layout runs no callback, because the frame settles the
    /// effects it wakes before paint. A write made while a widget paints does
    /// run the callback. See
    /// [`set_wake_callback`](crate::reactive::set_wake_callback) for the
    /// exact rules.
    pub fn set_wake_callback(&self, callback: impl Fn() + 'static) {
        self.surface.owner.0.set_wake_callback(callback);
    }

    /// Sets the callback that a message from another thread runs to ask for
    /// the frame that applies it, and a task that is woken for the call to
    /// [`App::run_tasks`] that polls it.
    ///
    /// The platform installs one that posts a wake event to the event loop,
    /// so a thread that sends does not have to poll and the window does not
    /// wake for anything else. A headless app needs none: its next
    /// [`App::frame`] call finds the values on its own. Channels created
    /// before this call get the waker too, and later ones start with it.
    pub fn set_remote_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        crate::channel::install_waker(&self.channels, std::sync::Arc::new(waker));
    }

    /// Ends the held press as if it had been cancelled, without running the
    /// pressed node's `on_press`.
    ///
    /// The windowing layer calls this when the window system takes over the
    /// press, as it does for an interactive move or resize, and when the
    /// window loses the input focus, because the release of such a press may
    /// never reach the app. The pressed node loses its pressed state and
    /// hears `on_pointer_cancel` or, if unset, `on_pointer_up`. The node that
    /// took the press through its button handlers hears the release, so the holds
    /// end. A window system may still refuse the gesture after the call
    /// that starts it succeeded, and then the release arrives after all: a
    /// primary release that comes with no press held, before the next
    /// primary press, reaches no handler.
    pub fn release_press(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            if let Some(mut window) = self.visit(shown.window) {
                window.release_press();
            }
            return;
        }
        self.surface.tree.release_press();
    }

    /// Takes every window command queued so far, in the order the handlers
    /// queued them, each with the surface it is for.
    ///
    /// The windowing layer calls this after it hands an input event over, so
    /// a command starts its move or resize while the press that queued it is
    /// still being handled. A headless application has no windowing layer and
    /// no need to take the commands, so they stay queued for a test to
    /// inspect. Taking them empties the queue.
    pub fn take_window_commands(&mut self) -> Vec<(SurfaceId, crate::window::WindowCommand)> {
        std::mem::take(&mut self.shared.borrow_mut().commands)
    }

    /// Returns what takes the blur that the code of the next frame asks for, so that
    /// the windowing layer shows it together with that frame.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn frame_blur(&self) -> crate::window::FrameBlur {
        crate::window::FrameBlur::new(&self.shared, self.surface.id)
    }

    /// Tells the app the title its window has, which
    /// [`window::title`](crate::window::title) reads.
    ///
    /// The windowing layer calls this when the window opens, and when somebody
    /// other than the app changes the title. It is not a title the app set, so
    /// [`take_window_title`](Self::take_window_title) does not return it.
    pub fn set_window_title(&mut self, title: impl Into<String>) {
        crate::window::show_title(&self.surface.window, title.into());
    }

    /// Takes the title that [`window::set_title`](crate::window::set_title)
    /// set since the last call, if any, which the windowing layer shows.
    pub fn take_window_title(&mut self) -> Option<String> {
        crate::window::take_title(&self.surface.window)
    }

    /// Takes the icon that [`window::set_icon`](crate::window::set_icon) set
    /// since the last call, if any: `Some(None)` takes the icon away. The
    /// windowing layer shows it.
    pub fn take_window_icon(&mut self) -> Option<Option<crate::image::Image>> {
        crate::window::take_icon(&self.surface.window)
    }

    /// Takes the links that [`window::open_url`](crate::window::open_url)
    /// was asked to open since the last call. The windowing layer opens them
    /// and [answers](crate::window::UrlRequest::answer) each one. An answer can
    /// open more links, for another call.
    pub fn take_url_requests(&mut self) -> Vec<crate::window::UrlRequest> {
        crate::window::requests::take_urls(&self.surface.window)
    }

    /// Takes the effect that [`window::haptic`](crate::window::haptic) or a long
    /// press asked for since the last call. The windowing layer plays it.
    pub fn take_haptic(&mut self) -> Option<crate::window::Haptic> {
        self.surface.window.borrow().haptic.take()
    }

    /// Returns whether something in the surface asks to keep the screen on
    /// through [`window::inhibit_idle`](crate::window::inhibit_idle).
    pub fn idle_inhibited(&self) -> bool {
        crate::window::requests::idle_inhibited(&self.surface.window)
    }

    /// Returns the lowest frame rate that something in the surface asks for
    /// through [`window::limit_frame_rate`](crate::window::limit_frame_rate), or
    /// `None` without a limit. It is at least one frame a second.
    ///
    /// The windowing layer keeps to it when it asks for the next frame of an app
    /// that draws frames on its own.
    pub fn frame_rate_limit(&self) -> Option<f32> {
        crate::window::requests::frame_rate_limit(&self.window().window)
    }

    /// Returns how many times a second the monitor that the window is on shows
    /// a new picture, as [`Self::set_outputs`] and [`Self::set_output`] told.
    pub fn refresh_rate(&self) -> Option<f32> {
        crate::window::refresh_rate(&self.surface.window)
    }

    /// Reports the window's [`size`](crate::window::size),
    /// [`position`](crate::window::position) and [`maximized`](crate::window::maximized) state.
    ///
    /// A binding reruns only when a value it reads changes. This does not
    /// change the layout viewport, which is set with [`Self::set_viewport`].
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_window_state(&mut self, state: crate::window::WindowState) {
        crate::window::set_state(&self.surface.window, state);
    }

    /// Reports the monitor the window is on, one of those that
    /// [`Self::set_outputs`] listed. Call it again after each new list, because
    /// [`window::output`](crate::window::output) describes the monitor as it was
    /// then.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_output(&mut self, output: Option<crate::window::OutputId>) {
        crate::window::report_output(&self.surface.window, output);
    }

    /// Reports the role that the window system gives the surface, which
    /// [`window::update_layer`](crate::window::update_layer) starts from.
    ///
    /// A surface that the app opens has the role it asked for. For the first
    /// one the windowing layer calls this in the setup it gives
    /// [`App::prepared`], so the first build knows it already.
    pub fn set_role(&mut self, role: &crate::window::SurfaceRole) {
        crate::window::report_role(&self.surface.window, role);
    }

    /// Reports the monitors, which [`window::outputs`](crate::window::outputs)
    /// returns on every surface.
    ///
    /// The windowing layer calls this in the setup it gives [`App::prepared`],
    /// so the first build knows them already.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_outputs(&mut self, outputs: Vec<crate::window::Output>) {
        crate::window::report_outputs(&self.shared, outputs);
    }

    /// Reports where the app stands in front of the person, which
    /// [`window::activity`](crate::window::activity) returns on every surface.
    ///
    /// The effects that are due run before this returns, because an app that
    /// leaves the screen may draw no further frame. Animations stand still
    /// until the app is [`Active`](crate::window::Activity::Active) again and
    /// then go on where they were. The windowing layer calls this, and a test
    /// can take its place.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_activity(&mut self, activity: crate::window::Activity) {
        if !crate::window::set_activity(&self.shared, activity) {
            return;
        }
        let now = self.now();
        if activity != crate::window::Activity::Active {
            let mut latest = now;
            self.each_surface(|surface| latest = latest.max(surface.last_frame));
            self.motion.still.get_or_insert(latest);
        } else if let Some(still) = self.motion.still.take() {
            self.motion.lost += now.saturating_duration_since(still);
            self.each_surface(|surface| {
                surface.last_frame = surface.last_frame.max(now);
                surface.tree.resume_flings(still, now);
            });
        }
        self.flush_effects();
    }

    /// Reports what covers the window: `safe_area` is what the system's bars and
    /// the display's cutout cover at each edge, and `keyboard` how far the
    /// on-screen keyboard reaches above the bottom of that, both in logical
    /// pixels.
    ///
    /// [`window::safe_area`](crate::window::safe_area) and
    /// [`window::keyboard_inset`](crate::window::keyboard_inset) return them.
    /// When the keyboard covers more than before, the next frame scrolls the
    /// focused element into the part that stays visible, unless a finger scrolls
    /// it meanwhile. The windowing layer
    /// calls this, once for each frame while the keyboard moves. A length that is
    /// negative or not finite counts as zero.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_insets(&mut self, safe_area: crate::style::Edges<f32>, keyboard: f32) {
        let surface: &mut Surface = &mut self.surface;
        crate::window::set_insets(&surface.window, safe_area, keyboard, |covered, keyboard| {
            surface.tree.set_covered(covered, keyboard);
        });
    }

    /// Reports how large the person wants text to be, which
    /// [`text_scale`](crate::text::text_scale) returns.
    ///
    /// Every text of every surface has its new size in the next frame, and a
    /// surface that opens later starts with it. The windowing layer calls this
    /// when the system's setting changes.
    ///
    /// # Panics
    ///
    /// See [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn set_text_scale(&mut self, scale: crate::text::TextScale) {
        let signal = self.shared.borrow().text_scale.clone();
        DeferredWakes::run(|writes| {
            if let Some(known) = signal {
                writes.set(&known, scale);
            }
            self.each_surface(|surface| surface.tree.set_text_scale(scale));
        });
    }

    /// The state that the code of this surface shares with the windowing layer.
    pub(crate) fn window_book(&self) -> &Rc<RefCell<crate::window::WindowBook>> {
        &self.surface.window
    }

    /// Returns whether [`App::go_back`] would reach anything: an open popup or
    /// dialog, or a handler of the back action.
    ///
    /// While this is `false`, a windowing layer leaves the back action to the
    /// system. The answer can change with every event and every frame. A surface
    /// that a modal dialog blocks, as [`App::is_inert`] tells, takes nothing.
    pub fn takes_back(&self) -> bool {
        let window = self.window();
        !self.is_inert() && crate::back::taken(&window.window, &window.tree)
    }

    /// Reports how far the person has pulled the back gesture, or `None` when
    /// they let go of it, which
    /// [`window::back_progress`](crate::window::back_progress) returns.
    pub fn set_back_progress(&mut self, progress: Option<crate::window::BackProgress>) {
        crate::window::set_back_progress(&self.window().window, progress);
    }

    /// Hands the system's back action to the app, and returns whether anything
    /// took it.
    ///
    /// What was opened or added last gets it: the topmost open popup or dialog,
    /// which closes, or a handler added with
    /// [`window::on_back`](crate::window::on_back) or
    /// [`Element::on_back`](crate::element::Element::on_back) whose element shows.
    /// A gesture that led to the action ends with it. The windowing layer calls
    /// this, and a test can take its place.
    pub fn go_back(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            let window = self.visit(shown.window);
            return window.is_some_and(|mut window| window.go_back());
        }
        self.set_back_progress(None);
        let taken = !self.is_inert() && crate::back::go(&self.surface.window, &self.surface.tree);
        self.note_handled();
        taken
    }

    /// Returns the cursor the pointer should show.
    ///
    /// This is the cursor of the deepest enabled node under the pointer that
    /// set one with the [`cursor`](crate::element::Element::cursor) builder,
    /// or [`Cursor::Default`](crate::window::Cursor::Default) when no node
    /// under the pointer sets one or the pointer left the window. While a
    /// press is held, the walk starts at the pressed node instead. The
    /// windowing layer reads it after every input event and every frame and
    /// shows it on the window.
    pub fn cursor(&self) -> crate::window::Cursor {
        self.window().tree.cursor()
    }

    /// Sets a callback that runs once at the start of every frame of the
    /// root surface with the time of the frame, except while the app is not
    /// [`Active`](crate::window::Activity::Active).
    ///
    /// The time comes from the app's [`Clock`], the same one its timers
    /// read, so a test that runs the app on a virtual clock drives both.
    pub fn set_tick(&mut self, tick: impl FnMut(Instant) + 'static) {
        self.tick = Some(Box::new(crate::hot::wrap1_mut(tick)));
    }

    /// Runs the hot patch hooks of the app, inside the owners they belong
    /// to.
    ///
    /// This is for the windowing layer, which runs it after it applied a
    /// patch and remounted, so an app's hooks restart the workers they
    /// own. Applications do not call it.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub fn run_hot_patch_hooks(&self) {
        crate::hot::run_hot_patch_hooks(&self.hooks);
    }

    /// Returns the current time of the app's clock.
    pub fn now(&self) -> Instant {
        self.timers.borrow().clock.now()
    }

    /// Returns the time a finger reports at. Other pointers need none, so
    /// their many moves read no clock.
    fn touched_at(&self, pointer: Pointer) -> Option<Instant> {
        (pointer.kind == PointerKind::Touch).then(|| self.now())
    }

    /// Returns the earliest time a timer fires at or a finger that rests
    /// becomes a long press on any surface, or `None` when neither is due.
    ///
    /// A platform that has no tick callback waits until this deadline, so a
    /// pending timer wakes the window when it comes due instead of the
    /// window polling.
    pub fn next_deadline(&self) -> Option<Instant> {
        let timer = self.timers.borrow().next_deadline();
        std::iter::once(&self.surface)
            .chain(self.others.iter().map(|slot| &slot.surface))
            .filter(|surface| !surface.is_over())
            .flat_map(|surface| {
                #[cfg(not(target_arch = "wasm32"))]
                let ends = surface.holders.ends;
                #[cfg(target_arch = "wasm32")]
                let ends = None;
                [surface.tree.touch_deadline(), ends]
            })
            .flatten()
            .chain(timer)
            .min()
    }

    /// Runs the timers and the long presses that are due on the app's clock,
    /// on every surface and outside a frame.
    ///
    /// A timer that writes a signal wakes the app through the callback set
    /// with [`App::set_wake_callback`], like any write between frames, and a
    /// timer that changes nothing asks for nothing. A platform calls this
    /// when [`App::next_deadline`] passes, so a due timer costs a frame only
    /// when it has something to show. [`App::frame`] runs due timers itself
    /// as well, so a caller that draws every frame needs no call.
    pub fn run_due_timers(&mut self) {
        if timer::fire_between(&self.timers) {
            self.note_handled();
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.end_focus();
        let now = self.now();
        self.each_surface(|surface| {
            if !surface.is_over() {
                surface.tree.run_touch_deadlines(now);
            }
        });
    }

    /// Polls the tasks of the app that are ready, each at most once.
    ///
    /// Tasks belong to the app and not to a surface, so a platform calls this
    /// once per turn of its event loop, before it draws, also when no window
    /// shows the app. [`App::frame`] does not do it. A signal that a task
    /// writes reaches the tree with the next frame, as one that a timer writes.
    /// The [`task`](crate::task) module tells when a call stops before it
    /// polled every task. Returns whether it polled one.
    ///
    /// # Panics
    ///
    /// Panics with the panic of a task, which then is over.
    pub fn run_tasks(&mut self) -> bool {
        let Some(tasks) = crate::task::book_of(&self.channels) else {
            return false;
        };
        let step = tasks.step(&self.timers, self.frame_interval());
        if step.polled > 0 {
            self.note_handled();
        }
        self.surface.stats.tasks_polled = step.polled;
        self.surface.stats.tasks_deferred = step.deferred;
        step.polled > 0
    }

    /// Returns when to call [`App::run_tasks`] next because tasks are ready,
    /// or `None` while none is.
    ///
    /// That is at once, unless the only ones are tasks that woke themselves.
    /// They get the time of a frame, so that they do not keep the event loop
    /// busy. A task that sleeps counts for [`App::next_deadline`] instead, and
    /// one that is woken later runs the callback of [`App::set_remote_waker`].
    pub fn next_task_step(&self) -> Option<Instant> {
        let tasks = crate::task::book_of(&self.channels)?;
        tasks.next_step(self.now(), self.frame_interval())
    }

    /// Returns the time between two frames of the surface that shows the most
    /// of them.
    fn frame_interval(&self) -> Duration {
        let rate = std::iter::once(&self.surface)
            .chain(self.others.iter().map(|slot| &slot.surface))
            .filter_map(|surface| crate::window::refresh_rate(&surface.window))
            .fold(0.0, f32::max);
        Duration::from_secs_f32(1.0 / if rate >= 1.0 { rate } else { 60.0 })
    }

    fn note_handled(&mut self) {
        self.motion.handled = self.motion.handled.max(self.now());
    }

    /// Delivers the values other threads sent through the app's channels,
    /// outside a frame.
    ///
    /// The handlers run as they do at the start of [`App::frame`], but nothing
    /// is laid out or painted, and a signal a handler writes reaches the tree
    /// in the next frame. A platform with several windows calls this, so that
    /// only the windows the messages change draw. While no window draws,
    /// [`App::run_waiting_work`] runs the effects as well.
    pub fn deliver_messages(&mut self) {
        if crate::channel::drain_all(&self.channels) {
            self.note_handled();
        }
    }

    /// Returns whether a message of another thread or a reactive effect waits
    /// for a frame to run it.
    ///
    /// A platform whose frames stopped, or whose root surface has no window,
    /// calls [`App::run_waiting_work`] while this is `true`.
    pub fn has_waiting_work(&self) -> bool {
        #[cfg(feature = "devtools")]
        let effects = reactive::runtime::has_pending_uninspecting();
        #[cfg(not(feature = "devtools"))]
        let effects = reactive::runtime::has_pending_effects();
        effects || crate::channel::has_pending(&self.channels)
    }

    /// Delivers the messages of other threads and runs the reactive effects
    /// that wait for a frame, without one.
    ///
    /// A frame does the same first, so a platform that draws needs no call. It
    /// calls this when no frame comes, because the window is covered or gone,
    /// so an effect that opens a window or sets the color scheme still runs.
    /// Nothing is laid out or painted, and what changed shows in the next
    /// frame of its surface.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when one effect keeps waking itself, as
    /// [`App::frame`] does.
    pub fn run_waiting_work(&mut self) {
        self.deliver_messages();
        let flushed = self.flush_effects();
        #[cfg(not(target_arch = "wasm32"))]
        self.apply_backlog(flushed, false);
        #[cfg(target_arch = "wasm32")]
        let _ = flushed;
    }

    /// Hands the surfaces that draw no frames the updates queued for them, so
    /// the updates of a hidden surface do not pile up.
    ///
    /// Every surface has its turn once in [`MAX_BACKLOG`] flushes, a few of
    /// them after each one, so that no frame pays for all of them. With
    /// `drawing`, the surface the app acts on runs its frame now and is left
    /// out.
    ///
    /// Nobody sees an element of such a surface leave, so its exits end at
    /// once. A surface counts as one without frames after enough flushes for
    /// every surface to have drawn several.
    #[cfg(not(target_arch = "wasm32"))]
    fn apply_backlog(&mut self, flushed: bool, drawing: bool) {
        if drawing {
            self.surface.unseen_since = None;
        }
        if !flushed {
            return;
        }
        self.flushes += 1;
        let now = self.flushes;
        let count = self.others.len() + 1;
        let current = self.surface.id;
        for at in (now % MAX_BACKLOG..count).step_by(MAX_BACKLOG) {
            let surface = self.numbered(at);
            if surface.is_over() || drawing && surface.id == current {
                continue;
            }
            surface.queue.apply(&mut surface.tree, true);
            surface.force_full |= surface.tree.trim_pending();
            if !surface.tree.waits_for_paint() {
                surface.unseen_since = None;
                continue;
            }
            let since = *surface.unseen_since.get_or_insert(now);
            if now - since >= MAX_BACKLOG.max(count * 4) {
                surface.tree.end_exits();
            }
        }
    }

    /// Returns the surface with the number `at`, which a loan leaves as it is:
    /// zero is the root, and the others follow in their order.
    #[cfg(not(target_arch = "wasm32"))]
    fn numbered(&mut self, at: usize) -> &mut Surface {
        let lent = self.surface.id;
        let at = match at.checked_sub(1) {
            None => self.slot(lent).ok(),
            Some(at) if self.others[at].id == lent => None,
            at => at,
        };
        match at {
            Some(at) => &mut self.others[at].surface,
            None => &mut self.surface,
        }
    }

    /// Returns whether a frame tick callback is set.
    pub fn has_tick(&self) -> bool {
        self.tick.is_some()
    }

    /// Returns whether an event left work that only a frame can finish.
    ///
    /// An input event can change how the tree looks without writing a signal,
    /// for example by hovering a node with a hover style, so the reactive wake
    /// callback never hears of it. A message from another thread also leaves
    /// such work: the values its channel queues are the frame's to deliver.
    /// A platform calls this after handing events over and asks for a frame
    /// when it is `true`. Most pointer moves change
    /// nothing, and asking for a frame every time would present the window
    /// for nothing.
    pub fn needs_frame(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(picture) = self.surface.picture {
            return self.picture_needs_frame(picture);
        }
        // An open offer of the old build's values ends only with frames, so
        // an idle app draws the few it takes rather than keep them.
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        if self.surface.carrying.is_some() {
            return true;
        }
        if self.surface.force_full
            || self.surface.painted
            || (!self.surface.damage_taken && !self.surface.damage.is_empty())
            || self.surface.tree.waits_for(Canvas::WINDOW)
            || self.surface.queue.has_pending()
            || crate::channel::has_pending(&self.channels)
        {
            return true;
        }
        if let ColorValue::Token(token) = self.surface.config.clear_color
            && self.has_pending_effects()
            && self.surface.tree.root_theme().try_color(token).is_none()
        {
            return true;
        }
        let (clear, translucent) = self.clear_value(false);
        clear != self.surface.resolved_clear
            || translucent.is_some_and(|value| !self.surface.warned_clear.contains(&value))
    }

    /// Handles one input event between frames.
    ///
    /// The pointer events are routed to the tree: a move moves the hovered
    /// chain, a primary press captures the nearest pressable node under the
    /// pointer, and a release runs its `on_press` when it happens over that
    /// node. The press focuses the node or its closest ancestor that opts in.
    /// A press that finds no focus target clears the focus,
    /// except while a focus trap is mounted and the press lands outside it,
    /// and any press turns the keyboard navigation mode off. A wheel scroll
    /// goes to the deepest node in the hovered chain that has a wheel handler.
    /// Every button also reaches the button handlers from the deepest node
    /// under the pointer up, and a secondary press that none takes asks for
    /// the context menu.
    ///
    /// A finger presses the way the mouse's primary button does, without
    /// hover. Over content that scrolls the press waits until the finger is
    /// lifted, and a finger that moves eight logical pixels first scrolls the
    /// content and presses nothing. The first finger presses, and further
    /// ones only scroll and take part in gestures. A finger that rests for
    /// half a second asks for the nearest
    /// [`on_long_press`](crate::element::Element::on_long_press) or context
    /// menu.
    ///
    /// Raw motion goes to the node that holds the pointer
    /// lock, and Escape and the window losing the input focus end the lock.
    /// Key events are routed to the focused node and bubble to its ancestors
    /// until a handler takes them, starting at the root when nothing anchors
    /// the key and at the active focus trap when the key would otherwise
    /// start outside it, and an unhandled Tab or Shift+Tab moves the focus,
    /// staying inside the active focus trap when one is mounted. Clipboard
    /// actions start in the focused chain, or at the active trap when the
    /// focus is outside it. They skip hidden and disabled nodes and stop at
    /// the first [`on_clipboard`](crate::element::Element::on_clipboard)
    /// handler that takes the action. A change of the window's input focus clears a composition and updates what
    /// [`window::focused`](crate::window::focused) reads, while the focused
    /// node keeps the focus and hears no `on_focus`. Handlers run at once,
    /// inside their node's owner, and a handler that writes a signal makes
    /// the change visible with the next call to [`App::frame`]. The app
    /// also records the pointer position from the pointer and file events
    /// that carry one, and the keyboard
    /// modifiers from key and modifiers events. A file hover or drop goes to
    /// the deepest enabled node under its position that sets
    /// [`on_file_hover`](crate::element::Element::on_file_hover) or
    /// [`on_file_drop`](crate::element::Element::on_file_drop).
    ///
    /// While a modal dialog blocks the surface, as [`App::is_inert`] tells,
    /// it ignores every event of the pointer, the keyboard, the input method
    /// and a file drag. An [`InputEvent::ImeEdit`] counts as refused then.
    ///
    /// # Panics
    ///
    /// For window focus changes, see [panics during setting changes](crate::widget::Widget#panics-during-setting-changes).
    pub fn handle_event(&mut self, event: InputEvent) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(picture) = self.surface.picture {
            return self.picture_event(picture, event);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.surface_event(self.surface.id, Canvas::WINDOW, event);
        #[cfg(target_arch = "wasm32")]
        self.apply_event(event);
    }

    fn apply_event(&mut self, event: InputEvent) {
        if let InputEvent::ImeEdit { .. } = event {
            self.apply_updates();
        }
        if !self.takes(&event) {
            if let InputEvent::ImeEdit { .. } = event {
                self.surface.tree.refused_editor_edits += 1;
            }
            return;
        }
        if let InputEvent::WindowFocus(true) = event {
            self.take_focus_from_others();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let InputEvent::Key(key) = &event
            && (key.pressed && key.key == Key::Escape)
            && self.is_dragging_out()
        {
            return self.end_drag_out(None);
        }
        if let Some(by_finger) = event.by_finger() {
            self.surface.set_by_finger(by_finger);
        }
        let pointer = event.pointer();
        self.surface
            .tree
            .ask_by_finger(pointer.map(|pointer| pointer.kind == PointerKind::Touch));
        let _origin = self.surface.tree.editor_origin(EditorOrigin::of(&event));
        let _time = EventTime::enter(&event);
        match event {
            InputEvent::PointerMoved { position, pointer } => {
                self.surface.window.borrow().pointer.set(position);
                let now = self.touched_at(pointer);
                self.surface.tree.input_moved(pointer, position, now);
            }
            InputEvent::PointerDown {
                position,
                button,
                pointer,
            } => {
                self.surface.window.borrow().pointer.set(position);
                let now = self.touched_at(pointer);
                self.surface.tree.input_down(pointer, position, button, now);
            }
            InputEvent::PointerUp {
                position,
                button,
                pointer,
            } => {
                self.surface.window.borrow().pointer.set(position);
                let now = self.touched_at(pointer);
                self.surface.tree.input_up(pointer, position, button, now);
            }
            InputEvent::PointerLeft { pointer } => self.surface.tree.input_left(pointer),
            InputEvent::PointerCancelled { pointer } => {
                self.surface.tree.input_cancelled(pointer);
            }
            InputEvent::PointerHandedOver { position, pointer } => {
                let now = self.now();
                self.surface
                    .tree
                    .contact_handed_over(pointer, position, now);
            }
            InputEvent::Pinch { phase, scale } => {
                let tree = &mut self.surface.tree;
                tree.touchpad_gesture(phase, scale, Point::default());
            }
            InputEvent::Pan { phase, delta } => {
                self.surface.tree.touchpad_gesture(phase, 1.0, delta);
            }
            InputEvent::Wheel { delta } => self.surface.tree.wheel(delta),
            InputEvent::Key(key) => {
                self.surface.tree.modifiers = key.modifiers;
                let handled = self.surface.tree.key(&key);
                while self.surface.tree.tab_waits() {
                    self.apply_updates();
                    self.surface.tree.finish_tab();
                }
                self.surface.modifiers = key.modifiers;
                if handled == Handled::No && key.pressed && !key.repeat && key.key == Key::Escape {
                    crate::window::close_menu(&self.surface.window.borrow());
                }
            }
            InputEvent::ModifiersChanged(modifiers) => {
                self.surface.modifiers = modifiers;
                self.surface.tree.modifiers = modifiers;
            }
            InputEvent::Clipboard(action) => self.surface.tree.clipboard(action),
            InputEvent::ImeCommit { text } => self.surface.tree.ime_commit(&text),
            InputEvent::ImePreedit { text, cursor } => self.surface.tree.ime_preedit(&text, cursor),
            InputEvent::ImeEdit { key, edit } => self.surface.tree.ime_edit(key, edit),
            InputEvent::PointerMotion { delta } => self.surface.tree.pointer_motion(delta),
            InputEvent::FileHovered { files, position } => {
                self.surface.window.borrow().pointer.set(position);
                self.surface.tree.file_hover(&files, position);
            }
            InputEvent::FileDropped { files, position } => {
                self.surface.window.borrow().pointer.set(position);
                self.surface.tree.file_drop(&files, position);
            }
            InputEvent::TextHovered { position } => {
                self.surface.window.borrow().pointer.set(position);
                self.surface.tree.text_hover(position);
            }
            InputEvent::TextDropped { text, position } => {
                self.surface.window.borrow().pointer.set(position);
                self.surface.tree.text_drop(&text, position);
            }
            InputEvent::FileHoverCancelled => self.surface.tree.file_hover_cancel(),
            InputEvent::WindowFocus(focused) => {
                // A window that loses the input focus drops its input method
                // context, so a composition must not outlive the focus. The
                // empty preedit is the clear. It frees the pointer too, and
                // ends a press whose release the window may never deliver,
                // so a drag and the holds it keeps end with the focus.
                DeferredWakes::run(|writes| {
                    writes.set(&self.surface.window.borrow().focused, focused);
                    if !focused {
                        self.surface.tree.ime_preedit("", None);
                        self.surface.tree.release_pointer_lock();
                        self.surface.tree.close_transient_overlays();
                        self.surface.tree.release_press();
                    }
                });
            }
        }
        self.surface.tree.ask_by_finger(None);
        #[cfg(not(target_arch = "wasm32"))]
        self.note_drag();
        self.note_handled();
    }

    /// Ends the input focus of every other surface, since the window system
    /// can name the new holder before it tells the old one.
    fn take_focus_from_others(&mut self) {
        use crate::reactive::Read;
        let focused = |surface: &Surface| {
            #[cfg(not(target_arch = "wasm32"))]
            if surface.picture.is_some() {
                return false;
            }
            surface.window.borrow().focused.read(|focused| *focused)
        };
        while let Some(other) = self
            .others
            .iter()
            .find(|slot| focused(&slot.surface))
            .map(|slot| slot.surface.id)
            && let Some(mut other) = self.surface_mut(other)
        {
            #[cfg(not(target_arch = "wasm32"))]
            other.lose_focus();
            #[cfg(target_arch = "wasm32")]
            other.handle_event(InputEvent::WindowFocus(false));
        }
    }

    /// Runs `read` on the widget that shows at `position`, in logical pixels,
    /// for a pointer of this `kind`, if that is a `W`, and returns what it
    /// returns.
    ///
    /// The result is `None` where something else lies above the widget, also
    /// something disabled or fading out and a tooltip, where a clip cuts it off,
    /// where it is disabled, and while a press there would close a popup. A windowing layer
    /// that shows a view of the system in the place of a widget asks this
    /// before it lets the view have a finger, and again when the finger goes up.
    pub fn widget_under<W: crate::widget::Widget, R>(
        &self,
        position: Point,
        kind: PointerKind,
        read: impl FnOnce(&W) -> R,
    ) -> Option<R> {
        let widget: &dyn Any = self.surface.tree.widget_under(position, kind)?;
        widget.downcast_ref().map(read)
    }

    /// Returns the first `W` that `is` picks out and that a screen reader and
    /// the keyboard reach.
    ///
    /// They reach none that is hidden, fading out or behind a modal dialog,
    /// and one that a scroll view cuts off they do. A windowing layer that
    /// shows views of the system in the place of widgets finds the widget of
    /// such a view with this.
    #[doc(hidden)]
    pub fn find_widget<W: crate::widget::Widget>(
        &self,
        is: impl Fn(&W) -> bool,
    ) -> Option<WidgetId> {
        self.surface.tree.find_widget(&|widget| {
            let widget: &dyn Any = widget;
            widget.downcast_ref().is_some_and(&is)
        })
    }

    /// Returns whether the widget `id` still exists, also while it is hidden.
    #[doc(hidden)]
    pub fn has_widget(&self, id: WidgetId) -> bool {
        self.surface.tree.widget(id).is_some()
    }

    /// Returns what `read` returns for the widget `id`, or `None` when that is
    /// no `W` or is gone.
    #[doc(hidden)]
    pub fn read_widget<W: crate::widget::Widget, R>(
        &self,
        id: WidgetId,
        read: impl FnOnce(&W) -> R,
    ) -> Option<R> {
        let widget: &dyn Any = self.surface.tree.widget(id)?;
        widget.downcast_ref().map(read)
    }

    /// Returns whether a finger scrolls something, or did so and was lifted
    /// since the last call. A quick finger can do both between two calls.
    ///
    /// A finger that came with [`InputEvent::PointerHandedOver`] scrolls once
    /// it has moved far enough, or at once when it stops a fling.
    pub fn take_panning(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            let window = self.visit(shown.window);
            return window.is_some_and(|mut window| window.take_panning());
        }
        self.surface.tree.take_panning()
    }

    /// Returns the pointer position the last pointer or file event reported,
    /// in logical pixels.
    ///
    /// The position starts at the origin and moves only when such an event
    /// carries a position, so it lags the real pointer until the first event
    /// arrives.
    pub fn pointer_position(&self) -> Point {
        self.surface.window.borrow().pointer.get()
    }

    /// Returns whether a node holds the pointer lock, so the windowing layer
    /// hides the pointer, keeps it in place and hands the app its raw motion
    /// as [`InputEvent::PointerMotion`].
    ///
    /// A node holds it while the signal it passed to
    /// [`Element::lock_pointer`](crate::element::Element::lock_pointer)
    /// reads `true`, the node is enabled and neither it nor any ancestor
    /// is hidden or fading out.
    pub fn pointer_locked(&self) -> bool {
        self.window().tree.pointer_lock_holder().is_some()
    }

    /// Returns the keyboard modifiers the last key or modifiers event
    /// reported.
    ///
    /// They start at none and change only when one of those events arrives.
    pub fn modifiers(&self) -> Modifiers {
        self.window().modifiers
    }

    /// Returns the root owner, for the crate's own tests.
    #[cfg(test)]
    pub(crate) fn root(&self) -> &Owner {
        &self.root
    }

    /// Returns the node that holds the keyboard focus, when one does.
    ///
    /// A press on a focusable node focuses it, a press elsewhere clears the
    /// focus, and Tab moves it. While a focus trap is mounted, a press
    /// outside the trap leaves the focus where it is, and Tab moves it within
    /// the trap only. Removing the focused node clears the focus, and
    /// removing or hiding a trap returns the focus to the node that held it
    /// when the trap mounted or last showed.
    pub fn focused(&self) -> Option<WidgetId> {
        self.surface.tree.focused()
    }

    /// Returns the node that the keys act on while the focus stays on
    /// [`App::focused`], as [`Element::accessible_active`] marks it, such as
    /// the highlighted option under a field that filters a list. An
    /// accessibility backend reports it as the active descendant of the
    /// focused node.
    ///
    /// Returns [`None`] without a focused node, and when the marked node is
    /// gone or out of the reach of a screen reader.
    ///
    /// [`Element::accessible_active`]: crate::element::Element::accessible_active
    pub fn active_descendant(&self) -> Option<WidgetId> {
        self.surface.tree.active_descendant()
    }

    /// Returns a counter that advances whenever the keyboard focus changes
    /// widget or indexed stop, including when focus is cleared. Comparing
    /// two readings detects a departure and return to the same point even
    /// when [`App::focused`] and [`App::focused_stop`] still match.
    /// Requesting the current point again leaves the counter unchanged.
    /// The counter wraps after [`u64::MAX`].
    pub fn focus_revision(&self) -> u64 {
        self.surface.tree.focus_revision
    }

    /// Returns the owner and zero-based index of the focused widget stop.
    /// An ordinary focused widget has no indexed stop. Accessibility
    /// projections use this to focus a widget's virtual child.
    pub fn focused_stop(&self) -> Option<(WidgetId, usize)> {
        self.surface.tree.focused_stop()
    }

    /// Returns the count of indexed focus stops this widget reports, or zero
    /// when the id is stale or the widget has only ordinary node focus.
    pub fn focus_stops(&self, id: WidgetId) -> usize {
        self.surface.tree.focus_stops(id)
    }

    /// Returns an indexed stop's laid-out rectangle in window coordinates.
    /// Missing widgets, stops and not-yet-laid-out rectangles return `None`.
    pub fn focus_stop_rect(&self, id: WidgetId, index: usize) -> Option<Rect> {
        self.surface.tree.focus_stop_rect(id, index)
    }

    /// Returns whether the keyboard navigation mode is on.
    ///
    /// A Tab or an arrow key turns the mode on and a pointer press turns it
    /// off, so a focus ring can draw for keyboard users alone. A node carries
    /// the keyboard focus bit only while it holds the focus and this mode is
    /// on.
    pub fn keyboard_navigation(&self) -> bool {
        self.surface.tree.keyboard_nav()
    }

    /// Returns the area the focused widget reports to the input method, in
    /// window coordinates, when it reports one.
    ///
    /// This is [`None`] while no widget reports an area, which is the default,
    /// while nothing is focused, and while the focused node sits outside an
    /// active focus trap. A window presents the area to the
    /// operating system so the input method can anchor its candidate window to
    /// it.
    pub fn ime_area(&self) -> Option<Rect> {
        self.typed_area(self.window().tree.ime_area()?)
    }

    /// Returns what the text the focused widget takes is for, as its
    /// [`Widget::ime_purpose`](crate::widget::Widget::ime_purpose) says, or
    /// ordinary text when no widget that takes keys holds the focus. A
    /// window passes it to the input method with the area.
    pub fn ime_purpose(&self) -> crate::input::ImePurpose {
        self.window().tree.ime_purpose()
    }

    /// Returns what a finger does to the text of the focused widget, as its
    /// [`Widget::text_touch`](crate::widget::Widget::text_touch) says, or
    /// nothing when no widget that takes keys holds the focus.
    pub fn text_touch(&self) -> crate::input::TextTouch {
        self.window().tree.text_touch()
    }

    /// Returns the selection over many texts that has the focus.
    #[doc(hidden)]
    pub fn touch_selection(&self) -> Option<Rc<dyn crate::input::TouchSelection>> {
        self.surface.tree.touch_selection().cloned()
    }

    /// Returns the part of [`App::touch_selection`] that shows, its first text
    /// that does, and the origin of that one, both on the surface.
    #[doc(hidden)]
    pub fn touch_selection_place(&self) -> Option<(Rect, WidgetId, Point)> {
        self.surface.tree.touch_selection_place()
    }

    /// Tells the focused widget that the platform closed the menu over its
    /// text. The selection stays.
    pub fn close_text_menu(&mut self) {
        self.surface.tree.close_text_menu();
    }

    /// Returns whether the input method has to start over, and clears the
    /// request.
    ///
    /// [`App::remount`] replaces every text field, so a composition the
    /// operating system still holds belongs to an editor that no longer
    /// exists, and committing it would write into its replacement. A window
    /// that reads `true` turns the input method off for a moment and drops
    /// the composition events that arrive meanwhile, before it reports the
    /// next [`App::ime_area`]. On Wayland that drops the composition. On
    /// X11 a late composition event can still arrive after it, and macOS
    /// keeps the composition when its input method turns off.
    pub fn take_ime_reset(&mut self) -> bool {
        std::mem::take(&mut self.surface.ime_reset)
    }

    /// Returns the surface size in physical pixels.
    ///
    /// This is the viewport multiplied by the scale and rounded to the nearest
    /// pixel. A viewport or scale that gives a negative or NaN size gives zero
    /// on that axis.
    pub fn surface_size(&self) -> (u32, u32) {
        self.surface.physical_size()
    }

    /// Returns the size in logical pixels that the content of the surface would
    /// like to have, at most `room`, for a window that fits its content, such
    /// as a menu.
    ///
    /// The content takes the width it has without wrapping, and wraps where
    /// that is more than the room. The width and height of the root element
    /// count, which a frame replaces by those of the window.
    ///
    /// This runs the effects that wait and then the layout. It lays out twice
    /// when the content wraps, and three times when the padding or the margin
    /// of the root element is a share of the width of the window. It paints
    /// nothing, and it works before the first frame. Until something changes
    /// the layout, the same question gets the same answer without a layout.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::widget::panel;
    ///
    /// let config = AppConfig {
    ///     viewport: Size::new(400.0, 300.0),
    ///     scale: 1.0,
    ///     clear_color: Color::WHITE.into(),
    ///     repaint: RepaintMode::Damage,
    /// };
    /// let mut app = App::new(config, || panel().size(Size::new(120.0, 60.0)));
    /// let room = Size::new(100.0, 100.0);
    /// assert_eq!(app.wanted_size(room), Size::new(100.0, 60.0));
    /// ```
    ///
    /// # Panics
    ///
    /// Panics in debug builds when one effect keeps waking itself, as
    /// [`flush`](crate::reactive::flush) does.
    pub fn wanted_size(&mut self, room: Size) -> Size {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            let wanted = self.wanted_picture(shown, room);
            return wanted.map_or(Size::default(), |(_, size)| size);
        }
        self.apply_updates();
        let late = self.surface.queue.late_nodes();
        self.surface.tree.wanted_size(room, &late)
    }

    /// Returns the size of a window that is as large as its content, in whole
    /// logical pixels: at least `least`, at most `most`, and never larger than its
    /// monitor, or than the smallest one while it is on none.
    ///
    /// # Panics
    ///
    /// Panics like [`App::wanted_size`].
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn fitted_size(&mut self, least: Size, most: Size) -> Size {
        let smaller = |one: Size, other: Size| Size {
            width: one.width.min(other.width),
            height: one.height.min(other.height),
        };
        let own = crate::window::output_size(&self.surface.window.borrow());
        let monitor = own.or_else(|| {
            let shared = self.shared.borrow();
            let outputs = shared.outputs.as_ref()?;
            outputs.read(|outputs| outputs.iter().map(|output| output.size).reduce(smaller))
        });
        let is_known = |size: &Size| size.width > 0.0 && size.height > 0.0;
        let room = monitor
            .filter(is_known)
            .map_or(most, |monitor| smaller(most, monitor));
        let wanted = self.wanted_size(room);
        let size = Size {
            width: wanted.width.max(least.width),
            height: wanted.height.max(least.height),
        };
        smaller(size, room)
    }

    /// Returns where a popup goes now, and the size that its content would like
    /// to have in this `room`. A surface that is no popup returns `None`.
    ///
    /// The shadow of the place is part of the size, and comes on top of the
    /// room. Everything else is as with [`App::wanted_size`].
    ///
    /// # Panics
    ///
    /// Panics like [`App::wanted_size`].
    pub fn wanted_popup(&mut self, room: Size) -> Option<(PopupPlace, Size)> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            return self.wanted_picture(shown, room);
        }
        let place = self.surface.place?;
        let shadow = place.shadow;
        let size = self.wanted_size(Size {
            width: room.width + shadow.left + shadow.right,
            height: room.height + shadow.top + shadow.bottom,
        });
        Some((place, size))
    }

    /// Returns whether [`App::wanted_size`] or [`App::wanted_popup`] may have
    /// another answer than the last time. It says so once, and then not until the
    /// next question.
    ///
    /// This runs the effects that wait, but no layout. A windowing layer asks
    /// it after it handed events over and after a frame.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when one effect keeps waking itself, as
    /// [`flush`](crate::reactive::flush) does.
    pub fn take_wanted_change(&mut self) -> bool {
        self.apply_updates();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            return self.take_picture_move(shown);
        }
        self.surface.tree.take_wanted_change()
    }

    /// Runs one frame and returns what the renderer has to draw.
    ///
    /// The frame runs these steps in order:
    ///
    /// 1. The values other threads sent through the app's channels: each
    ///    handler runs inside the owner that created its channel, delivering
    ///    at most what the queue held when the drain reached it.
    /// 2. The timers that are due on the app's clock, then the tick callback,
    ///    when one is set.
    /// 3. Reactive effects and the updates they queue, until neither has work
    ///    left. A signal write therefore lands before layout, including one a
    ///    channel handler or a timer made at the start of the frame.
    /// 4. The nodes whose motion was still moving at their last paint, a
    ///    spring or a widget that animates, which repaint. Then the
    ///    layout pass, which runs the layout engine only when a node needs
    ///    it.
    /// 5. The paint pass, which regenerates the operations of the nodes that
    ///    changed and reports their old and new bounds as damage.
    /// 6. The display list, rebuilt only when something may have changed.
    ///    A newly rounded hit clip can then require a stationary pointer
    ///    retest. Its style changes belong to the next frame, not this list.
    /// 7. Damage conversion and merging, then the output.
    ///
    /// Work from channel handlers, timers, the tick and layout that settles
    /// before paint does not request a redundant frame. A batch of rejected
    /// reveals can drain before paint. New submissions use the ordinary
    /// frame budget even when a rejection caused them indirectly.
    ///
    /// The output borrows the app until it is dropped, so read [`App::stats`]
    /// either before the output is kept or after it is let go.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when no round of flushing and applying is quiet
    /// within the frame's 16 rounds, not counting the rounds that drain a
    /// batch of rejected reveals. That can happen when a mounted child or a
    /// widget's bind function writes a signal
    /// that leads back to the same update. A layout hook can also write back
    /// to the layout that called it. Release builds carry on with the state
    /// they reached and request a later frame for any pending work.
    ///
    /// A clear color token that remains undefined after bindings settle
    /// also panics in debug builds. Release builds draw magenta instead.
    ///
    /// Also panics in debug builds when one effect would run more than 16 times
    /// in one flush. It writes a signal it has already read in that run, or
    /// another effect keeps waking it. Release builds drop the extra run, so a
    /// binding can keep an outdated value until one of its sources changes
    /// again. Each round's flush starts new counts. Neither limit stops a body
    /// that never returns or effects that keep creating new ones.
    pub fn frame(&mut self) -> FrameOutput<'_> {
        self.run_frame(None)
    }

    /// Runs one frame like [`App::frame`] that counts as the one at `time`.
    ///
    /// A windowing layer that is told when the display refreshed passes that
    /// time, so animations and the tick callback move by even steps although
    /// the frame starts a little later each time. A time before the last frame
    /// of the surface counts as the time of that frame. Timers read the app's
    /// clock as always, and the tick gets no time before the last input,
    /// message or timer that the app handled.
    ///
    /// # Panics
    ///
    /// Panics like [`App::frame`].
    pub fn frame_at(&mut self, time: Instant) -> FrameOutput<'_> {
        self.run_frame(Some(time))
    }

    /// Runs one frame at `time`, or at the moment its messages and timers are
    /// done.
    fn run_frame(&mut self, time: Option<Instant>) -> FrameOutput<'_> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(shown) = self.surface.picture {
            return self.picture_frame(shown, time);
        }
        let retest_pointer = self.advance(time, true);
        #[cfg(not(target_arch = "wasm32"))]
        self.wake_stale(None);
        self.window_output(retest_pointer)
    }

    /// Brings the tree to `time`, up to its painted operations, and keeps the
    /// damage for the surfaces that show it. The tick only runs with `ticks`,
    /// which is for a frame of the window itself.
    fn advance(&mut self, time: Option<Instant>, ticks: bool) -> Option<LateClipRetest> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.end_focus();
            self.look_beside();
        }
        let quiet = QuietWakes::enter(&self.surface.owner.0);
        let delivered = crate::channel::drain_all(&self.channels);
        if timer::fire_due(&self.timers) || delivered {
            self.note_handled();
        }

        let time = time.unwrap_or_else(|| self.now());
        self.surface.last_frame = self.surface.last_frame.max(time);
        let [now, moving, motion] = self.motion.of_frame(self.surface.last_frame);
        self.surface.tree.set_now(motion);
        if ticks
            && self.motion.still.is_none()
            && self.surface.id == self.root_id
            && let Some(tick) = &mut self.tick
        {
            tick(now);
        }
        self.surface.tree.run_touch_deadlines(now);
        self.surface.tree.step_flings(moving);

        let mut rounds = 0u32;
        let mut rounds_left = MAX_FLUSH_ROUNDS;
        let mut drain_rounds = 0;
        self.surface.tree.reveals_ordered = false;
        let mut fixed_end = usize::MAX;
        let mut after_rejection = None;
        let mut prepared = false;
        self.surface.stats.layout_ran = false;
        self.surface.stats.flush = Duration::ZERO;
        self.surface.stats.layout = Duration::ZERO;
        let settled = loop {
            rounds = rounds.saturating_add(1);
            let updated = after_rejection
                .take()
                .unwrap_or_else(|| self.flush_and_apply(false));

            if self.surface.tree.draining_before.is_none() {
                drain_rounds = 0;
            }
            let budget = if drain_rounds > 0 {
                &mut drain_rounds
            } else {
                &mut rounds_left
            };
            *budget = budget.saturating_sub(1);
            let deadline = *budget == 0;
            if !updated || deadline {
                if !prepared {
                    self.surface.tree.finish_exits();
                    prepared = true;
                }
                self.surface.tree.finish_kept_moves();
                if self.surface.tree.has_staged_destinations()
                    && !self.surface.tree.take_ordinary_batch()
                    && !updated
                    && !self.has_pending_updates()
                {
                    self.surface.tree.retire_stale_reveals();
                    if self.has_pending_updates() {
                        if !deadline {
                            continue;
                        }
                    } else {
                        self.surface.tree.take_ordinary_batch();
                    }
                }
                let layout_start = Instant::now();
                if self.surface.tree.layout_round(self.surface.config.viewport) {
                    self.surface.stats.layout_ran = true;
                    fixed_end = usize::MAX;
                }
                self.surface.stats.layout += layout_start.elapsed();
                if !updated && !self.surface.tree.layout_is_dirty() && !self.has_pending_updates() {
                    match self.settle_reveals(&mut fixed_end) {
                        RevealSettlement::Settled => break true,
                        RevealSettlement::Pending => {}
                        RevealSettlement::Rejected => {
                            after_rejection = Some(self.flush_and_apply(false));
                            if self.surface.tree.draining_before.is_some() {
                                drain_rounds = MAX_FLUSH_ROUNDS;
                                continue;
                            }
                        }
                    }
                }
            }
            if deadline {
                #[cfg(feature = "devtools")]
                reactive::runtime::trace_round_cycle(&self.surface.owner.0);
                debug_assert!(
                    !deadline,
                    "the update queue did not settle in {MAX_FLUSH_ROUNDS} rounds, \
                     so applying updates or layout keeps waking a binding in a cycle"
                );
                break false;
            }
        };
        self.surface.stats.flush_rounds = rounds;
        (
            self.surface.stats.measure_queries,
            self.surface.stats.layout_cache_hits,
        ) = self.surface.tree.take_measure_queries();
        let retry_reveal = self.surface.tree.finish_frame_layout(settled);
        drop(quiet);
        self.note_handled();
        if !settled || retry_reveal {
            self.surface.owner.0.wake();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.others.is_empty() {
            self.apply_backlog(rounds > 1, true);
        }

        self.surface.tree.queue_animations();
        if std::mem::take(&mut self.surface.damage_taken) {
            self.surface.damage.clear();
        }
        let paint_start = Instant::now();
        let (painted, retest_pointer) = self.surface.tree.paint(&mut self.surface.damage);
        self.surface.stats.nodes_painted = painted;
        self.surface.stats.paint = paint_start.elapsed();
        self.surface.painted |= painted > 0;
        self.surface.tree.settle_flings();
        if let Some(tasks) = crate::task::book_of(&self.channels) {
            tasks.frame_ran(&self.surface.owner.0.data().scope);
        }
        self.timers.borrow_mut().framed = true;
        retest_pointer
    }

    /// Hands out what the window of the surface shows.
    fn window_output(&mut self, retest_pointer: Option<LateClipRetest>) -> FrameOutput<'_> {
        let (clear, transparent) = self.clear_value(true);
        if let Some(transparent) = transparent
            && self.surface.warned_clear.insert(transparent)
        {
            crate::diagnostics::warn(
                "the clear color token resolved to translucent; drawing it opaque",
            );
        }
        let full = self.surface.force_full
            || clear != self.surface.resolved_clear
            || self.surface.config.repaint == RepaintMode::Full;
        self.surface.resolved_clear = clear;
        self.surface.force_full = false;
        #[cfg(not(target_arch = "wasm32"))]
        let full = {
            let surface = &mut *self.surface;
            surface.tree.set_backing(clear);
            let corners = surface.tree.window_corners();
            std::mem::replace(&mut surface.corners, corners) != corners || full
        };

        let list_start = Instant::now();
        let painted = std::mem::take(&mut self.surface.painted);
        if full || painted || !self.surface.damage.is_empty() {
            self.surface.tree.build_display_list(&mut self.surface.list);
            #[cfg(feature = "devtools")]
            {
                self.surface.remounted_externals = None;
            }
        }
        self.surface.stats.list = list_start.elapsed();

        if let Some(retest) = retest_pointer {
            self.surface.tree.retest_pointer_after_clip(retest);
            if self.surface.tree.has_pending_work() {
                self.surface.owner.0.wake();
            }
        }

        if full {
            self.surface.damage.add_full();
        }

        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        if self
            .surface
            .carrying
            .as_mut()
            .is_some_and(|carrying| !carrying.frame_ended())
        {
            self.surface.carrying = None;
        }

        self.surface.damage_taken = true;
        self.finish_damage();

        let surface: &mut Surface = &mut self.surface;
        let (clear_color, scale) = (surface.resolved_clear, surface.config.scale);
        #[cfg(not(target_arch = "wasm32"))]
        let clear_color = match surface.corners {
            Some(_) => Color::TRANSPARENT,
            None => clear_color,
        };
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        let on = {
            surface.finder.take(&mut surface.tree.scrolls);
            let (width, height) = surface.physical_size();
            moves::Surface {
                scale,
                width,
                height,
            }
        };
        let externals = surface.tree.externals();
        let damage = surface.damage.finished();
        if !damage.is_empty() {
            surface.key.frame += 1;
            let list = &mut surface.list;
            list.record(surface.key, damage, full, clear_color, scale, externals);
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            if let Some((hulls, others)) = surface.damage.scrolled()
                && !list.has_filters()
            {
                let start = Instant::now();
                let finder = &mut surface.finder;
                list.find_moves(|items, scopes, moves| {
                    finder.find(items, scopes, hulls, others, on, moves)
                });
                surface.stats.damage += start.elapsed();
            }
        }
        FrameOutput {
            list: &surface.list,
            externals,
            damage,
            full,
            clear_color,
            scale,
        }
    }

    /// Turns the damage of the surface into physical pixels.
    fn finish_damage(&mut self) {
        let (width, height) = self.surface_size();
        let damage_start = Instant::now();
        let surface: &mut Surface = &mut self.surface;
        let Surface {
            list,
            damage,
            config,
            scopes,
            ..
        } = surface;
        if list.has_backdrops() {
            scopes.find(list.items(), config.scale, width, height);
        } else {
            scopes.all.clear();
        }
        damage.set_readers(scopes.readers(config.scale));
        let (damage, damage_pixels_before_merge) =
            self.surface
                .damage
                .finish_measured(self.surface.config.scale, width, height);
        self.surface.stats.damage = damage_start.elapsed();
        self.surface.stats.damage_rects = damage.len() as u32;
        self.surface.stats.damage_pixels = damage.iter().map(|rect| rect.area()).sum();
        self.surface.stats.damage_pixels_before_merge = damage_pixels_before_merge;
    }

    /// Leaves the separate inspector's effects for its own frame. This
    /// applies to both [`App::frame`] and [`App::needs_frame`]. Other
    /// pending effects keep their relative order. A wake for the inspector
    /// stays outstanding until a flush serves it. When no flush is running,
    /// [`reactive::flush`] drains pending effects across the thread.
    ///
    /// The inspector finds this app through [`Owner::inspected_root`].
    ///
    /// Each surface has an inspector of its own. The window calls this once
    /// when it installs its inspector.
    /// The association keeps neither app alive.
    #[cfg(feature = "devtools")]
    pub fn set_frame_inspector(&mut self, inspector: &App) {
        let scope = &inspector.root.data().scope;
        scope
            .inspected
            .replace(Rc::downgrade(self.surface.owner.0.data()));
        self.surface.inspector = Rc::downgrade(scope);
    }

    fn settle_reveals(&mut self, fixed_end: &mut usize) -> RevealSettlement {
        self.surface.tree.finish_layout_reveals();
        if !self.surface.tree.has_deferred_reveals() {
            return RevealSettlement::Settled;
        }
        *fixed_end = self.surface.tree.order_reveals(*fixed_end);
        let mut fixed = *fixed_end;
        while !self.has_pending_updates() {
            let more = self.surface.tree.deliver_reveals(&mut fixed, fixed_end);
            self.surface.tree.run_layout_handlers();
            if self.surface.tree.layout_is_dirty() || self.has_pending_updates() {
                if more {
                    return RevealSettlement::Rejected;
                }
                break;
            }
            if !more {
                self.surface.tree.finish_measured_reveal();
                if !self.has_pending_updates() {
                    return RevealSettlement::Settled;
                }
                break;
            }
        }
        RevealSettlement::Pending
    }

    fn flush_and_apply(&mut self, ahead: bool) -> bool {
        let start = Instant::now();
        let flushed = self.flush_effects();
        let queue = &self.surface.queue;
        let applied = queue.apply(&mut self.surface.tree, ahead);
        self.surface.stats.flush += start.elapsed();
        flushed || applied
    }

    fn has_pending_updates(&self) -> bool {
        self.surface.queue.has_pending() || self.has_pending_effects()
    }

    fn has_pending_effects(&self) -> bool {
        #[cfg(feature = "devtools")]
        if let Some(scope) = self.surface.inspector.upgrade() {
            return reactive::runtime::has_pending_except(&scope);
        }
        reactive::runtime::has_pending_effects()
    }

    fn flush_effects(&self) -> bool {
        #[cfg(feature = "devtools")]
        if let Some(scope) = self.surface.inspector.upgrade() {
            return reactive::runtime::flush_except(&scope);
        }
        reactive::flush()
    }

    /// Returns the timings and counts of the last frame.
    pub fn stats(&self) -> &FrameStats {
        &self.surface.stats
    }

    /// Visits every visible node of the tree in paint order, for diagnostics.
    ///
    /// `visit` receives the node's depth, with the root at zero, the full name
    /// of the widget's concrete type, and the node's absolute rectangle in
    /// logical pixels as the last layout pass left it. A hidden node and its
    /// subtree are skipped, because they are laid out as empty and paint
    /// nothing. The tree itself stays private, so this is the only way code
    /// outside this crate can describe the structure of a frame.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::app::{App, AppConfig, RepaintMode};
    /// use smudge_core::geometry::{Color, Size};
    /// use smudge_core::style::px;
    /// use smudge_core::widget::panel;
    ///
    /// let mut app = App::new(
    ///     AppConfig {
    ///         viewport: Size {
    ///             width: 100.0,
    ///             height: 50.0,
    ///         },
    ///         scale: 1.0,
    ///         clear_color: Color::WHITE.into(),
    ///         repaint: RepaintMode::Damage,
    ///     },
    ///     || panel().child(panel().width(px(10.0)).height(px(10.0))),
    /// );
    /// app.frame();
    ///
    /// let mut depths = Vec::new();
    /// app.visit_nodes(|depth, _type_name, _rect| depths.push(depth));
    /// assert_eq!(depths, [0, 1]);
    /// ```
    pub fn visit_nodes(&self, mut visit: impl FnMut(usize, &'static str, Rect)) {
        self.surface.tree.visit_nodes(&mut visit);
    }

    /// Calls `visit` with every node of the tree, hidden ones included,
    /// parents before their children and children in paint order. See
    /// [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn visit_tree(&self, mut visit: impl FnMut(crate::inspect::TreeEntry)) {
        self.surface.tree.visit_tree(&mut visit);
    }

    /// Returns the topmost node at `position`, in logical pixels, disabled
    /// ones included, or `None` where no node is. See [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn node_at(&self, position: Point) -> Option<WidgetId> {
        self.surface.tree.node_at(position)
    }

    /// Returns where the keyboard focus is and the order Tab visits nodes
    /// in. See [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn focus_info(&self) -> crate::inspect::FocusInfo {
        self.surface.tree.focus_info()
    }

    /// Returns what the pointer is over, what it holds and which nodes take
    /// a press. See [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn pointer_info(&self) -> crate::inspect::PointerInfo {
        self.surface.tree.pointer_info()
    }

    /// Returns the visible nodes that assistive technology cannot describe
    /// well: a focusable node without a name, a pressable node without a
    /// role and a text input without a name. See [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn accessibility_warnings(&self) -> Vec<crate::inspect::A11yWarning> {
        self.surface.tree.accessibility_warnings()
    }

    /// Returns the `limit` effects of this app that ran most, most first.
    /// See [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn busiest_effects(&self, limit: usize) -> Vec<crate::inspect::EffectRuns> {
        crate::reactive::runtime::busiest(&self.surface.owner.0, limit)
    }

    /// Returns the cycles of this app's bindings that a flush cut short,
    /// oldest first, at most the last 32 of the thread. See
    /// [`crate::inspect`].
    ///
    /// With the `devtools` feature, every cycle a frame cuts short is also
    /// written to standard error with its places, once per frame it happens
    /// in, so a cycle that persists repeats there.
    #[cfg(feature = "devtools")]
    pub fn cycles(&self) -> Vec<crate::inspect::CycleInfo> {
        crate::reactive::runtime::cycles(&self.surface.owner.0)
    }

    /// Calls `visit` with the app's root owner and every owner under it,
    /// parents first, with what each holds. See [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn visit_owners(&self, mut visit: impl FnMut(crate::inspect::OwnerEntry)) {
        crate::reactive::runtime::visit_owners(&self.surface.owner.0, &mut visit);
    }

    /// Returns the display list the last frame drew, in logical pixels, for
    /// the devtools to draw again elsewhere. See [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn display_list(&self) -> &DisplayList {
        &self.surface.list
    }

    /// Returns the external content for replaying [`App::display_list`].
    /// After a remount, this still holds the content of the last frame until
    /// a new display list replaces it.
    #[cfg(feature = "devtools")]
    pub fn externals(&self) -> &ExternalTable {
        self.surface
            .remounted_externals
            .as_ref()
            .unwrap_or_else(|| self.window().tree.externals())
    }

    /// Returns the color each frame clears the surface with.
    #[cfg(feature = "devtools")]
    pub fn clear_color(&self) -> Color {
        self.surface.resolved_clear
    }

    /// Returns a copy of what the inspector shows of `id`, or `None` when
    /// the node is gone. See [`crate::inspect`].
    #[cfg(feature = "devtools")]
    pub fn node_details(&self, id: WidgetId) -> Option<crate::inspect::NodeDetails> {
        self.surface.tree.node_details(id)
    }

    /// Projects every visible node that reports a role, in paint order.
    ///
    /// This is the tree an accessibility backend reads. A node is projected
    /// when its element set a role or its widget reports one; the children
    /// of a node without a role attach to the nearest projected ancestor.
    /// A hidden node and its subtree are skipped, because they paint
    /// nothing. The bounds are in logical pixels, as the last layout pass
    /// left them.
    pub fn semantics_nodes(&self) -> Vec<SemanticsNode> {
        self.surface.tree.semantics_nodes()
    }

    /// Returns the projected nodes that no projected ancestor holds, in paint
    /// order.
    ///
    /// These are the nodes an accessibility backend attaches to the root it
    /// adds for the window.
    pub fn semantics_roots(&self) -> Vec<WidgetId> {
        self.surface.tree.semantics_roots()
    }

    /// Returns the part of the bounds of `id` that shows, or [`None`] when the
    /// views around it cut it off, when it is hidden and when it is gone.
    ///
    /// [`SemanticsNode::bounds`] are the whole bounds. Less than a hundredth of
    /// a pixel does not count as showing, because the sum of a place and a
    /// scroll is off by that much. What is without a size shows where it lies.
    pub fn visible_bounds(&self, id: WidgetId) -> Option<Rect> {
        self.surface.tree.visible_bounds(id)
    }

    /// Returns whether something in the subtree of `id` shows or has the
    /// focus. An overlay that hangs on the subtree is no part of it.
    pub fn has_visible_part(&self, id: WidgetId) -> bool {
        self.surface.tree.has_visible_part(id)
    }

    /// Projects one node with the children the projection gives it.
    ///
    /// Returns [`None`] when the id is stale, when the node or an ancestor
    /// is hidden, when a modal dialog keeps the node out of the projection,
    /// or when neither the element nor the widget reports a role for it.
    pub fn semantics_node(&self, id: WidgetId) -> Option<SemanticsNode> {
        self.surface.tree.semantics_node(id)
    }

    /// Returns the axis whose arrow keys move the focus inside `id`, which
    /// [`Element::navigate_with_arrows`](crate::element::Element::navigate_with_arrows)
    /// sets.
    ///
    /// An accessibility backend tells it as the direction of a tab list.
    /// Returns [`None`] when the arrows do nothing there, when all of them
    /// move the focus, and when the node is gone.
    pub fn arrow_axis(&self, id: WidgetId) -> Option<Direction> {
        self.surface.tree.arrow_axis(id)
    }

    /// Returns whether [`App::semantics_node`] projects `id`, without
    /// building the node's description, which a text widget makes costly.
    pub fn is_projected(&self, id: WidgetId) -> bool {
        self.surface.tree.is_projected(id)
    }

    /// Returns whether the projection has unread changes.
    ///
    /// A marked widget may still have the same accessible description, so
    /// resolving the pending work can produce an empty incremental update.
    pub fn has_a11y_changes(&self) -> bool {
        self.surface.tree.has_a11y_changes()
    }

    /// Takes the projected nodes that changed since the last call.
    ///
    /// A change that may affect a child list reports its nearest projected
    /// ancestor or sets [`A11yChanges::roots_changed`] for the window.
    /// This includes marks whose prior membership is unknown. A paint-only
    /// mark on a widget known to remain roleless can yield an empty batch.
    /// Stale and hidden ids drop out, and a frame that changed too much sets
    /// [`A11yChanges::reset`] instead of listing every node, so a backend can
    /// rebuild from scratch.
    ///
    /// Taking changes after the frame settles avoids publishing transient state.
    /// Repeated marks for a widget coalesce until a successful take. A later
    /// mark queues the widget for a new batch. Messages waiting
    /// for the next frame can keep [`App::needs_frame`] true even after
    /// the current frame settles. During continuous motion a backend can
    /// send the current tree while deferring a new focus until a later
    /// frame confirms it.
    ///
    /// # Panics
    ///
    /// If a widget panics while resolving its role, the marks and announcements
    /// remain pending for the next call.
    pub fn take_a11y_changes(&mut self) -> A11yChanges {
        self.surface.tree.take_a11y_changes()
    }

    /// Resolves pending accessibility changes with a backend and acknowledges
    /// them when it returns. The backend can query the app while building its
    /// update. The callback receives the node and root changes. Queued
    /// announcements are returned alongside its result on success.
    /// A reset leaves prior membership unknown. Use [`Self::with_a11y_projection`]
    /// to acknowledge a full snapshot or [`Self::take_a11y_changes`] for IDs alone.
    ///
    /// # Panics
    ///
    /// A panic from a widget query or the backend propagates. The pending
    /// marks and announcements remain available on retry.
    pub fn with_a11y_changes<T>(
        &mut self,
        resolve: impl FnOnce(&Self, A11yChanges) -> T,
    ) -> (T, Vec<Announcement>) {
        self.with_a11y_projection(|app, changes| (resolve(app, changes), None))
    }

    /// Resolves changes as in [`Self::with_a11y_changes`]. When the backend
    /// builds a full update, return the [`Self::semantics_nodes`] snapshot it
    /// used. Its widget IDs establish membership on success. For an incremental
    /// update, return `None` to acknowledge the resolved marks.
    ///
    /// # Panics
    ///
    /// If resolution panics, the previous membership and pending changes are
    /// preserved for retry.
    pub fn with_a11y_projection<T>(
        &mut self,
        resolve: impl FnOnce(&Self, A11yChanges) -> (T, Option<Vec<SemanticsNode>>),
    ) -> (T, Vec<Announcement>) {
        let (changes, tops) = self.surface.tree.pending_a11y_changes();
        let reset = changes.reset;
        let (result, full) = resolve(self, changes);
        (
            result,
            self.surface
                .tree
                .finish_a11y_changes(tops, reset, full.as_deref()),
        )
    }

    /// Runs the press handler of `id`, as an accessibility action would.
    ///
    /// This is the same path a press of Enter or Space takes. A stale ID,
    /// a disabled node or a node in a hidden or exiting subtree returns
    /// `false`, and so does every node while a modal dialog blocks the
    /// surface. `true` means a handler ran.
    pub fn press(&mut self, id: WidgetId) -> bool {
        !self.is_inert() && self.surface.tree.run_press(id)
    }

    /// Opens what `id` opens, or closes it when `open` is `false`, as a screen
    /// reader's expand and collapse actions would.
    ///
    /// It runs the handler of
    /// [`Element::on_expand`](crate::element::Element::on_expand), or the press
    /// handler of a node that has none. A node that says nothing of being open,
    /// or that is in this state already, is left alone and `false` is returned,
    /// and so it is wherever [`App::press`] does nothing. `true` means a
    /// handler ran.
    pub fn set_expanded(&mut self, id: WidgetId, open: bool) -> bool {
        self.apply_updates();
        !self.is_inert() && self.surface.tree.expand(id, open)
    }

    /// Steps the value of `id` one step up, or down when `up` is `false`, as
    /// a screen reader's increment or decrement action would: it focuses the
    /// node and presses Up or Down there, which a slider or a spin button
    /// takes as a step. The keys carry no modifiers, and the ones the user
    /// holds stay held for the input that follows.
    ///
    /// A node that cannot take the focus, or that an active focus trap
    /// keeps the keyboard from, is left alone and `false` is returned.
    /// `true` means the key reached the node.
    pub fn step_value(&mut self, id: WidgetId, up: bool) -> bool {
        if self.surface.tree.behind_trap(id) || !self.request_focus(id) {
            return false;
        }
        let key = if up {
            crate::input::Key::ArrowUp
        } else {
            crate::input::Key::ArrowDown
        };
        let held = self.surface.modifiers;
        for pressed in [true, false] {
            self.handle_event(InputEvent::Key(crate::input::KeyEvent {
                key: key.clone(),
                pressed,
                repeat: false,
                modifiers: Modifiers::default(),
                text: None,
            }));
        }
        self.handle_event(InputEvent::ModifiersChanged(held));
        true
    }

    /// Scrolls the view `id` by a page in `direction`, as a screen reader's
    /// scroll action would, and returns whether it moved.
    ///
    /// The page is what the view shows less the row at the edge it scrolls
    /// towards, or less one line in a view without rows, so what the reader
    /// spoke last stays in sight. It runs the view's own wheel handler, so a
    /// list that builds its rows as it scrolls builds them here as well, and
    /// the views around it never move.
    ///
    /// Only a node whose [`SemanticsNode::scroll`] has room in `direction`
    /// moves. A slider or a spin button has none and keeps its steps, which
    /// [`App::step_value`] takes. A disabled or hidden view stays where it is,
    /// and so does every view while a modal dialog blocks the surface.
    pub fn scroll(&mut self, id: WidgetId, direction: crate::semantics::ScrollDirection) -> bool {
        !self.is_inert() && self.surface.tree.scroll(id, direction)
    }

    /// Whether the live widget reports accessibility text editing support.
    pub fn text_editable(&self, id: WidgetId) -> bool {
        self.surface.tree.text_editable(id)
    }

    /// Moves an editor's selection, using the offsets its accessibility text
    /// exposes. Hidden, disabled, or composing editors decline the request, and
    /// so does every editor while a modal dialog blocks the surface.
    pub fn set_text_selection(
        &mut self,
        id: WidgetId,
        selection: crate::semantics::TextSelection,
    ) -> bool {
        !self.is_inert()
            && self
                .surface
                .tree
                .edit_accessible_text(id, crate::tree::Dirty::Paint, |widget| {
                    widget.set_text_selection(selection)
                })
    }

    /// Replaces the selected text in an editor as one undo step. The action
    /// focuses the field without using the system clipboard.
    pub fn replace_selected_text(&mut self, id: WidgetId, text: &str) -> bool {
        !self.is_inert()
            && self
                .surface
                .tree
                .edit_accessible_text(id, crate::tree::Dirty::Layout, |widget| {
                    widget.replace_selected_text(text)
                })
    }

    /// Replaces the whole text of an editor as one undo step.
    pub fn set_text_value(&mut self, id: WidgetId, text: &str) -> bool {
        !self.is_inert()
            && self
                .surface
                .tree
                .edit_accessible_text(id, crate::tree::Dirty::Layout, |widget| {
                    widget.set_text_value(text)
                })
    }

    /// Runs the link at `index` of the links `id` reports, as a screen
    /// reader's press on the link would.
    ///
    /// A stale ID, a disabled node, a node in a hidden or exiting subtree
    /// or an index past its links returns `false`. `true` means the link's
    /// action ran.
    pub fn press_link(&mut self, id: WidgetId, index: usize) -> bool {
        !self.is_inert() && self.surface.tree.run_link(id, index)
    }

    /// Moves the keyboard focus to `id`, as an accessibility action would.
    ///
    /// A node that is not focusable, or that cannot hold the focus because
    /// it is disabled or hidden, is left alone and `false` is returned. A
    /// node that already holds the focus keeps it and `true` is returned.
    /// Unlike the autofocus request, an active focus trap does not confine
    /// this one: the trap binds Tab movement and pointer presses, not an
    /// explicit request that names its node. When the node holds the focus
    /// afterwards, the next frame scrolls it into view as
    /// [`Element::on_reveal`](crate::element::Element::on_reveal) describes.
    pub fn request_focus(&mut self, id: WidgetId) -> bool {
        !self.is_inert() && self.surface.tree.request_focus(id)
    }

    /// Moves the keyboard focus to `id` like [`App::request_focus`], but
    /// scrolls nothing, as a press does. This is for a windowing layer whose
    /// own view in the place of the widget took the focus.
    #[doc(hidden)]
    pub fn focus_in_place(&mut self, id: WidgetId) -> bool {
        !self.is_inert() && self.surface.tree.focus_in_place(id)
    }

    /// Focuses an indexed stop of a widget and reveals it in the next frame.
    /// A disabled or hidden widget, or an invalid index, leaves focus alone.
    /// Like [`App::request_focus`], an explicit request can name a widget
    /// outside a trap. A successful request enables keyboard focus visibility.
    pub fn request_focus_stop(&mut self, id: WidgetId, index: usize) -> bool {
        !self.is_inert() && self.surface.tree.request_focus_stop(id, index)
    }

    /// Clears the keyboard focus at once, so the next key starts at the
    /// root.
    ///
    /// This is [`clear_focus`](crate::element::clear_focus) for code that
    /// holds the app, and behaves the same way, including inside an active
    /// focus trap.
    pub fn clear_focus(&mut self) {
        self.surface
            .tree
            .clear_focus(crate::element::GestureOrder::now());
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for App {
    fn drop(&mut self) {
        self.end_surfaces(crate::window::SurfaceState::Closed);
        self.set_surface_state(self.root_id, crate::window::SurfaceState::Closed);
    }
}

/// Keeps the wakes of one app's owner tree unreported while its frame runs
/// them itself, and reports them again when dropped, even when the frame
/// unwinds.
struct QuietWakes(Rc<Scope>);

impl QuietWakes {
    /// Silences the wakes of the tree `root` belongs to.
    fn enter(root: &Owner) -> QuietWakes {
        let scope = Rc::clone(&root.data().scope);
        scope.quiet.set(true);
        QuietWakes(scope)
    }
}

impl Drop for QuietWakes {
    fn drop(&mut self) {
        self.0.quiet.set(false);
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
