//! Commands an application sends to its window, and the window state it
//! reads.
//!
//! An application that draws its own title bar asks the window system to move,
//! resize, maximize or close the window: [`start_move`] and
//! [`start_resize`] from the pointer-down handler of the area that starts the
//! gesture, [`toggle_maximize`] from a maximize button, [`close`] from a
//! close button. The commands queue on the application the running code
//! belongs to, and the windowing layer takes them with
//! [`App::take_window_commands`](crate::App::take_window_commands) and applies
//! them to the window. A headless application has no windowing layer, so the
//! queue keeps the commands for a test to inspect.
//!
//! An app can show several windows. [`open`] opens one from anywhere in the
//! app and [`WindowAttributes`] say how. Each window is a surface, named by a
//! [`SurfaceId`], and everything here reads and commands the surface the
//! running code belongs to.
//!
//! The windowing layer applies the commands after the input event whose
//! handler queued them, while that event is still being handled. An
//! interactive move or resize is only honored while the press that started it
//! is being reported, which is why a command belongs in the pointer-down
//! handler of the area that starts it, not in its release handler.
//!
//! [`size`], [`position`] and [`maximized`] read the window geometry. A
//! binding that reads one of them reruns when its value changes through
//! [`App::set_window_state`](crate::App::set_window_state). [`focused`]
//! reports whether the window holds the operating system's input focus, and
//! reruns its readers when the windowing layer reports a
//! [`WindowFocus`](crate::input::InputEvent::WindowFocus) event. [`scale`] is
//! a reactive read of the physical pixels per logical pixel. [`activity`]
//! tells whether the app is in front, paused or off the screen.
//!
//! [`outputs`] lists the monitors, [`output`] is the one the window is on, and
//! [`set_output`] and [`WindowAttributes::output`] choose one.
//!
//! On a phone the app draws under the system's bars and the on-screen
//! keyboard. [`safe_area`] and [`keyboard_inset`] tell how much they cover, and
//! [`Element::safe_area_padding`](crate::element::Element::safe_area_padding)
//! keeps content clear of them. [`on_back`] takes the system's back action, and
//! [`back_progress`] follows the gesture that leads to it.
//!
//! [`open_url`] opens a link in another app, [`inhibit_idle`] keeps the screen
//! on, [`limit_frame_rate`] lets a page draw fewer frames, and [`haptic`] lets a
//! finger feel what happened.
//!
//! [`Cursor`] chooses the pointer's look over a node, set with the
//! [`cursor`](crate::element::Element::cursor) builder. The cursor shows
//! wherever the pointer is over the node, and setting one does not change
//! which node a press or hover lands on.
//!
//! Code that runs with no live application above it, such as an owner whose
//! application was dropped, queues nothing: the commands do nothing there,
//! [`size`] reads as zero, [`position`] reads `None`, [`maximized`] reads
//! `false`, [`focused`] reads `true`, [`activity`] reads `Active`,
//! [`scale`] reads `1.0`, the insets read as zero and [`back_progress`] reads
//! `None`.
//!
//! On the web the windowing layer reports the canvas size with no desktop
//! position. The canvas cannot be maximized, and the window commands have
//! no effect.
//!
//! # Examples
//!
//! A title bar area that moves the window while it is pressed, and a binding
//! that shows a restore hint while the window is maximized:
//!
//! ```
//! use smudge_core::geometry::Color;
//! use smudge_core::style::px;
//! use smudge_core::widget::panel;
//! use smudge_core::window;
//!
//! let header = panel()
//!     .width(px(320.0))
//!     .height(px(36.0))
//!     .background(Color::rgb(24, 26, 32))
//!     .on_pointer_down(|_| window::start_move())
//!     .child(panel().height(px(8.0)).hidden(|| window::maximized()));
//! ```

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

pub use self::requests::{
    FrameRateLimit, Haptic, IdleInhibitor, OpenUrlError, UrlRequest, haptic, inhibit_idle,
    limit_frame_rate, open_url,
};
use crate::element::{AnyElement, IntoElement, UpdateQueue, WeakUpdateQueue};
use crate::geometry::{Color, Corners, Point, Rect, Size};
use crate::image::Image;
use crate::reactive::{DeferredWakes, Owner, RwSignal, prelude::*, runtime};
use crate::style::{Edges, WritingDirection};
use crate::stylesheet::Stylesheet;
use crate::text::TextScale;
use crate::theme::{ColorScheme, ColorToken, ColorValue};
use crate::tree::WidgetTree;

mod attributes;
mod layer;
pub(crate) mod locale;
mod outputs;
mod popup;
mod shape;
mod shared;

pub use attributes::{
    Capability, FitContent, SurfaceError, SurfaceRole, SurfaceState, ToplevelKind, WindowAttributes,
};
pub use layer::{ExclusiveZone, KeyboardInteractivity, LayerAttributes, ShellLayer, update_layer};
pub use locale::{Locale, language, locale};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use outputs::output_size;
pub use outputs::{Output, OutputId, output, outputs, set_output};
pub(crate) use outputs::{refresh_rate, report_output, report_outputs};
pub use popup::{PopupAlign, PopupPlace, PopupSide};
#[doc(hidden)]
pub use shape::WindowShape;
pub(crate) use shared::SharedBook;
pub use shared::{WindowChange, WindowHandle, open};

/// Names a surface: one tree of an app, with what it is drawn on.
///
/// The name stays the same for the life of the surface, also while the window
/// system has taken its window away. No other surface has the same name, in
/// this app or another. Only an app hands names out:
///
/// ```compile_fail
/// let made_up = smudge_core::window::SurfaceId(1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceId(u64);

impl SurfaceId {
    /// Returns a name nothing has yet.
    pub(crate) fn next() -> SurfaceId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        SurfaceId(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// Returns a number that is greater for every later name.
    pub(crate) fn order(self) -> u64 {
        self.0
    }
}

pub(crate) mod requests;

/// The edge or corner of a window that an interactive resize pulls.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    /// The top edge.
    North,
    /// The bottom edge.
    South,
    /// The right edge.
    East,
    /// The left edge.
    West,
    /// The top right corner.
    NorthEast,
    /// The top left corner.
    NorthWest,
    /// The bottom right corner.
    SouthEast,
    /// The bottom left corner.
    SouthWest,
}

/// The parts of a window behind which the window system blurs what is there.
///
/// A corner that is rounder than half of the shorter side counts as that half, as it
/// does where a background is drawn.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum BlurRegion {
    /// The whole window at every size it gets, with these round corners. The shadow
    /// around a popup is no part of it.
    Window(Corners),
    /// These parts in the logical pixels of the window, each with its round corners.
    /// What of them lies outside of the window counts for nothing.
    Parts(Vec<(Rect, Corners)>),
}

/// One request to change the window, as
/// [`App::take_window_commands`](crate::App::take_window_commands) hands it
/// to the windowing layer.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum WindowCommand {
    /// Start an interactive move, as if the user grabbed the window's title
    /// bar with the press that is being handled.
    Move,
    /// Start an interactive resize from an edge or corner, as if the user
    /// grabbed that edge with the press that is being handled.
    Resize(ResizeEdge),
    /// Restore the window if it is maximized, or maximize it if it is not.
    ToggleMaximize,
    /// Take the window off the screen until the user brings it back.
    Minimize,
    /// Show the window, or take it off the screen without closing it.
    SetVisible(bool),
    /// Take clicks only in these parts of the window, in its logical pixels, or in
    /// all of it.
    SetInputRegion(Option<Vec<Rect>>),
    /// Blur what is behind these parts of the window, or behind none.
    SetBackgroundBlur(Option<BlurRegion>),
    /// Give the content of the window this size in logical pixels.
    SetSize(Size),
    /// Let the user make the content no smaller than this, or as small as they
    /// like.
    SetMinSize(Option<Size>),
    /// Let the user make the content no larger than this, or as large as they
    /// like.
    SetMaxSize(Option<Size>),
    /// Let the window cover a whole screen, or no longer.
    SetFullscreen(bool),
    /// Let the user resize the window, or not.
    SetResizable(bool),
    /// Move the top left corner of the window to this point of the desktop, in
    /// logical pixels.
    SetPosition(Point),
    /// Keep the window above or below the others, or neither.
    SetLevel(WindowLevel),
    /// List the window in the taskbar and the pager, or not.
    SetTaskbar(bool),
    /// Point the user to the window while they use another one.
    RequestAttention,
    /// Show the menu of the window system for the window, with its top left
    /// at this point in the window's logical pixels.
    ShowMenu(Point),
    /// Close the window, as a close button does. Closing the first window
    /// ends the run unless the run is set up to go on.
    Close,
    /// Give the window the input focus.
    Focus,
    /// Move the window to the middle of a monitor, or let it cover that one if
    /// it covers its screen.
    MoveTo(OutputId),
    /// Let the surface of a desktop shell sit on its monitor like this.
    SetLayer(LayerAttributes),
    /// End the run, whichever windows are open.
    Quit,
}

/// Where a window is in the stack of windows, whichever of them the user works in.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum WindowLevel {
    /// Among the others.
    #[default]
    Normal,
    /// Above them, as a small player stays that is watched during other work.
    AlwaysOnTop,
    /// Below them.
    AlwaysOnBottom,
}

/// The window state the windowing layer reports to the application.
///
/// More fields may follow, so a state is built from the default and the
/// `with_` methods rather than as a struct literal:
///
/// ```
/// use smudge_core::window::WindowState;
///
/// let state = WindowState::default().with_maximized(true);
/// assert!(state.maximized);
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct WindowState {
    /// The unmaximized content size in logical pixels.
    pub size: Size,
    /// The window's top-left corner in logical desktop pixels, if known.
    pub position: Option<Point>,
    /// Whether the window is maximized.
    pub maximized: bool,
    /// Whether the window covers a whole screen.
    pub fullscreen: bool,
    /// The edges that touch another window or the edge of the screen.
    pub tiled: TiledEdges,
    /// Whether the user can resize the window, which is the default.
    pub resizable: bool,
    /// Whether the window system shows the window as the active one, which it can do
    /// while the window has no input focus.
    pub active: bool,
}

impl Default for WindowState {
    fn default() -> WindowState {
        WindowState {
            size: Size::default(),
            position: None,
            maximized: false,
            fullscreen: false,
            tiled: TiledEdges::default(),
            resizable: true,
            active: false,
        }
    }
}

/// The edges of a window that a tiling window system has placed against
/// another window or against the edge of the screen.
///
/// Such an edge has nothing beside it to cast a shadow on, and dragging it
/// would not resize the window alone.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TiledEdges {
    /// The top edge.
    pub top: bool,
    /// The right edge.
    pub right: bool,
    /// The bottom edge.
    pub bottom: bool,
    /// The left edge.
    pub left: bool,
}

impl WindowState {
    /// Returns this state with its unmaximized content size set to `size`.
    pub fn with_size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// Returns this state with its desktop position set to `position`.
    pub fn with_position(mut self, position: Option<Point>) -> Self {
        self.position = position;
        self
    }

    /// Returns this state with its maximized flag set to `maximized`.
    pub fn with_maximized(mut self, maximized: bool) -> WindowState {
        self.maximized = maximized;
        self
    }

    /// Returns this state with its fullscreen flag set to `fullscreen`.
    pub fn with_fullscreen(mut self, fullscreen: bool) -> WindowState {
        self.fullscreen = fullscreen;
        self
    }

    /// Returns this state with its tiled edges set to `tiled`.
    pub fn with_tiled(mut self, tiled: TiledEdges) -> WindowState {
        self.tiled = tiled;
        self
    }

    /// Returns this state with the window shown as the active one or not.
    pub fn with_active(mut self, active: bool) -> WindowState {
        self.active = active;
        self
    }

    /// Returns this state with resizing by the user allowed or not.
    pub fn with_resizable(mut self, resizable: bool) -> WindowState {
        self.resizable = resizable;
        self
    }
}

/// Where an app stands in front of the person, as [`activity`] returns it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Activity {
    /// The app is on the screen and in use.
    #[default]
    Active,
    /// Something else has the person's attention, for example a dialog of the
    /// system. The app can still be visible, so what changes is drawn, while
    /// its animations and its tick stand still.
    Paused,
    /// The app is off the screen and draws nothing. Messages from other
    /// threads arrive and effects run, while its timers wait for the return.
    /// The system can end the process at any time.
    Stopped,
}

/// The edge of the screen a back gesture started from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BackEdge {
    /// The left edge.
    Left,
    /// The right edge.
    Right,
}

/// How far the person has pulled a back gesture, as [`back_progress`] returns
/// it.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct BackProgress {
    /// How far the gesture is, from 0.0 at its start to 1.0 where the finger
    /// cannot pull it any further.
    pub progress: f32,
    /// The edge the gesture started from, or `None` when something other than a
    /// gesture leads the way, such as a button.
    pub edge: Option<BackEdge>,
}

impl BackProgress {
    /// Creates the state of a gesture that is `progress` far, which is held
    /// between 0.0 and 1.0, and started from `edge`.
    pub fn new(progress: f32, edge: Option<BackEdge>) -> Self {
        Self {
            progress: if progress > 0.0 {
                progress.min(1.0)
            } else {
                0.0
            },
            edge,
        }
    }
}

/// The look of the pointer over a node.
///
/// The windowing layer shows the cursor of the deepest enabled node under the
/// pointer that sets one, and the platform default when none does. The resize
/// variants name the direction the resize would pull, so an edge handle
/// shows the same look the window system uses when it resizes that edge.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cursor {
    /// The platform default, usually an arrow.
    #[default]
    Default,
    /// A clickable target, usually a pointing hand.
    Pointer,
    /// A place where text can be selected or a caret put, usually an I
    /// beam.
    Text,
    /// A window edge or corner that resizes in that direction.
    Resize(ResizeEdge),
    /// A divider between two columns, which a drag moves left and right.
    ColumnResize,
    /// A divider between two rows, which a drag moves up and down.
    RowResize,
    /// No cursor at all, while the pointer is over the node.
    Hidden,
}

/// Queues a command to start an interactive move of the window.
///
/// Call it while the press that moves the window is held, from its
/// pointer-down handler or once the pointer moved, because the window system
/// takes that press over. With no application above the running code the call
/// does nothing.
pub fn start_move() {
    queue(WindowCommand::Move);
}

/// Queues a command to start an interactive resize of the window from
/// `edge`.
///
/// Call it from the pointer-down handler of the handle that starts the
/// resize, because the window system honors the request only while the press
/// that started it is being handled. With no application above the running
/// code the call does nothing.
pub fn start_resize(edge: ResizeEdge) {
    queue(WindowCommand::Resize(edge));
}

/// Queues a command to maximize the window, or to restore it when it is
/// already maximized.
///
/// A window system without [`Capability::Maximize`] ignores it. With no
/// application above the running code the call does nothing.
pub fn toggle_maximize() {
    queue(WindowCommand::ToggleMaximize);
}

/// Queues a command to minimize the window.
///
/// The window system may ignore it, and no window system tells an app whether
/// its window is minimized. Where [`supports`] denies
/// [`Capability::Minimize`], the call does nothing but warn, once in a run.
/// With no application above the running code it does nothing.
pub fn minimize() {
    queue_supported(Capability::Minimize, WindowCommand::Minimize);
}

/// Queues a command to show the menu that the window system has for the
/// window, at the place of the pointer.
///
/// Call it from the handler of the press that asks for the menu, because the
/// window system honors the request only while that press is being handled.
/// Where [`supports`] denies [`Capability::WindowMenu`], the call does nothing
/// but warn, once in a run. With no application above the running code it does
/// nothing.
pub fn show_menu() {
    if let Some(book) = running_book() {
        let at = book.borrow().pointer.get();
        queue_supported(Capability::WindowMenu, WindowCommand::ShowMenu(at));
    }
}

/// Asks for another size of the window's content, in logical pixels.
///
/// The window system decides, and [`size`] reads what it made of it. A window
/// that is maximized, covers its screen or is tiled may keep its size. The
/// limits that [`set_min_size`] and [`set_max_size`] set hold for the user and
/// not for this. The surface of a desktop shell gets its size from its
/// [`LayerAttributes`] and a popup from its content, so nothing happens there.
/// With no application above the running code the call does nothing.
///
/// ```
/// use smudge_core::geometry::Size;
/// use smudge_core::widget::panel;
/// use smudge_core::window;
///
/// // A press makes a player as small as its buttons.
/// let compact = panel().on_press(|| window::set_size(Size::new(320.0, 64.0)));
/// ```
pub fn set_size(size: Size) {
    queue(WindowCommand::SetSize(size));
}

/// Sets the smallest size of the content that the user can resize the window
/// to, in logical pixels, or takes the limit away with `None`.
///
/// The window starts with [`WindowAttributes::min_size`]. With no application
/// above the running code the call does nothing.
pub fn set_min_size(size: Option<Size>) {
    queue(WindowCommand::SetMinSize(size));
}

/// Sets the largest size of the content that the user can resize the window
/// to, in logical pixels, or takes the limit away with `None`.
///
/// The window starts with [`WindowAttributes::max_size`]. With no application
/// above the running code the call does nothing.
pub fn set_max_size(size: Option<Size>) {
    queue(WindowCommand::SetMaxSize(size));
}

/// Lets the window cover the whole screen that it is on, or gives it back the
/// place it had.
///
/// The window system decides, and [`fullscreen`] reads what it made of it.
/// Where [`supports`] denies [`Capability::Fullscreen`], the call does nothing
/// but warn, once in a run. With no application above the running code it does
/// nothing.
///
/// ```
/// use smudge_core::widget::panel;
/// use smudge_core::window;
///
/// let video = panel().on_press(|| window::set_fullscreen(!window::fullscreen()));
/// ```
pub fn set_fullscreen(fullscreen: bool) {
    queue_supported(
        Capability::Fullscreen,
        WindowCommand::SetFullscreen(fullscreen),
    );
}

/// Takes the window off the screen, or shows it again as it was.
///
/// This works where [`supports`] has [`Capability::Hide`]. Elsewhere the call does
/// nothing but warn, once in a run.
///
/// A hidden window keeps what it holds. Its effects and timers run, and it draws
/// nothing. The popups beside it close, and its dialogs stay. It comes back with the
/// size, the title and the state that it had, or that the app gave it in the
/// meantime. The window system may put an ordinary window somewhere else. A layer
/// surface that names no monitor comes back on the one that the compositor chooses,
/// often where the person works, as a launcher should. Name a monitor to keep a panel
/// where it is. A popup cannot hide, so close it.
///
/// Nobody can press a button in a hidden window, so show it from another one with
/// [`WindowHandle::set_visible`], or from a timer. It counts as open. A run that lasts
/// until the last window closes goes on with nothing on the screen, so leave the
/// person a way back, or [`close`] the window or [`quit`] in place of hiding it.
///
/// With no application above the running code the call does nothing.
pub fn set_visible(visible: bool) {
    queue_supported(Capability::Hide, WindowCommand::SetVisible(visible));
}

/// Lets the window take clicks only in the parts `region`, in its logical pixels.
/// Everywhere else the pointer, a finger and a pen reach what is behind the window.
/// `None` takes clicks in all of it again, as a window does at first, and no part at
/// all lets every click through.
///
/// It is for a surface that is larger than what it shows, such as a bar with a gap in
/// its middle or a note over the whole screen. The region stays until the next call,
/// so call it again when the content moves, for example in an effect. It does not
/// change what the window draws. The shadow around a popup takes no clicks, whatever
/// the region says.
///
/// Where [`supports`] denies [`Capability::InputRegion`], the call does nothing but
/// warn, once in a run. Wayland has it, and so does X11 where the server can shape
/// windows. With no application
/// above the running code the call does nothing.
///
/// ```
/// use smudge_core::geometry::Rect;
/// use smudge_core::window;
///
/// // A bar of 1280 pixels takes clicks at both ends.
/// let ends = vec![
///     Rect::new(0.0, 0.0, 300.0, 32.0),
///     Rect::new(980.0, 0.0, 1280.0, 32.0),
/// ];
/// window::set_input_region(Some(ends));
/// ```
pub fn set_input_region(region: Option<Vec<Rect>>) {
    queue_supported(
        Capability::InputRegion,
        WindowCommand::SetInputRegion(region),
    );
}

/// Blurs what is behind the window in `region`, or nothing, as a window does at first.
///
/// The blur shows only through what the window draws translucent. The region stays
/// until the next call. [`BlurRegion::Window`] follows the size of the window by
/// itself. Call this again when parts of the content move, for example in an effect.
/// A region and a color that change in the same event show in the same frame.
///
/// A window system without [`Capability::BackgroundBlur`] shows what is behind sharp,
/// and text over it is hard to read. Read [`supports`] for the colors, and let them be
/// more solid there. The call itself needs no such check. The window keeps the region,
/// and it counts as soon as the window system blurs. Only a Wayland compositor can
/// offer that.
///
/// The compositor takes whole logical pixels, so along a round corner the blur ends up
/// to one pixel inside of it. A window can have hundreds of parts with round corners.
/// Of thousands only the first ones blur. With no application above the running code
/// the call does nothing.
///
/// ```
/// use smudge_core::geometry::Corners;
/// use smudge_core::window::{self, BlurRegion};
///
/// // A panel whose background has a radius of 12.
/// window::set_background_blur(Some(BlurRegion::Window(Corners::all(12.0))));
/// ```
pub fn set_background_blur(region: Option<BlurRegion>) {
    #[cfg(target_arch = "wasm32")]
    let _ = region;
    #[cfg(not(target_arch = "wasm32"))]
    queue(WindowCommand::SetBackgroundBlur(region));
}

/// Takes the blur that a surface asks for while its frame is still borrowed.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub struct FrameBlur {
    shared: Rc<RefCell<SharedBook>>,
    surface: SurfaceId,
}

#[cfg(not(target_arch = "wasm32"))]
impl FrameBlur {
    pub(crate) fn new(shared: &Rc<RefCell<SharedBook>>, surface: SurfaceId) -> FrameBlur {
        FrameBlur {
            shared: Rc::clone(shared),
            surface,
        }
    }

    /// Takes the last [`WindowCommand::SetBackgroundBlur`] of the surface out of the
    /// queue, with those that it replaces.
    pub fn take(&self) -> Option<WindowCommand> {
        let mut shared = self.shared.borrow_mut();
        let own = |(surface, command): &mut (SurfaceId, WindowCommand)| {
            *surface == self.surface && matches!(command, WindowCommand::SetBackgroundBlur(_))
        };
        shared
            .commands
            .extract_if(.., own)
            .last()
            .map(|(_, command)| command)
    }
}

/// Lets the user resize the window, or not.
///
/// The window starts with [`WindowAttributes::resizable`], and [`resizable`]
/// reads what holds now. With no application above the running code the call
/// does nothing.
pub fn set_resizable(resizable: bool) {
    queue(WindowCommand::SetResizable(resizable));
}

/// Moves the top left corner of the window to `position` on the desktop, in the
/// logical pixels of the monitor there, as [`position`] tells it.
///
/// The window system may choose another place. Where [`supports`] denies
/// [`Capability::Position`], the call does nothing but warn, once in a run. With no
/// application above the running code it does nothing.
pub fn set_position(position: Point) {
    queue_supported(Capability::Position, WindowCommand::SetPosition(position));
}

/// Keeps the window above or below the others, or among them again.
///
/// Where [`supports`] denies [`Capability::Level`], the call does nothing but warn,
/// once in a run. With no application above the running code it does nothing.
///
/// ```
/// use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
/// use smudge_core::window::{self, WindowLevel};
///
/// fn pin(pinned: RwSignal<bool>) {
///     RenderEffect::new(move || {
///         window::set_level(if pinned.get() {
///             WindowLevel::AlwaysOnTop
///         } else {
///             WindowLevel::Normal
///         });
///     });
/// }
/// ```
pub fn set_level(level: WindowLevel) {
    queue_supported(Capability::Level, WindowCommand::SetLevel(level));
}

/// Lists the window in the taskbar and the pager, as every window is at first, or
/// leaves it out.
///
/// Give the user another way to a window that no list has, such as a button of
/// another window. Where [`supports`] denies [`Capability::TaskbarExclusion`], the
/// call does nothing but warn, once in a run. With no application above the running
/// code it does nothing.
pub fn set_taskbar(listed: bool) {
    queue_supported(
        Capability::TaskbarExclusion,
        WindowCommand::SetTaskbar(listed),
    );
}

/// Points the user to the window while they use another one, for example with
/// a mark on its entry in the taskbar.
///
/// The window system chooses how, or ignores it, and the mark goes when the
/// user turns to the window. It takes no focus away. With no application above
/// the running code the call does nothing.
pub fn request_attention() {
    queue(WindowCommand::RequestAttention);
}

/// Sets the text of the window's title bar, as an editor names the open
/// file and marks unsaved changes.
///
/// The latest title set before the windowing layer looks wins. With no
/// application above the running code the call does nothing. Call it from
/// an effect to keep the title in step with the state it shows:
///
/// ```
/// use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
/// use smudge_core::window;
///
/// let dirty = RwSignal::new(false);
/// let shown = dirty.clone();
/// let _title = RenderEffect::new(move || {
///     let mark = if shown.get() { "*" } else { "" };
///     window::set_title(format!("{mark}map.map"));
/// });
/// ```
pub fn set_title(title: impl Into<String>) {
    if let Some(book) = running_book() {
        let title = title.into();
        book.borrow_mut().title = Some(title.clone());
        show_title(&book, title);
    }
}

/// Reads the window's title, which is what [`set_title`] set last or else the
/// title the window opened with.
///
/// A binding that reads this reruns when the title changes. It is empty
/// outside a live application.
pub fn title() -> String {
    running_book().map_or_else(String::new, |book| {
        let book = book.borrow();
        book.shown_title.read(&book.root).clone()
    })
}

/// Sets the window's icon, or takes it away with `None`.
///
/// The latest icon set before the windowing layer looks wins. A window
/// system that shows a size of its own scales the image. On Wayland the
/// desktop takes the icon from the desktop file the window's app id names,
/// except where the compositor shows an icon for each window. On macOS and the
/// web the window has no icon, so the call changes nothing there. With no
/// application above the running code the call does nothing.
pub fn set_icon(icon: Option<crate::image::Image>) {
    if let Some(book) = running_book() {
        book.borrow_mut().icon = Some(icon);
    }
}

/// Queues a command to close the window, as a close button does.
///
/// Closing the first window ends the run, unless the run is set up to go on.
/// With no application above the running code the call does nothing.
pub fn close() {
    queue(WindowCommand::Close);
}

/// Queues a command to end the run with every window of the app.
///
/// With no application above the running code the call does nothing, and on
/// the web, where the page owns the canvas, it has no effect.
pub fn quit() {
    queue(WindowCommand::Quit);
}

/// Returns whether the window system can do what `capability` names.
///
/// A desktop may still refuse what it can do in general. A capability can come and
/// go while the app runs, and a binding that calls this reruns then. On the web the
/// answer is always `false`.
///
/// It is known while the first window is built already. An app in a headless
/// test supports [`Capability::SeveralWindows`] and [`Capability::Toplevel`]
/// alone, and code with no live application above it supports nothing.
///
/// ```
/// use smudge_core::widget::panel;
/// use smudge_core::window::{self, Capability};
///
/// let detach = panel().hidden(|| !window::supports(Capability::SeveralWindows));
/// ```
pub fn supports(capability: Capability) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = capability;
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    running_book().is_some_and(|book| {
        let signal = book.borrow().shared.borrow().capabilities.clone();
        signal.is_some_and(|known| known.with(|known| known.contains(&capability)))
    })
}

/// Reads the window's content size in logical pixels.
///
/// While maximized, this is the last unmaximized size, or the requested
/// restore size if the window opened maximized. On the web it is the canvas
/// size. An ordinary window reads the size it asks for until the windowing layer
/// reports one. This reads as zero where nothing reports a size, as in the first
/// window of a headless app, and outside a live application.
///
/// A binding that reads this reruns when the reported size changes.
///
/// ```
/// use smudge_core::window;
///
/// let is_compact = || window::size().width < 600.0;
/// assert!(is_compact()); // No window has reported a size here.
/// ```
pub fn size() -> Size {
    running_book().map_or_else(Size::default, |book| book.borrow().size.get())
}

/// Reads the window's top-left corner in logical desktop pixels.
///
/// The desktop origin can be on another monitor, so the coordinates may be
/// negative. This reads `None` before the windowing layer reports a position,
/// on Wayland and the web, and outside a live application. A binding that
/// reads this reruns when the reported position changes.
pub fn position() -> Option<Point> {
    running_book().and_then(|book| book.borrow().position.get())
}

/// Returns whether the window is maximized, as the windowing layer last
/// reported it.
///
/// This is a reactive read: a binding that calls it reruns when the state
/// changes, including a rerun or a memo recomputation that runs with no
/// owner current. A windowing layer that reports nothing, such as a headless
/// test, leaves it at `false`, and so does code with no live application
/// above it.
pub fn maximized() -> bool {
    let Some(book) = running_book() else {
        return false;
    };
    book.borrow().maximized.get()
}

/// Returns whether the window covers a whole screen, as the windowing layer
/// last reported it.
///
/// This is a reactive read, like [`maximized`], and reads `false` where
/// nothing was reported.
pub fn fullscreen() -> bool {
    running_book().is_some_and(|book| {
        let book = book.borrow();
        *book.fullscreen.read(&book.root)
    })
}

/// Returns the edges of the window that touch another window or the edge of
/// the screen, as the windowing layer last reported them.
///
/// A window that draws its own frame drops the border on these edges. This is
/// a reactive read, like [`maximized`], and no edge is tiled where nothing was
/// reported. Many window systems do not tell.
pub fn tiled() -> TiledEdges {
    running_book().map_or_else(TiledEdges::default, |book| {
        let book = book.borrow();
        *book.tiled.read(&book.root)
    })
}

/// Returns whether the user can resize the window, as the windowing layer
/// last reported it.
///
/// This is a reactive read, like [`maximized`], and reads `true` where nothing
/// was reported.
pub fn resizable() -> bool {
    running_book().is_none_or(|book| {
        let book = book.borrow();
        *book.resizable.read(&book.root)
    })
}

/// Returns whether the window holds the operating system's input focus, as
/// the windowing layer last reported it.
///
/// This is a reactive read, like [`maximized`], so a binding or an effect
/// that calls it reruns when the window comes to the front or goes to the
/// background. The keyboard focus inside the window does not move with it,
/// so a node can hold the focus while the window is in the background. A
/// windowing layer that reports nothing, such as a headless test, leaves it
/// at `true`, and so does code with no live application above it.
///
/// # Examples
///
/// A banner that shows only while the window is in the background:
///
/// ```
/// use smudge_core::geometry::Color;
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
/// use smudge_core::window;
///
/// let banner = panel()
///     .height(px(24.0))
///     .background(Color::rgb(64, 64, 72))
///     .hidden(|| window::focused());
/// ```
pub fn focused() -> bool {
    let Some(book) = running_book() else {
        return true;
    };
    book.borrow().focused.get()
}

/// Returns whether the window looks like the active one.
///
/// It does while it has the input focus, which [`focused`] reads, and for as long as
/// the window system says so beyond that. Some take the focus away while a person
/// moves or resizes the window, or while one of its popups has it. A title bar follows
/// this, so that it does not fade then. This is a reactive read, like [`focused`].
pub fn active() -> bool {
    running_book().is_none_or(|book| {
        let book = book.borrow();
        #[cfg(not(target_arch = "wasm32"))]
        let is_shown = *book.active.read(&book.root);
        #[cfg(target_arch = "wasm32")]
        let is_shown = false;
        book.focused.get() || is_shown
    })
}

/// Returns where the app stands in front of the person.
///
/// Reading this inside a reactive closure tracks it. An effect that reads it
/// runs before the system goes on, so an app that is about to stop can still
/// save what it has.
///
/// A desktop window is always [`Activity::Active`], and so is an app until its
/// windowing layer reports something else. With no live application, or during
/// final application cleanup, this returns [`Activity::Active`].
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::RenderEffect;
/// use smudge_core::window::{self, Activity};
///
/// # fn save() {}
/// let _effect = RenderEffect::new(|| {
///     if window::activity() == Activity::Stopped {
///         save();
///     }
/// });
/// ```
pub fn activity() -> Activity {
    running_book()
        .and_then(|book| book.borrow().shared.borrow().activity.clone())
        .map_or(Activity::Active, |activity| activity.get())
}

/// Returns how much the system's bars and the display's cutout cover at each
/// edge of the window, in logical pixels.
///
/// A binding that reads this runs again when it changes, for example when the
/// device turns. The on-screen keyboard is not part of it. A desktop window and
/// the web cover nothing, so this returns zero there, and so it does with no
/// live application.
///
/// ```
/// use smudge_core::style::px;
/// use smudge_core::widget::panel;
/// use smudge_core::window;
///
/// // A strip of color behind the status bar.
/// let strip = panel().height(move || px(window::safe_area().top));
/// ```
pub fn safe_area() -> Edges<f32> {
    running_book().map_or_else(|| Edges::all(0.0), |book| book.borrow().safe_area.get())
}

/// Returns how far the on-screen keyboard reaches above the bottom of the
/// [`safe_area`], in logical pixels, or zero while it is hidden.
///
/// The two add up: `safe_area().bottom + keyboard_inset()` is all that is
/// covered at the bottom. While the keyboard moves, the value follows it with
/// every frame where the system reports that. With no live application this
/// returns zero.
pub fn keyboard_inset() -> f32 {
    running_book().map_or(0.0, |book| book.borrow().keyboard.get())
}

/// Returns how far the person has pulled the back gesture that the app would
/// take, or `None` while there is none.
///
/// The value goes back to `None` when the gesture ends, whether the person
/// finished it or let go. A dialog that reads it can follow the finger. Some
/// systems report no progress, and then a back action comes without any.
///
/// ```
/// use smudge_core::widget::panel;
/// use smudge_core::window;
///
/// let dialog = panel().opacity(|| {
///     let pulled = window::back_progress().map_or(0.0, |back| back.progress);
///     1.0 - pulled * 0.4
/// });
/// ```
pub fn back_progress() -> Option<BackProgress> {
    running_book().and_then(|book| book.borrow().back_progress.get())
}

/// Runs `handler` when the person asks the system to go back, for as long as
/// the scope that calls this lives.
///
/// The action goes to what was added last: an open popup or dialog, which it
/// closes, a handler of [`Element::on_back`](crate::element::Element::on_back)
/// on an element that shows, or one of these. While there is any of them, the
/// action is the app's and the system does nothing of its own. With none, the
/// system leaves the app the way it always does.
///
/// Call it where the state begins that the action should end, for example in the
/// element of an opened page. With no live application the handler is dropped.
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::widget::panel;
/// use smudge_core::window;
///
/// let page = RwSignal::new(Some("settings"));
/// let details = move || {
///     let page = page.clone();
///     window::on_back(move || page.set(None));
///     panel()
/// };
/// # let _ = details;
/// ```
pub fn on_back(handler: impl FnMut() + 'static) {
    crate::back::add(None, crate::hot::wrap_mut(handler));
}

/// Returns the current application's physical pixels per logical pixel.
///
/// A binding that reads this runs again when the scale changes through
/// [`App::set_viewport`](crate::App::set_viewport), not on a resize at the
/// same scale. Headless apps start at their configured scale. Outside a
/// live application this returns `1.0`.
///
/// ```
/// use smudge_core::window;
///
/// let icon_pixels = || (24.0 * window::scale()).ceil();
/// assert_eq!(icon_pixels(), 24.0);
/// ```
pub fn scale() -> f32 {
    running_book().map_or(1.0, |book| book.borrow().scale.get())
}

/// Reads the running application's default writing direction, set with
/// [`App::set_writing_direction`](crate::App::set_writing_direction) or by the
/// language that the app shows. A binding that reads it reruns when that
/// default changes. It does not reflect subtree overrides. Outside a live
/// application it returns [`WritingDirection::LeftToRight`].
///
/// ```
/// use smudge_core::{style::WritingDirection, window};
///
/// assert_eq!(window::writing_direction(), WritingDirection::LeftToRight);
/// ```
pub fn writing_direction() -> WritingDirection {
    running_book().map_or(WritingDirection::LeftToRight, |book| {
        book.borrow().direction.get()
    })
}

/// Reports whether the running application reduces motion, as the last
/// [`App::set_reduced_motion`](crate::app::App::set_reduced_motion) or
/// [`App::set_system_reduced_motion`](crate::app::App::set_system_reduced_motion)
/// call set it, `false` when neither has and `false` with no live
/// application above the code.
///
/// Animations read this when they advance and stand still, or slow to a
/// pulse, while it reads `true`. A binding that reads it runs again when
/// the setting flips, so a control can arm or retire the clock its pulse
/// runs on.
///
/// # Examples
///
/// A busy spinner that keeps its angle while motion is reduced:
///
/// ```
/// use smudge_core::window;
///
/// fn angle(elapsed: f64) -> f64 {
///     if window::reduced_motion() {
///         0.0
///     } else {
///         elapsed * std::f64::consts::TAU
///     }
/// }
///
/// // With no live application the setting reads as false.
/// assert_eq!(angle(2.0), 2.0 * std::f64::consts::TAU);
/// ```
pub fn reduced_motion() -> bool {
    try_reduced_motion().unwrap_or(false)
}

/// Reads and tracks the running app's motion preference, returning `None`
/// when the caller has no live app.
pub fn try_reduced_motion() -> Option<bool> {
    let book = running_book()?;
    let book = book.borrow();
    book.read_reduced_motion.set(true);
    Some(book.reduced_motion.get())
}

/// Reads the effective color scheme and reruns bindings when it changes.
/// With no live application it reads as light.
pub fn color_scheme() -> ColorScheme {
    running_book().map_or(ColorScheme::Light, |book| {
        let signal = book.borrow().color_scheme.clone();
        signal.get()
    })
}

/// Appends `command` to the command queue of the application the running
/// code belongs to, or drops it when no live application is above the code.
fn queue(command: WindowCommand) {
    if let Some(book) = running_book() {
        let book = book.borrow();
        book.shared.borrow_mut().commands.push((book.id, command));
    }
}

/// Queues `command` where the window system has the `capability` for it, and
/// warns otherwise.
fn queue_supported(capability: Capability, command: WindowCommand) {
    #[cfg(target_arch = "wasm32")]
    let _ = (capability, command);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(shared) = running_book().map(|book| Rc::clone(&book.borrow().shared)) else {
            return;
        };
        if shared.borrow().has(capability) {
            queue(command);
        } else {
            shared.borrow_mut().warn_of(capability);
        }
    }
}

/// Returns the name of the surface the running code belongs to, or `None`
/// with no live application above it.
pub fn current() -> Option<SurfaceId> {
    running_book().map(|book| book.borrow().id)
}

/// Returns the handle of the window that the running code belongs to, with which
/// other code of the app reaches it.
///
/// The first window of an app has one too, which reads
/// [`SurfaceState::Open`] until the window closes. Returns `None` on the web and
/// with no live application above the running code.
///
/// ```
/// use smudge_core::app::on_activate;
/// use smudge_core::element::Element;
/// use smudge_core::widget::{Panel, panel};
/// use smudge_core::window;
///
/// fn root() -> Element<Panel> {
///     let own = window::current_handle();
///     on_activate(move |_| {
///         if let Some(own) = &own {
///             own.focus();
///         }
///     });
///     panel()
/// }
/// ```
pub fn current_handle() -> Option<WindowHandle> {
    let book = running_book()?;
    let book = book.borrow();
    book.shared.borrow().handle(book.id)
}

/// Returns the owner that lasts as long as the app, and the handle of the window that
/// the running code belongs to, which for code in a popup is that of the window below.
///
/// They serve a request whose answer can come after the view that made it is gone, as a
/// menu is once the person has chosen from it. Returns `None` with no live application
/// above the running code. The web has no handle.
#[doc(hidden)]
pub fn origin() -> Option<(Owner, Option<WindowHandle>)> {
    let roots = Owner::surface_roots();
    let window = roots.iter().find_map(|root| {
        let book = root.data().window_book.borrow().as_ref()?.upgrade()?;
        let book = book.borrow();
        (!book.popup).then(|| book.shared.borrow().handle(book.id))
    });
    Some((roots.last()?.clone(), window.flatten()))
}

/// Returns the window book selected by the shared app lookup.
pub(crate) fn running_book() -> Option<Rc<RefCell<WindowBook>>> {
    runtime::app_service(|root| &root.window_book).map(|(_, book)| book)
}

/// Reads the text scale of the running application.
pub(crate) fn read_text_scale() -> TextScale {
    running_book()
        .and_then(|book| book.borrow().shared.borrow().text_scale.clone())
        .map_or_else(TextScale::default, |scale| scale.get())
}

/// Wakes the bindings that read the activity, and returns whether it changed.
pub(crate) fn set_activity(book: &RefCell<SharedBook>, activity: Activity) -> bool {
    let signal = book.borrow().activity.clone();
    signal.is_some_and(|signal| {
        let changed = signal.read(|known| *known != activity);
        if changed {
            signal.set(activity);
        }
        changed
    })
}

/// How the keyboard moved since the last report.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum KeyboardMove {
    /// It covers as much as before, or less.
    Rests,
    /// It covered nothing before.
    Comes,
    /// It covers more than before.
    Grows,
}

/// Stores what covers the window. When that changed, `apply` gets all that is
/// covered and how the keyboard moved, ahead of the wakes.
pub(crate) fn set_insets(
    book: &RefCell<WindowBook>,
    safe_area: Edges<f32>,
    keyboard: f32,
    apply: impl FnOnce(Edges<f32>, KeyboardMove),
) {
    let sound = |length: f32| {
        if length.is_finite() {
            length.max(0.0)
        } else {
            0.0
        }
    };
    let safe_area = Edges {
        top: sound(safe_area.top),
        right: sound(safe_area.right),
        bottom: sound(safe_area.bottom),
        left: sound(safe_area.left),
    };
    let keyboard = sound(keyboard);
    let (bars, keys) = {
        let book = book.borrow();
        (book.safe_area.clone(), book.keyboard.clone())
    };
    let before = keys.get();
    if bars.get() == safe_area && before == keyboard {
        return;
    }
    crate::reactive::DeferredWakes::run(|writes| {
        writes.set(&bars, safe_area);
        writes.set(&keys, keyboard);
        let all = Edges {
            bottom: safe_area.bottom + keyboard,
            ..safe_area
        };
        let moved = if keyboard <= before {
            KeyboardMove::Rests
        } else if before == 0.0 {
            KeyboardMove::Comes
        } else {
            KeyboardMove::Grows
        };
        apply(all, moved);
    });
}

/// Wakes the bindings that read the back gesture when it changed.
pub(crate) fn set_back_progress(book: &RefCell<WindowBook>, progress: Option<BackProgress>) {
    let signal = book.borrow().back_progress.clone();
    if signal.get() != progress {
        signal.set(progress);
    }
}

/// Wakes only bindings whose window geometry values changed.
pub(crate) fn set_state(book: &RefCell<WindowBook>, state: WindowState) {
    let mut held = book.borrow_mut();
    let turned = [
        held.fullscreen.replace(state.fullscreen),
        held.tiled.replace(state.tiled),
        held.resizable.replace(state.resizable),
        #[cfg(not(target_arch = "wasm32"))]
        held.active.replace(state.active),
    ];
    drop(held);
    crate::reactive::DeferredWakes::run(|writes| {
        let book = book.borrow();
        writes.set(&book.size, state.size);
        writes.set(&book.position, state.position);
        writes.set(&book.maximized, state.maximized);
        for turned in turned.iter().flatten() {
            writes.set(turned, turned.read(|turned| !*turned));
        }
    });
}

/// Wakes the readers of the title when `title` is another one.
pub(crate) fn show_title(book: &RefCell<WindowBook>, title: String) {
    let turned = book.borrow_mut().shown_title.replace(title);
    if let Some(turned) = turned {
        crate::reactive::DeferredWakes::run(|writes| {
            writes.set(&turned, turned.read(|turned| !*turned));
        });
    }
}

/// Takes the title set since the windowing layer last looked, if any.
pub(crate) fn take_title(book: &Rc<RefCell<WindowBook>>) -> Option<String> {
    book.borrow_mut().title.take()
}

/// Notes the `role` that the window system gives the surface.
pub(crate) fn report_role(book: &RefCell<WindowBook>, role: &SurfaceRole) {
    let mut book = book.borrow_mut();
    book.layer = match role {
        SurfaceRole::Layer(layer) => Some(layer.clone()),
        _ => None,
    };
    book.popup = matches!(role, SurfaceRole::Popup(_));
    book.menu = matches!(role, SurfaceRole::Popup(place) if place.grab);
}

/// Asks for the end of the surface, if it is a popup with a grab.
pub(crate) fn close_menu(book: &WindowBook) {
    if book.menu {
        let mut shared = book.shared.borrow_mut();
        shared.commands.push((book.id, WindowCommand::Close));
    }
}

/// Takes the icon set since the windowing layer last looked, if any.
pub(crate) fn take_icon(book: &Rc<RefCell<WindowBook>>) -> Option<Option<crate::image::Image>> {
    book.borrow_mut().icon.take()
}

/// Sets the scheme a surface shows from what the app and the system ask for.
pub(crate) fn refresh_color_scheme(tree: &mut WidgetTree, window: &RefCell<WindowBook>) {
    let scheme = tree
        .scheme_override
        .or(tree.scheme_system)
        .unwrap_or(ColorScheme::Light);
    DeferredWakes::run(|writes| {
        writes.set(&window.borrow().color_scheme, scheme);
        tree.set_color_scheme(scheme);
    });
}

/// Brings the language that the app shows up to date, and the direction of a
/// surface with it, unless the app set one itself.
pub(crate) fn refresh_language(
    tree: &mut WidgetTree,
    window: &RefCell<WindowBook>,
    writes: &mut DeferredWakes,
) {
    let direction = {
        let book = window.borrow();
        let shared = book.shared.borrow();
        let (Some(locale), Some(shown)) = (&shared.locale, &shared.language) else {
            return;
        };
        let language = locale.read(|locale| {
            let person = shared.chosen.iter().chain(&locale.languages);
            locale::choose(&shared.languages, person).cloned()
        });
        let direction = language
            .as_deref()
            .map_or(WritingDirection::LeftToRight, locale::direction);
        writes.set(shown, language);
        if shared.direction_app {
            return;
        }
        writes.set(&book.direction, direction);
        direction
    };
    tree.set_writing_direction(direction);
}

/// Creates the book of a new surface with signals that live under its root.
pub(crate) fn new_book(
    root: &Owner,
    id: SurfaceId,
    scale: f32,
    shared: &Rc<RefCell<SharedBook>>,
) -> Rc<RefCell<WindowBook>> {
    root.with(|| {
        Rc::new(RefCell::new(WindowBook {
            id,
            shared: Rc::clone(shared),
            title: None,
            icon: None,
            layer: None,
            popup: false,
            menu: false,
            inhibiting: Rc::default(),
            frame_rates: Vec::new(),
            urls: Vec::new(),
            haptic: Cell::new(None),
            root: root.clone(),
            pointer: Cell::default(),
            shown_title: Shown::new(String::new()),
            size: RwSignal::new(Size::default()),
            position: RwSignal::new(None),
            maximized: RwSignal::new(false),
            fullscreen: Shown::new(false),
            tiled: Shown::new(TiledEdges::default()),
            resizable: Shown::new(true),
            #[cfg(not(target_arch = "wasm32"))]
            active: Shown::new(false),
            output: Shown::new(None),
            focused: RwSignal::new(true),
            safe_area: RwSignal::new(Edges::all(0.0)),
            keyboard: RwSignal::new(0.0),
            back_progress: RwSignal::new(None),
            back: Vec::new(),
            by_finger: RwSignal::new(false),
            restore: crate::restore::RestoreBook::default(),
            reduced_motion: RwSignal::new(false),
            color_scheme: RwSignal::new(ColorScheme::Light),
            read_reduced_motion: Cell::new(false),
            scale: RwSignal::new(scale),
            direction: RwSignal::new(WritingDirection::default()),
        }))
    })
}

/// A value that few apps read, which costs a signal only from its first read
/// on.
struct Shown<T> {
    value: T,
    /// Flips with every new value, to wake the readers.
    turned: OnceCell<RwSignal<bool>>,
}

impl<T: PartialEq> Shown<T> {
    fn new(value: T) -> Shown<T> {
        Shown {
            value,
            turned: OnceCell::new(),
        }
    }

    /// Returns the value and lets the running binding follow it. Its signal
    /// lives under `root`.
    fn read(&self, root: &Owner) -> &T {
        let turned = self
            .turned
            .get_or_init(|| root.with(|| RwSignal::new(false)));
        turned.get();
        &self.value
    }

    /// Takes a new value, and returns the signal to flip for it if there is
    /// one.
    fn replace(&mut self, value: T) -> Option<RwSignal<bool>> {
        if self.value == value {
            return None;
        }
        self.value = value;
        self.turned.get().cloned()
    }
}

impl WindowBook {
    /// Returns the title that the window shows, for code outside of bindings.
    pub(crate) fn shown_title(&self) -> String {
        self.shown_title.value.clone()
    }
}

/// The window state of one surface.
///
/// The surface owns the book. Any owner under the surface's root reaches it,
/// and the windowing layer feeds the state signals.
pub(crate) struct WindowBook {
    /// The surface the book belongs to.
    pub(crate) id: SurfaceId,
    /// What the surfaces of the app share.
    pub(crate) shared: Rc<RefCell<SharedBook>>,
    /// The title set since the windowing layer last took it.
    title: Option<String>,
    /// The icon set since the windowing layer last took it, `Some(None)`
    /// when it was taken away.
    icon: Option<Option<Image>>,
    /// How the surface of a desktop shell sits, with what is still queued.
    layer: Option<LayerAttributes>,
    /// Whether the surface is a popup.
    popup: bool,
    /// Whether the surface is a popup with a grab.
    menu: bool,
    /// Shared with every live request to keep the screen on.
    inhibiting: Rc<()>,
    /// The live limits of the frame rate, among some that have ended.
    frame_rates: Vec<Weak<f32>>,
    /// The links to open since the windowing layer last took them.
    urls: Vec<UrlRequest>,
    /// The effect to play since the windowing layer last took one.
    pub(crate) haptic: Cell<Option<Haptic>>,
    /// The owner of the surface.
    root: Owner,
    /// Where the pointer was last, in the window's logical pixels.
    pub(crate) pointer: Cell<Point>,
    /// The title the window shows.
    shown_title: Shown<String>,
    /// The unmaximized content size the windowing layer last reported.
    size: RwSignal<Size>,
    /// The desktop position the windowing layer last reported.
    position: RwSignal<Option<Point>>,
    /// The maximized state the windowing layer last reported.
    maximized: RwSignal<bool>,
    /// The fullscreen state the windowing layer last reported.
    fullscreen: Shown<bool>,
    /// The tiled edges the windowing layer last reported.
    tiled: Shown<TiledEdges>,
    /// Whether the user can resize the window, as last reported.
    resizable: Shown<bool>,
    #[cfg(not(target_arch = "wasm32"))]
    active: Shown<bool>,
    /// The monitor the window is on, as last reported.
    output: Shown<Option<Output>>,
    /// Whether the window held the input focus when the windowing layer
    /// last reported it.
    pub(crate) focused: RwSignal<bool>,
    /// What the system's bars and the cutout cover.
    pub(crate) safe_area: RwSignal<Edges<f32>>,
    /// How far the keyboard reaches above the bottom of the safe area.
    pub(crate) keyboard: RwSignal<f32>,
    /// The back gesture that is under way.
    pub(crate) back_progress: RwSignal<Option<BackProgress>>,
    /// The handlers of the back action, oldest first.
    pub(crate) back: Vec<crate::back::Handler>,
    /// Whether a finger was the last to press, move or scroll here.
    pub(crate) by_finger: RwSignal<bool>,
    /// What the app keeps for the time after the system has ended it.
    pub(crate) restore: crate::restore::RestoreBook,
    /// Whether animations of the application stand still, as
    /// [`App::set_reduced_motion`](crate::app::App::set_reduced_motion)
    /// last set it. A binding that reads it runs again when it flips.
    pub(crate) reduced_motion: RwSignal<bool>,
    /// The effective scheme after applying the app override and system preference.
    pub(crate) color_scheme: RwSignal<ColorScheme>,
    /// Whether a widget has read the reduced-motion preference.
    pub(crate) read_reduced_motion: Cell<bool>,
    /// The physical pixels per logical pixel the window last reported.
    pub(crate) scale: RwSignal<f32>,
    /// The application default writing direction.
    pub(crate) direction: RwSignal<WritingDirection>,
}
