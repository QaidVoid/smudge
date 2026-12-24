//! The contract that lets another crate provide the window.

use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use smudge_core::app::{App, FrameOutput};
use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;
use smudge_core::style::Edges;
use smudge_core::text::TextScale;
use smudge_core::window::{BackProgress, Capability, SurfaceError};

use super::{Backend, BackendEvent, PlatformEvent, SurfaceInfo, SurfaceRequest, Waker};
use crate::driver::{Driver, Setup, require_ordinary, usable};
use crate::error::PlatformError;

/// What the backend tells the driver of an [`ExternalWindow`].
///
/// A size is in physical pixels and can be empty, and a scale is the number
/// of physical pixels per logical pixel. A size or a scale that the app cannot
/// lay out for counts as an empty size, on which no frame shows. That is a
/// scale that is not positive and finite, or a size so large that the
/// app's logical pixels no longer tell its last pixel.
#[non_exhaustive]
pub enum ExternalEvent {
    /// The window system opened a surface, the first one or the one after a
    /// [`ExternalEvent::SurfaceLost`]. Its first frame repaints all of it.
    SurfaceCreated {
        /// The extent.
        size: (u32, u32),
        /// The scale.
        scale: f32,
    },
    /// The surface is about to go away. The driver has let go of it when the
    /// call returns, and keeps the app, which counts as stopped until the next
    /// surface. It changes nothing without a surface.
    SurfaceLost,
    /// The surface has a new extent or scale. It changes nothing without a
    /// surface, whose creation tells both.
    Configured {
        /// The extent.
        size: (u32, u32),
        /// The scale.
        scale: f32,
    },
    /// The surface takes a frame now. The driver draws and presents it
    /// before the call returns.
    Redraw {
        /// When the display refreshed. Animations move by this time, so they
        /// are even although the call comes a little later each time. A
        /// backend that is not told passes the current time.
        refreshed: Instant,
    },
    /// Whether the app is paused, because something else has the person's
    /// attention while the surface stays. It can come without a surface too,
    /// and holds until the next one.
    ///
    /// A paused app draws what changes. Its tick and its animations stand
    /// still and ask for no frame.
    Paused(bool),
    /// How long a finger rests before it is a long press, which the person can
    /// choose on some systems.
    LongPressTime(Duration),
    /// What the system covers of the window changed. Lengths are logical
    /// pixels. It can come without a surface too, best before the first one, and
    /// holds until the next one.
    ///
    /// While the keyboard moves this comes for each frame, before its
    /// [`ExternalEvent::Redraw`].
    Insets {
        /// What the system's bars and the display's cutout cover at each edge.
        safe_area: Edges<f32>,
        /// How far the on-screen keyboard reaches above the bottom of that.
        keyboard: f32,
    },
    /// The person wants text at another size. It can come without a surface
    /// too, best before the first one, and holds until the next one.
    TextScale(TextScale),
    /// The gesture that leads to the back action moved, or ended without it
    /// when there is no progress anymore.
    BackProgress(Option<BackProgress>),
    /// The person asked to go back, with a gesture or without one.
    Back,
    /// The input of one event of the window system, in order. It can be
    /// empty, for an event that concerns input but carries none.
    /// [`DriverHandle::spare_inputs`] returns a buffer to fill.
    Input(Vec<InputEvent>),
    /// The user or the window system closed the window.
    Closed,
}

/// What became of a frame that an [`ExternalPresenter`] was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The surface shows the frame, or will without another call.
    Shown,
    /// The surface showed the same picture already, so nothing was done.
    Unchanged,
    /// The surface could not take a frame for the moment and shows older
    /// content. The driver asks for another redraw after a short wait, whose
    /// frame repaints everything. It waits longer after each miss, up to about
    /// a second. An app that draws frames on its own, through a tick or an
    /// animation, goes on with them, so its wait stays one refresh of a common
    /// display.
    Missed,
    /// The surface is gone. The driver lets go of it as after an
    /// [`ExternalEvent::SurfaceLost`] and waits for the next one.
    SurfaceLost,
}

/// A window that another crate provides.
///
/// The driver calls it on the app's thread, and the app's callbacks hold on to
/// it for as long as they live.
pub trait ExternalWindow {
    /// Carries out `request`, and returns whether the window system took it.
    ///
    /// A request the window has no use for returns `false`. Closing the window
    /// is never requested, because [`DriverHandle::closing`] tells it. The
    /// app hears that a link cannot be opened when its request is dropped
    /// without an answer.
    fn request(&self, request: SurfaceRequest<'_>) -> bool;

    /// Tells that the app has handled an [`ExternalEvent::Input`], before
    /// anything else of the app runs. A window that lends its app something for
    /// that input, such as the text of a paste, takes it back here.
    fn input_done(&self) {}

    /// Returns whether text can be composed here, which the app reads with
    /// [`supports`](smudge_core::window::supports) and
    /// [`Capability::InputMethod`](smudge_core::window::Capability::InputMethod).
    /// The driver asks once when the app starts. The default is that it cannot.
    fn has_input_method(&self) -> bool {
        false
    }

    /// Reports what the first build of the root may read already, such as the
    /// color scheme that [`App::set_system_color_scheme`] takes. The driver
    /// calls this once while [`DriverHandle::open`] creates the app. The default
    /// reports nothing.
    fn prepare(&self, app: &mut App) {
        let _ = app;
    }

    /// Returns how many times a second the display refreshes at the moment, so
    /// that the frames of an app that
    /// [limits them](smudge_core::window::limit_frame_rate) come evenly. The
    /// default is that nobody knows.
    fn refresh_rate(&self) -> Option<f32> {
        None
    }

    /// Asks for one [`ExternalEvent::Redraw`] at the next refresh of the
    /// display.
    ///
    /// This can come at any time on the app's thread, also while no method of
    /// the handle runs, because every write of a signal that the app shows
    /// asks at once. Then no call is left whose return the backend could act
    /// on, so the window has to end the sleep of an idle loop by itself.
    ///
    /// The app can also ask while it handles an event and while it draws, and
    /// the redraw that is running does not answer a wish that arrives during
    /// it. Several wishes before the redraw ask for one, and a window without
    /// a surface ignores them.
    ///
    /// A display can only call back in time for the next refresh when it is
    /// asked early. A backend whose last frames each asked for another does
    /// best to ask before it hands over the redraw, and to take that back when
    /// this was not called.
    fn request_redraw(&self);

    /// Creates what presents frames to the surface the backend just
    /// announced, which has `size` physical pixels.
    ///
    /// The driver drops the presenter before [`ExternalEvent::SurfaceLost`]
    /// returns.
    ///
    /// # Errors
    ///
    /// Returns the error that rules out frames on this window. An error here
    /// ends the app. A surface that went away meanwhile is no such error. Its
    /// presenter says so at the first frame, with [`Outcome::SurfaceLost`].
    fn presenter(&self, size: (u32, u32)) -> Result<Box<dyn ExternalPresenter>, PlatformError>;

    /// Returns the clipboard for the app, which asks once when it starts. The
    /// default is one in memory.
    fn clipboard(&self) -> Box<dyn Clipboard> {
        Box::new(MemoryClipboard::default())
    }
}

/// Shows the frames of an app on the surface of an [`ExternalWindow`].
pub trait ExternalPresenter {
    /// Shows `frame`, with `overlay` over it when there is one, and returns
    /// what became of it.
    ///
    /// The overlay is the frame of the devtools, which has a transparent clear
    /// color and never changes what `frame` holds. The surface shows both
    /// already when neither has damage and the frame before had an overlay
    /// too, or none either.
    ///
    /// A frame whose damage is the whole surface can hold the same picture as
    /// the last one. It follows a miss, or the app counts its frames, so it
    /// has to be shown again.
    fn present(&mut self, frame: &FrameOutput<'_>, overlay: Option<&FrameOutput<'_>>) -> Outcome;

    /// Returns whether [`ExternalPresenter::present`] reads which areas of a
    /// frame changed, which is the default.
    ///
    /// One that draws every changed frame as a whole returns `false`. The
    /// damage of its frames is the whole surface or empty then, which saves
    /// the app the work of finding the areas. While the devtools show, the
    /// frames name their areas all the same, because the overlay marks them.
    fn reads_areas(&self) -> bool {
        true
    }

    /// Takes the surface's new extent of `size` physical pixels, neither of
    /// which is zero. The next frame repaints all of it.
    ///
    /// The app is laid out for the new extent whether or not the surface could
    /// take it, so there is no error to return. A surface that is gone or
    /// refuses the extent shows up in the [`Outcome`] of that frame. A backend
    /// that cannot go on at all sends [`ExternalEvent::Closed`] after the call,
    /// which ends the app.
    fn resize(&mut self, size: (u32, u32));
}

/// The run loop of one app on an [`ExternalWindow`].
pub struct DriverHandle {
    driver: Driver,
    /// What other threads posted since the last turn.
    posted: Receiver<PlatformEvent>,
}

impl DriverHandle {
    /// Creates the app of `setup` on `window`, which has no surface yet.
    ///
    /// Until the first [`ExternalEvent::SurfaceCreated`] the app has the size
    /// its options ask for and draws nothing.
    ///
    /// `wake` ends the backend's sleep, after which it calls
    /// [`DriverHandle::turn`]. It is called from any thread, also while the
    /// backend is awake, and then its next sleep has to end at once.
    ///
    /// # Errors
    ///
    /// Returns the error that kept the app from starting.
    pub fn open(
        setup: Setup,
        window: Rc<dyn ExternalWindow>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<DriverHandle, PlatformError> {
        require_ordinary(&setup.options.window, false)?;
        let (post, posted) = channel();
        let waker = Waker::new(move |event| {
            if post.send(event).is_ok() {
                wake();
            }
        });
        let driver = Driver::open(setup, Backend::External(window), waker, Vec::new(), None)?;
        Ok(DriverHandle { driver, posted })
    }

    /// Handles one event of the window system.
    pub fn event(&mut self, event: ExternalEvent) {
        let root = self.driver.root();
        let shown = self.driver.pane(root).is_some_and(|pane| pane.is_shown());
        let event = match event {
            ExternalEvent::SurfaceCreated { size, scale } => {
                let (size, scale) = usable(size, scale);
                BackendEvent::SurfaceCreated(SurfaceInfo::new(size, scale))
            }
            ExternalEvent::SurfaceLost if shown => BackendEvent::SurfaceLost,
            ExternalEvent::Configured { size, scale } if shown => {
                let (size, scale) = usable(size, scale);
                BackendEvent::Configured {
                    size,
                    scale,
                    maximized: false,
                }
            }
            ExternalEvent::SurfaceLost | ExternalEvent::Configured { .. } => return,
            ExternalEvent::Redraw { refreshed } => BackendEvent::Redraw(Some(refreshed)),
            ExternalEvent::Paused(paused) => BackendEvent::Paused(paused),
            ExternalEvent::LongPressTime(time) => BackendEvent::LongPressTime(time),
            ExternalEvent::Insets {
                safe_area,
                keyboard,
            } => BackendEvent::Insets {
                safe_area,
                keyboard,
            },
            ExternalEvent::TextScale(scale) => BackendEvent::TextScale(scale),
            ExternalEvent::BackProgress(progress) => BackendEvent::BackProgress(progress),
            ExternalEvent::Back => BackendEvent::Back,
            ExternalEvent::Input(inputs) => BackendEvent::Input(inputs),
            ExternalEvent::Closed => BackendEvent::Closed,
        };
        self.driver.event(root, event);
        self.refuse_windows();
    }

    /// Returns the emptied buffer of the last [`ExternalEvent::Input`], so the
    /// next one needs no memory of its own.
    pub fn spare_inputs(&mut self) -> Vec<InputEvent> {
        let root = self.driver.root();
        self.driver
            .pane(root)
            .map(|pane| std::mem::take(&mut pane.spare_inputs))
            .unwrap_or_default()
    }

    /// Runs what is due between two frames, and returns when to turn again
    /// if nothing happens before, or `None` to wait for the next event.
    ///
    /// Without a surface this delivers the messages of other threads, runs the
    /// effects that react to them and closes an app that asks for it, while
    /// the app's timers wait. Those that came due run once there is a surface
    /// again, before its first frame.
    ///
    /// The instant can lie in the past. The next turn is due at once then,
    /// unless the window owes a [`ExternalEvent::Redraw`], which brings it.
    pub fn turn(&mut self) -> Option<Instant> {
        while !self.driver.closing()
            && let Ok(event) = self.posted.try_recv()
        {
            self.driver.service(event);
        }
        if self.driver.closing() {
            return None;
        }
        let until = self.driver.turn();
        self.refuse_windows();
        until
    }

    /// Fails the windows the app asked for, since the backend has only one.
    fn refuse_windows(&mut self) {
        let missing = SurfaceError::Unsupported(Capability::SeveralWindows);
        while let Some(wanted) = self.driver.take_wanted() {
            self.driver.refused(wanted.surface, missing, &missing);
        }
    }

    /// Lends the app to a backend that reads or edits it between two calls of
    /// the handle, as the adapter of an input method does.
    ///
    /// The driver runs the app, so a backend leaves these to the other methods:
    /// it runs no frame, no timer and no waiting work, takes no change of a
    /// window, no window command and no request to reset the input method,
    /// sets neither the viewport nor the state of the window, and hands over
    /// no event. [`DriverHandle::event`] takes events and asks for the frame
    /// that shows what they change. After any other change the backend draws a
    /// frame when [`App::needs_frame`] says so.
    pub fn app(&mut self) -> &mut App {
        &mut self.driver.app
    }

    /// Returns whether a press at `position`, in logical pixels, is for the
    /// devtools above the app. A build without them has nothing above it.
    ///
    /// A backend that lets a view of the system take a press in the place of a
    /// widget asks this before [`App::widget_under`].
    pub fn is_covered(&mut self, position: Point) -> bool {
        #[cfg(feature = "_devtools")]
        {
            let root = self.driver.root();
            let pane = self.driver.pane(root);
            pane.is_some_and(|pane| pane.devtools.covers(position))
        }
        #[cfg(not(feature = "_devtools"))]
        {
            _ = position;
            false
        }
    }

    /// Returns what changed in the accessibility tree since the last call, or
    /// `None` when nothing did. The first call returns the whole tree, and so
    /// does one that wants it `anew`, for a reader that has seen nothing.
    ///
    /// The tree follows the frames, and there is none before the first one. The
    /// backend asks after each of its calls while a reader is on. Once it stops
    /// asking, the app does no work for a reader anymore.
    #[cfg(feature = "a11y")]
    pub fn accessibility(&mut self, anew: bool) -> Option<accesskit::TreeUpdate> {
        let root = self.driver.root();
        self.driver.take_a11y_update(root, anew)
    }

    /// Leaves out of the tree what the views around it cut off, and cuts the
    /// bounds of what shows in part.
    ///
    /// This is for a system whose readers take everything in the tree for
    /// something on the screen, and scroll to get to the rest. Call it before
    /// [`DriverHandle::accessibility`], or ask for the tree anew after it.
    #[cfg(feature = "a11y")]
    pub fn leave_out_hidden(&mut self) {
        let root = self.driver.root();
        self.driver.leave_out_hidden(root);
    }

    /// Returns the widget whose text has the link `id`, or `None` when `id` is
    /// no link inside a text. Such a link is a node of the tree without a
    /// widget of its own.
    #[cfg(feature = "a11y")]
    pub fn accessibility_link(
        &mut self,
        id: accesskit::NodeId,
    ) -> Option<smudge_core::tree::WidgetId> {
        let root = self.driver.root();
        self.driver.a11y_link(root, id)
    }

    /// Carries out what a reader asks for, and returns whether the app did it.
    /// A view that is at its end already does not scroll, for example.
    ///
    /// It does nothing before [`DriverHandle::accessibility`] returned a tree.
    #[cfg(feature = "a11y")]
    pub fn accessibility_action(&mut self, request: accesskit::ActionRequest) -> bool {
        let root = self.driver.root();
        let done = self.driver.a11y_action(root, request);
        self.refuse_windows();
        done
    }

    /// Returns whether something in the app takes the system's back action: an
    /// open popup or dialog, or a handler. The answer can change with every call
    /// of the handle.
    pub fn takes_back(&self) -> bool {
        self.driver.takes_back()
    }

    /// Returns whether the run is over, because the window or the app closed
    /// it or because an error stopped it.
    pub fn closing(&self) -> bool {
        self.driver.closing()
    }

    /// Ends the run. The app is dropped when this returns, so its cleanup has
    /// run.
    ///
    /// # Errors
    ///
    /// Returns the error that stopped the run, if one did.
    pub fn finish(self) -> Result<(), PlatformError> {
        self.driver.finish()
    }
}
