//! The surfaces of an app: opening, lending and closing them.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use web_time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use super::pictures::{Holders, Shown};
use super::{App, AppConfig, FrameStats};
use crate::damage::DamageAccumulator;
#[cfg(not(target_arch = "wasm32"))]
use crate::element::{AnyElement, placeholder};
use crate::element::{IntoElement, UpdateQueue, mount_app_root};
use crate::geometry::Color;
#[cfg(not(target_arch = "wasm32"))]
use crate::geometry::Corners;
use crate::input::{InputEvent, Modifiers};
#[cfg(feature = "devtools")]
use crate::paint::ExternalTable;
use crate::paint::{DisplayList, FrameKey};
use crate::reactive::Owner;
#[cfg(feature = "devtools")]
use crate::reactive::runtime::Scope;
use crate::tree::WidgetTree;
use crate::window::{self, PopupPlace, SharedBook, SurfaceId, WindowBook};

/// The number of the next source of frames in the process.
static NEXT_SOURCE: AtomicU64 = AtomicU64::new(1);

/// One tree of the app and everything that belongs to it alone.
pub(super) struct Surface {
    pub(super) id: SurfaceId,
    /// The widget tree the frame lays out and paints.
    pub(super) tree: WidgetTree,
    /// The updates that reactive effects have queued.
    pub(super) queue: UpdateQueue,
    /// The damage collected for the frame that is running.
    pub(super) damage: DamageAccumulator,
    /// The parts of the list that show what lies behind them blurred.
    pub(super) scopes: crate::filter::Scopes,
    /// The display list of the last frame that built one.
    pub(super) list: DisplayList,
    /// The last list's registrations if a remount replaced its tree.
    #[cfg(feature = "devtools")]
    pub(super) remounted_externals: Option<ExternalTable>,
    /// The key of the last frame that changed a pixel.
    pub(super) key: FrameKey,
    /// What finds the pixels that a scroll moves.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub(super) finder: crate::moves::Finder,
    /// The settings the frame uses.
    pub(super) config: AppConfig,
    /// The keyboard modifiers the last key event reported.
    pub(super) modifiers: Modifiers,
    /// The timings and counts of the last frame.
    pub(super) stats: FrameStats,
    /// The time of the last frame, or of the app's last return, before which
    /// no frame of the surface starts.
    pub(super) last_frame: Instant,
    /// The state the window reports, shared with every owner of the tree.
    pub(super) window: Rc<RefCell<WindowBook>>,
    /// Whether the next frame repaints the whole surface.
    pub(super) force_full: bool,
    /// The number of the flush since which the surface is known to wait for a
    /// frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) unseen_since: Option<usize>,
    /// The surface that takes no input while this one, a modal dialog, is
    /// there.
    pub(super) blocks: Option<SurfaceId>,
    /// Where a popup goes beside the surface that opened it.
    pub(super) place: Option<PopupPlace>,
    /// What the app draws around the content.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) frame: Option<Rc<dyn Fn(AnyElement) -> AnyElement>>,
    /// What the frame that shows created.
    #[cfg(not(target_arch = "wasm32"))]
    frame_owner: Option<Owner>,
    /// The round corners of the window in the last frame, if it had some.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) corners: Option<Corners>,
    /// The overlay of another surface that this one shows instead of a tree of
    /// its own.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) picture: Option<Shown>,
    /// Which of the surfaces that show its tree have the keyboard and the
    /// pointer.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) holders: Holders,
    /// Whether a frame handed the damage out, so that the next one starts anew.
    pub(super) damage_taken: bool,
    /// Whether a node painted since the last frame of the window.
    pub(super) painted: bool,
    /// Whether the surface closed while one was lent, so it goes when the
    /// loan ends.
    pub(super) closed: bool,
    /// The separate inspector whose effects the surface leaves for its own
    /// frame.
    #[cfg(feature = "devtools")]
    pub(super) inspector: std::rc::Weak<Scope>,
    /// The old build's signal values, still on offer to the parts of the
    /// new build that mount in the frames after a remount.
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(super) carrying: Option<crate::reactive::carry::Offered>,
    pub(super) resolved_clear: Color,
    pub(super) warned_clear: std::collections::HashSet<Color>,
    /// Whether a remount replaced the text fields since the window last
    /// asked, so the input method's composition belongs to none of them.
    pub(super) ime_reset: bool,
    /// The owner that the build closure, the signals it created and every
    /// node's owner live under.
    ///
    /// A child of the surface's owner. [`App::remount`] cleans it up and
    /// replaces it, which disposes everything the previous build created.
    pub(super) build_owner: Owner,
    /// The owner that the build owner and the window state live under. It is
    /// cleaned up when the surface goes.
    pub(super) owner: SurfaceOwner,
}

impl Surface {
    /// Notes whether a finger points now, which wakes only what follows it.
    pub(super) fn set_by_finger(&mut self, by_finger: bool) {
        use crate::reactive::prelude::*;
        let signal = self.window.borrow().by_finger.clone();
        if signal.read(|finger| *finger) != by_finger {
            signal.set(by_finger);
        }
    }

    /// Returns what [`App::surface_size`] does.
    pub(super) fn physical_size(&self) -> (u32, u32) {
        let AppConfig {
            viewport, scale, ..
        } = self.config;
        let [width, height] = [viewport.width, viewport.height].map(|side| (side * scale).round());
        (width.max(0.0) as u32, height.max(0.0) as u32)
    }

    /// Creates a surface whose tree is still empty, and installs it as what
    /// the code under `owner` belongs to.
    pub(super) fn new(
        id: SurfaceId,
        owner: SurfaceOwner,
        mut tree: WidgetTree,
        config: AppConfig,
        started: Instant,
        shared: &Rc<RefCell<SharedBook>>,
    ) -> Surface {
        tree.set_scale(config.scale);
        tree.set_style_window(config.viewport);
        let root = &owner.0;
        let window = window::new_book(root, id, config.scale, shared);
        let queue = UpdateQueue::default();
        let data = root.data();
        data.window_book.replace(Some(Rc::downgrade(&window)));
        data.update_queue.replace(Some(queue.downgrade()));
        data.scope.app_root.replace(Rc::downgrade(data));
        shared.borrow_mut().adopt(&window, queue.downgrade(), root);
        Surface {
            id,
            tree,
            queue,
            damage: DamageAccumulator::new(),
            scopes: Default::default(),
            list: DisplayList::new(),
            #[cfg(feature = "devtools")]
            remounted_externals: None,
            key: FrameKey {
                source: NEXT_SOURCE.fetch_add(1, Ordering::Relaxed),
                epoch: 0,
                frame: 0,
            },
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            finder: Default::default(),
            config,
            modifiers: Modifiers::default(),
            stats: FrameStats::default(),
            last_frame: started,
            window,
            force_full: true,
            #[cfg(not(target_arch = "wasm32"))]
            unseen_since: None,
            blocks: None,
            place: None,
            #[cfg(not(target_arch = "wasm32"))]
            frame: None,
            #[cfg(not(target_arch = "wasm32"))]
            frame_owner: None,
            #[cfg(not(target_arch = "wasm32"))]
            corners: None,
            #[cfg(not(target_arch = "wasm32"))]
            picture: None,
            #[cfg(not(target_arch = "wasm32"))]
            holders: Holders::default(),
            damage_taken: false,
            painted: false,
            closed: false,
            #[cfg(feature = "devtools")]
            inspector: std::rc::Weak::new(),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            carrying: None,
            resolved_clear: Color::TRANSPARENT,
            warned_clear: std::collections::HashSet::new(),
            ime_reset: false,
            build_owner: root.child(),
            owner,
        }
    }

    /// Mounts what `build` returns as the root of the empty tree.
    pub(super) fn mount<E: IntoElement>(&mut self, build: impl FnOnce() -> E) {
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        let _mounting = crate::reactive::carry::Mounting::enter(self.build_owner.data());
        mount_app_root(build, &mut self.tree, &self.queue, &self.build_owner);
    }

    /// Puts the frame around the content, or takes it away, as the surface has one
    /// or none.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn show_frame(&mut self) {
        self.queue.apply(&mut self.tree, false);
        if let Some(owner) = self.frame_owner.take() {
            self.tree.unframe();
            owner.cleanup();
        }
        if let Some(frame) = self.frame.clone()
            && let Some(content) = self.tree.lift_content()
        {
            let (place, owner) = (Rc::default(), self.owner.0.child());
            let build = || frame(placeholder(&place));
            mount_app_root(build, &mut self.tree, &self.queue, &owner);
            self.queue.apply(&mut self.tree, false);
            if self.tree.frame_content(content, place.get()) {
                self.frame_owner = Some(owner);
            } else {
                owner.cleanup();
            }
        }
        self.tree.finish_kept_moves();
        self.force_full = true;
    }

    /// Forgets the frame that shows, whose nodes are gone.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn drop_frame(&mut self) {
        if let Some(owner) = self.frame_owner.take() {
            owner.cleanup();
        }
    }

    /// Whether the owner that opened the surface is gone.
    pub(super) fn is_abandoned(&self) -> bool {
        self.owner.0.data().cleaned.get()
    }

    /// Whether the surface only waits to be dropped.
    pub(super) fn is_over(&self) -> bool {
        self.closed || self.is_abandoned()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.owner.0.data().scope.app_root.take();
    }
}

/// A surface as the app holds it, boxed so that a loan moves no more than a
/// pointer.
#[cfg(not(target_arch = "wasm32"))]
pub(super) type Held = Box<Surface>;
/// A surface as the app holds it. A web build lends none.
#[cfg(target_arch = "wasm32")]
pub(super) type Held = Surface;

/// The place of a surface that is not the root.
pub(super) struct Slot {
    /// The surface that lives here.
    pub(super) id: SurfaceId,
    /// That surface, or the one its loan took the place of.
    pub(super) surface: Held,
}

/// The surfaces of an app besides the one its methods act on, ordered by
/// their names.
///
/// A web build shows one surface, so it holds no others and does not carry
/// the code to make them.
#[cfg(not(target_arch = "wasm32"))]
pub(super) type Others = Vec<Slot>;
/// The surfaces of an app besides the one its methods act on, which a web
/// build never has.
#[cfg(target_arch = "wasm32")]
pub(super) type Others = [Slot; 0];

/// Requests cleanup when construction unwinds or the surface goes, even when
/// user code holds another handle to the owner.
pub(super) struct SurfaceOwner(pub(super) Owner);

impl Drop for SurfaceOwner {
    fn drop(&mut self) {
        let _wake = self.0.data().scope.wake.take();
        self.0.cleanup();
    }
}

/// A surface of an app, lent by [`App::surface_mut`].
///
/// While it lives, every method of [`App`] that concerns one tree or one
/// window acts on this surface instead of the root: a frame, an input event,
/// the viewport, the focus, the cursor, the window state and the
/// accessibility tree. The methods that concern the whole app, such as those
/// for timers, stylesheets and the clipboard, do the same as ever. Dropping
/// it gives the app its root surface back.
///
/// # Examples
///
/// ```
/// use smudge_core::app::{App, AppConfig, RepaintMode};
/// use smudge_core::geometry::{Color, Size};
/// use smudge_core::widget::panel;
/// use smudge_core::window::WindowAttributes;
///
/// let mut app = App::new(
///     AppConfig {
///         viewport: Size { width: 320.0, height: 240.0 },
///         scale: 1.0,
///         clear_color: Color::WHITE.into(),
///         repaint: RepaintMode::Damage,
///     },
///     panel,
/// );
/// let size = Size { width: 80.0, height: 40.0 };
/// let tools = app.open_surface(WindowAttributes::new().size(size), panel);
///
/// let mut surface = app.surface_mut(tools.id()).expect("it is open");
/// surface.set_viewport(size, 2.0);
/// assert_eq!(surface.surface_size(), (160, 80));
/// drop(surface);
/// assert_eq!(app.surface_size(), (320, 240));
/// ```
pub struct SurfaceMut<'a> {
    app: &'a mut App,
    /// The name of the slot the surface came from, when the loan moved it.
    from: Option<SurfaceId>,
}

impl SurfaceMut<'_> {
    /// Returns the name of the surface.
    pub fn id(&self) -> SurfaceId {
        self.app.surface.id
    }
}

impl Deref for SurfaceMut<'_> {
    type Target = App;

    fn deref(&self) -> &App {
        self.app
    }
}

impl DerefMut for SurfaceMut<'_> {
    fn deref_mut(&mut self) -> &mut App {
        self.app
    }
}

impl Drop for SurfaceMut<'_> {
    fn drop(&mut self) {
        if let Some(from) = self.from {
            self.app.swap(from);
            #[cfg(not(target_arch = "wasm32"))]
            self.app.drop_closed();
        }
    }
}

impl App {
    /// Returns the names of the app's surfaces. The root is always among
    /// them, also while it has no window. While the app locks the session, the
    /// surfaces that cover the monitors are among them too.
    pub fn surfaces(&self) -> impl Iterator<Item = SurfaceId> + '_ {
        std::iter::once(&self.surface)
            .chain(self.others.iter().map(|slot| &slot.surface))
            .filter(|surface| surface.id == self.root_id || !surface.is_over())
            .map(|surface| surface.id)
    }

    /// Returns the tree of each surface with the title of its window. A popup
    /// that shows a part of another surface has no tree of its own.
    pub(crate) fn shown_trees(&self) -> impl Iterator<Item = (SurfaceId, String, &WidgetTree)> {
        std::iter::once(&self.surface)
            .chain(self.others.iter().map(|slot| &slot.surface))
            .filter(|surface| surface.id == self.root_id || !surface.is_over())
            .map(|surface| {
                let title = surface.window.borrow().shown_title();
                (surface.id, title, &surface.tree)
            })
    }

    /// Lends a surface, on which the methods of the app act until it is
    /// dropped, or returns `None` when the app has no such surface or it has
    /// closed.
    pub fn surface_mut(&mut self, surface: SurfaceId) -> Option<SurfaceMut<'_>> {
        if surface == self.surface.id {
            return Some(SurfaceMut {
                app: self,
                from: None,
            });
        }
        let slot = &self.others[self.place(surface)?];
        if surface != self.root_id && slot.surface.is_over() {
            return None;
        }
        let from = slot.id;
        self.swap(from);
        Some(SurfaceMut {
            app: self,
            from: Some(from),
        })
    }

    /// Returns where among the others `surface` is now.
    pub(super) fn place(&self, surface: SurfaceId) -> Option<usize> {
        let holds = |slot: &Slot| slot.surface.id == surface;
        self.slot(surface)
            .ok()
            .filter(|at| holds(&self.others[*at]))
            .or_else(|| self.others.iter().position(holds))
    }

    /// Returns where the slot of `surface` is, or where it belongs.
    pub(super) fn slot(&self, surface: SurfaceId) -> Result<usize, usize> {
        let order = surface.order();
        self.others
            .binary_search_by_key(&order, |slot| slot.id.order())
    }

    /// Makes the surface in the slot `from` the one the methods act on, and
    /// leaves that one in its place. No slot goes during a loan.
    fn swap(&mut self, from: SurfaceId) {
        if let Ok(at) = self.slot(from) {
            std::mem::swap(&mut self.surface, &mut self.others[at].surface);
        }
    }

    /// Returns the surface whose tree this one shows, which is itself.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn window(&self) -> &Surface {
        &self.surface
    }

    /// Returns `area`, since the surface shows its own tree.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn typed_area(&self, area: crate::geometry::Rect) -> Option<crate::geometry::Rect> {
        Some(area)
    }

    /// Returns whether a modal dialog that this surface opened is still there,
    /// so the surface takes no input.
    pub fn is_inert(&self) -> bool {
        self.is_blocked(self.window().id)
    }

    /// Returns whether a modal dialog that `surface` opened is still there.
    pub(super) fn is_blocked(&self, surface: SurfaceId) -> bool {
        self.any_surface(|other| other.blocks == Some(surface) && !other.is_over())
    }

    /// Returns whether the surface takes `event`.
    ///
    /// While a modal dialog blocks it, as [`App::is_inert`] tells, it takes
    /// only what ends something, such as a pointer that leaves, and what
    /// concerns its window. [`App::handle_event`] ignores the rest. A
    /// windowing layer that acts on an event itself asks this first.
    pub fn takes(&self, event: &InputEvent) -> bool {
        event.reaches_inert() || !self.is_inert()
    }

    /// Runs `act` on every surface.
    pub(super) fn each_surface(&mut self, mut act: impl FnMut(&mut Surface)) {
        act(&mut self.surface);
        for other in &mut self.others {
            act(&mut other.surface);
        }
    }

    /// Returns whether `test` holds for any surface.
    pub(super) fn any_surface(&self, test: impl Fn(&Surface) -> bool) -> bool {
        test(&self.surface) || self.others.iter().any(|slot| test(&slot.surface))
    }
}
