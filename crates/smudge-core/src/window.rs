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
//! a reactive read of the physical pixels per logical pixel.
//!
//! [`Cursor`] chooses the pointer's look over a node, set with the
//! [`cursor`](crate::element::Element::cursor) builder. The cursor shows
//! wherever the pointer is over the node, and setting one does not change
//! which node a press or hover lands on.
//!
//! Code that runs with no live application above it, such as an owner whose
//! application was dropped, queues nothing: the commands do nothing there,
//! [`size`] reads as zero, [`position`] reads `None`, [`maximized`] reads
//! `false`, [`focused`] reads `true` and [`scale`] reads `1.0`.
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

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::geometry::{Point, Size};
use crate::reactive::{Owner, RwSignal, prelude::*, runtime};
use crate::style::WritingDirection;
use crate::theme::ColorScheme;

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

/// One request to change the window, as
/// [`App::take_window_commands`](crate::App::take_window_commands) hands it
/// to the windowing layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Close the window and end the run, as a close button does.
    Close,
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
#[derive(Copy, Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct WindowState {
    /// The unmaximized content size in logical pixels.
    pub size: Size,
    /// The window's top-left corner in logical desktop pixels, if known.
    pub position: Option<Point>,
    /// Whether the window is maximized.
    pub maximized: bool,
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
/// Call it from the pointer-down handler of the area that starts the move,
/// because the window system honors the request only while the press that
/// started it is being handled. With no application above the running code
/// the call does nothing.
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
/// With no application above the running code the call does nothing.
pub fn toggle_maximize() {
    queue(WindowCommand::ToggleMaximize);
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
        book.borrow_mut().title = Some(title.into());
    }
}

/// Sets the window's icon, or takes it away with `None`.
///
/// The latest icon set before the windowing layer looks wins. A window
/// system that shows a size of its own scales the image. On Wayland the
/// desktop takes the icon from the desktop file the window's app id names,
/// and on macOS and the web the window has no icon, so the call changes
/// nothing there. With no application above the running code the call does
/// nothing.
pub fn set_icon(icon: Option<crate::image::Image>) {
    if let Some(book) = running_book() {
        book.borrow_mut().icon = Some(icon);
    }
}

/// Queues a command to close the window and end the run.
///
/// With no application above the running code the call does nothing.
pub fn close() {
    queue(WindowCommand::Close);
}

/// Reads the window's content size in logical pixels.
///
/// While maximized, this is the last unmaximized size, or the requested
/// restore size if the window opened maximized. On the web it is the canvas
/// size. It reads as zero until the windowing layer reports a size and
/// outside a live application.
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
/// [`App::set_writing_direction`](crate::App::set_writing_direction).
/// A binding that reads it reruns when that default changes. It does not
/// reflect subtree overrides. Outside a live application it returns
/// [`WritingDirection::LeftToRight`].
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
    let Some(book) = running_book() else {
        return false;
    };
    let book = book.borrow();
    book.read_reduced_motion.set(true);
    book.reduced_motion.get()
}

/// Reads the effective color scheme and reruns bindings when it changes.
/// With no live application it reads as light.
pub fn color_scheme() -> ColorScheme {
    running_book().map_or(ColorScheme::Light, |book| {
        let signal = book.borrow().color_scheme.clone();
        signal.get()
    })
}

pub(crate) fn set_color_scheme(book: &Rc<RefCell<WindowBook>>, scheme: ColorScheme) {
    let signal = book.borrow().color_scheme.clone();
    if signal.read(|previous| *previous != scheme) {
        signal.set(scheme);
    }
}

/// Appends `command` to the command queue of the application the running
/// code belongs to, or drops it when no live application is above the code.
fn queue(command: WindowCommand) {
    if let Some(book) = running_book() {
        book.borrow_mut().commands.push(command);
    }
}

/// Returns the window book of the application the running code belongs to.
///
/// A running effect or memo names its application through the owner it was
/// created under, because its reruns run with no owner current. Other code,
/// such as an input handler, names it through the current owner.
fn running_book() -> Option<Rc<RefCell<WindowBook>>> {
    book_of(&runtime::running_owner()?)
}

/// Wakes only bindings whose window geometry values changed.
pub(crate) fn set_state(book: &Rc<RefCell<WindowBook>>, state: WindowState) {
    let (size, position, maximized) = {
        let book = book.borrow();
        (
            book.size.clone(),
            book.position.clone(),
            book.maximized.clone(),
        )
    };
    if size.read(|value| *value) != state.size {
        size.set(state.size);
    }
    if position.read(|value| *value) != state.position {
        position.set(state.position);
    }
    if maximized.read(|value| *value) != state.maximized {
        maximized.set(state.maximized);
    }
}

/// Records whether the window holds the input focus for the application's
/// [`focused`], but only when it changed, so an equal report wakes no
/// binding.
pub(crate) fn set_focused(book: &Rc<RefCell<WindowBook>>, focused: bool) {
    let signal = book.borrow().focused.clone();
    if signal.get() != focused {
        signal.set(focused);
    }
}

/// Records `reduced` in the book, for [`reduced_motion`] to read, but only
/// when it changed, so an equal report wakes no binding.
pub(crate) fn set_reduced_motion(book: &Rc<RefCell<WindowBook>>, reduced: bool) {
    let signal = book.borrow().reduced_motion.clone();
    if signal.get() != reduced {
        signal.set(reduced);
    }
}

/// Updates the app default without waking bindings on an equal report.
pub(crate) fn set_writing_direction(book: &Rc<RefCell<WindowBook>>, direction: WritingDirection) {
    let signal = book.borrow().direction.clone();
    if signal.read(|previous| *previous != direction) {
        signal.set(direction);
    }
}

/// Records a scale change without waking bindings on same-scale resizes.
pub(crate) fn set_scale(book: &Rc<RefCell<WindowBook>>, scale: f32) {
    let signal = book.borrow().scale.clone();
    if signal.read(|previous| previous.to_bits() != scale.to_bits()) {
        signal.set(scale);
    }
}

/// Takes the title set since the windowing layer last looked, if any.
pub(crate) fn take_title(book: &Rc<RefCell<WindowBook>>) -> Option<String> {
    book.borrow_mut().title.take()
}

/// Takes the icon set since the windowing layer last looked, if any.
pub(crate) fn take_icon(book: &Rc<RefCell<WindowBook>>) -> Option<Option<crate::image::Image>> {
    book.borrow_mut().icon.take()
}

/// Takes every command queued so far, in the order they were queued.
pub(crate) fn take_commands(book: &Rc<RefCell<WindowBook>>) -> Vec<WindowCommand> {
    std::mem::take(&mut book.borrow_mut().commands)
}

/// Creates the book of a new application with signals that live under its root.
pub(crate) fn new_book(root: &Owner, scale: f32) -> Rc<RefCell<WindowBook>> {
    let (size, position, maximized, focused, reduced_motion, color_scheme, scale, direction) = root
        .with(|| {
            (
                RwSignal::new(Size::default()),
                RwSignal::new(None),
                RwSignal::new(false),
                RwSignal::new(true),
                RwSignal::new(false),
                RwSignal::new(ColorScheme::Light),
                RwSignal::new(scale),
                RwSignal::new(WritingDirection::default()),
            )
        });
    Rc::new(RefCell::new(WindowBook {
        commands: Vec::new(),
        title: None,
        icon: None,
        size,
        position,
        maximized,
        focused,
        reduced_motion,
        color_scheme,
        read_reduced_motion: Cell::new(false),
        scale,
        direction,
    }))
}

/// The queued commands and the window state of one application.
///
/// The application owns the book. Window commands reach it from any owner
/// under the application's root, and the windowing layer drains it and feeds
/// the state signal back.
pub(crate) struct WindowBook {
    /// The commands queued since the windowing layer last took them.
    commands: Vec<WindowCommand>,
    /// The title set since the windowing layer last took it.
    title: Option<String>,
    /// The icon set since the windowing layer last took it, `Some(None)`
    /// when it was taken away.
    icon: Option<Option<crate::image::Image>>,
    /// The unmaximized content size the windowing layer last reported.
    size: RwSignal<Size>,
    /// The desktop position the windowing layer last reported.
    position: RwSignal<Option<Point>>,
    /// The maximized state the windowing layer last reported.
    maximized: RwSignal<bool>,
    /// Whether the window held the input focus when the windowing layer
    /// last reported it.
    focused: RwSignal<bool>,
    /// Whether animations of the application stand still, as
    /// [`App::set_reduced_motion`](crate::app::App::set_reduced_motion)
    /// last set it. A binding that reads it runs again when it flips.
    reduced_motion: RwSignal<bool>,
    color_scheme: RwSignal<ColorScheme>,
    /// Whether a widget has read the reduced-motion preference.
    pub(crate) read_reduced_motion: Cell<bool>,
    /// The physical pixels per logical pixel the window last reported.
    scale: RwSignal<f32>,
    /// The application default writing direction.
    direction: RwSignal<WritingDirection>,
}

/// Returns the window book of the application `owner` belongs to, walking up
/// the owner chain to the root that holds it.
fn book_of(owner: &Rc<runtime::OwnerData>) -> Option<Rc<RefCell<WindowBook>>> {
    let mut current = Rc::clone(owner);
    loop {
        let book = current
            .window_book
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade);
        if book.is_some() {
            return book;
        }
        let parent = current.parent.as_ref()?.upgrade()?;
        current = parent;
    }
}
