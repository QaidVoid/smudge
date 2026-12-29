//! The frame of a window: a title bar, a border and the edges that resize it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{AnyElement, Element, IntoElement};
use smudge_core::geometry::Point;
use smudge_core::input::{Handled, PointerButton};
use smudge_core::semantics::Role;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::timer;
use smudge_core::widget::{Panel, panel};
use smudge_core::widget_text::WidgetText;
use smudge_core::window::{self, Capability, Cursor, ResizeEdge, TiledEdges};
use smudge_text::{LabelExt, label};
use web_time::Instant;

use crate::marks::{Mark, Shape, mark};

/// How long after a click on the title a press still maximizes.
const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(400);

/// How far from the click that press may land, in logical pixels.
const DOUBLE_CLICK_DISTANCE: f32 = 4.0;

/// Creates the usual title bar for the window it is in.
///
/// It is a [`title_area`] with the title, which [`window::title`] reads, and a
/// [`window_button`] each to minimize, maximize and close the window. Put
/// other parts into a [`title_area`] for a bar with another order, icons of
/// your own or more widgets.
///
/// [`window_frame`] puts one above the content of a window. On its own it
/// suits a window without borders, and a compositor that draws the title bars
/// of windows that belong to other programs.
///
/// # Examples
///
/// ```
/// use smudge_widgets::{column, title_bar};
///
/// let window = column().child(title_bar()).child(column().grow(1.0));
/// ```
pub fn title_bar() -> Element<Panel> {
    title_area()
        .child(label(window::title).max_lines(Some(1)))
        .child(window_button(WindowButton::Minimize))
        .child(window_button(WindowButton::Maximize))
        .child(window_button(WindowButton::Close))
}

/// Creates an empty title bar, the area by which the user holds the window.
///
/// A drag on it moves the window, a second press right after a click maximizes
/// or restores it unless the window moved meanwhile, and a secondary press or a
/// resting finger opens the menu that the window system has for the window. A
/// child that handles presses itself, such as a button or a text field, keeps
/// them, and only a secondary press on it opens the menu. The area is hidden while the window is fullscreen, and it leaves the
/// keyboard focus where it is.
///
/// A handler of your own for a pointer or a button that goes down or comes up,
/// for a claimed drag or for the context menu takes the place of the one
/// described here.
///
/// The style name is `title-bar`. It has the class `.active` while the window
/// has the input focus, and `.maximized` while it is maximized. A direct
/// `label` child takes the room that the others leave, and it fades together
/// with the buttons while the window is not the active one.
///
/// # Examples
///
/// A bar with the close button on the left that asks about unsaved changes:
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::window;
/// use smudge_text::label;
/// use smudge_widgets::{WindowButton, title_area, window_button, window_frame};
///
/// let (unsaved, asking) = (RwSignal::new(true), RwSignal::new(false));
/// let close = window_button(WindowButton::Close).on_press(move || {
///     if unsaved.get() {
///         asking.set(true);
///     } else {
///         window::close();
///     }
/// });
/// let bar = title_area().child(close).child(label("Notes"));
/// let frame = window_frame(label("Milk, eggs")).title_bar(bar);
/// ```
pub fn title_area() -> Element<Panel> {
    let held = Rc::new(Cell::new(None::<Click>));
    let last = Rc::new(Cell::new(None::<Click>));
    let asks = Rc::new(Cell::new(false));
    let (pressed, before) = (Rc::clone(&held), Rc::clone(&last));
    let (released, clicked) = (Rc::clone(&held), Rc::clone(&last));
    let (cancelled, dragged) = (Rc::clone(&held), held);
    let (any, own) = (Rc::clone(&asks), Rc::clone(&asks));
    panel()
        .style_name("title-bar")
        .default_stylesheet(stylesheet())
        .class_if("active", window::active)
        .class_if("maximized", window::maximized)
        .hidden(window::fullscreen)
        .keeps_focus()
        .on_button_down(move |event| {
            any.set(event.button == PointerButton::Secondary);
            Handled::No
        })
        .on_pointer_down(move |at| {
            own.set(true);
            let click = Click {
                time: timer::now(),
                at,
                window: window::position(),
            };
            if before.take().is_some_and(|first| click.follows(first)) && can_maximize() {
                window::toggle_maximize();
            } else {
                pressed.set(Some(click));
            }
        })
        .on_pointer_up(move |_| clicked.set(released.take()))
        .on_pointer_cancel(move || cancelled.set(None))
        .on_drag_claim(move || {
            if dragged.take().is_none() {
                return Handled::No;
            }
            window::start_move();
            Handled::Yes
        })
        .on_context_menu(move |_| {
            if asks.take() && window::supports(Capability::WindowMenu) {
                window::show_menu();
            }
        })
}

/// A press on the title, which becomes the first of a double click once it is
/// released.
#[derive(Clone, Copy)]
struct Click {
    time: Instant,
    at: Point,
    /// Where the window was, as far as the app knows.
    window: Option<Point>,
}

impl Click {
    /// Returns whether this press makes a double click of the click `first`.
    fn follows(self, first: Click) -> bool {
        self.time.saturating_duration_since(first.time) <= DOUBLE_CLICK_TIME
            && (self.at.x - first.at.x).hypot(self.at.y - first.at.y) <= DOUBLE_CLICK_DISTANCE
            && self.window == first.window
    }
}

/// What a [`window_button`] does with its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowButton {
    /// Minimizes the window.
    Minimize,
    /// Maximizes the window, or restores a maximized one.
    Maximize,
    /// Closes the window.
    Close,
}

/// Creates a button for a [`title_area`] with the usual icon.
///
/// It does what `button` names to the window it is in, and has the name of
/// that for assistive tools. A button that the window or its system has no use
/// for is hidden: [`WindowButton::Minimize`] needs [`Capability::Minimize`],
/// and [`WindowButton::Maximize`] needs [`Capability::Maximize`] and a window
/// that can be resized. It leaves the keyboard focus where it is and is no Tab
/// stop, like the buttons a window system draws.
///
/// [`on_press`](Element::on_press) and
/// [`accessible_label`](Element::accessible_label) replace what it does and
/// what it is called.
///
/// The style name is `window-button`, with the class `.minimize`, `.maximize`
/// or `.close`. The icon is a `mark`.
pub fn window_button(button: WindowButton) -> Element<Panel> {
    match button {
        WindowButton::Minimize => window_button_with_icon(button, icon(Shape::Minimize)),
        WindowButton::Maximize => window_button_with_icon(
            button,
            panel()
                .child(icon(Shape::Maximize).hidden(window::maximized))
                .child(icon(Shape::Restore).hidden(|| !window::maximized())),
        ),
        WindowButton::Close => window_button_with_icon(button, icon(Shape::Close)),
    }
}

/// Creates a [`window_button`] that shows `icon`.
///
/// ```
/// use smudge_core::widget::panel;
/// use smudge_core::window;
/// use smudge_text::label;
/// use smudge_widgets::{WindowButton, window_button_with_icon};
///
/// let icon = panel()
///     .child(label("+").hidden(window::maximized))
///     .child(label("-").hidden(|| !window::maximized()));
/// let maximize = window_button_with_icon(WindowButton::Maximize, icon);
/// ```
pub fn window_button_with_icon(button: WindowButton, icon: impl IntoElement) -> Element<Panel> {
    let element = panel()
        .style_name("window-button")
        .default_stylesheet(stylesheet())
        .role(Role::Button)
        .keeps_focus();
    let element = match button {
        WindowButton::Minimize => element
            .class("minimize")
            .accessible_label(|| WidgetText::MINIMIZE.get())
            .hidden(|| !window::supports(Capability::Minimize))
            .on_press(window::minimize),
        WindowButton::Maximize => element
            .class("maximize")
            .accessible_label(|| {
                let text = if window::maximized() {
                    WidgetText::RESTORE
                } else {
                    WidgetText::MAXIMIZE
                };
                text.get()
            })
            .hidden(|| !can_maximize())
            .on_press(window::toggle_maximize),
        WindowButton::Close => element
            .class("close")
            .accessible_label(|| WidgetText::CLOSE.get())
            .on_press(window::close),
    };
    element.child(icon)
}

/// Creates the icon of a button, whose look is that of the other marks.
fn icon(shape: Shape) -> Element<Mark> {
    mark(shape).default_stylesheet(crate::default_stylesheet())
}

/// Returns whether a button or a second press may maximize the window.
fn can_maximize() -> bool {
    window::resizable() && window::supports(Capability::Maximize)
}

/// A frame around the content of a window. See [`window_frame`].
#[must_use]
pub struct WindowFrame {
    content: AnyElement,
    bar: AnyElement,
    floating: bool,
}

/// Creates a frame around `content`, for a window that draws its own.
///
/// The frame fills the window. It has a [`title_bar`], a border, and edges and
/// corners that resize the window. Turn the window system's own frame off with
/// [`decorations`](smudge_core::window::WindowAttributes::decorations):
///
/// ```
/// use smudge_core::window::{self, WindowAttributes};
/// use smudge_text::label;
/// use smudge_widgets::window_frame;
///
/// let attributes = WindowAttributes::new().title("Notes").decorations(false);
/// window::open(attributes, || window_frame(label("Milk, eggs")));
/// ```
///
/// The frame follows the state of the window. A maximized one has no border
/// and no edges to pull, and a fullscreen one shows only the content, whatever
/// the title bar is. A side
/// that a tiling window system placed against something else has no border and
/// does not resize, as far as the window system tells. A window of a fixed
/// size keeps a thin border without the edges.
///
/// The frame is a part of the window's content. While a modal dialog inside
/// the window is open, its backdrop covers the frame too, and while a modal
/// window of the app is open, the frame hears no presses. The user cannot move
/// or close the window by it until then.
///
/// The `window-frame` contains a `window-body`, which has the border, and four
/// `window-edge` nodes over it. In the body are a `window-bar` around the title
/// bar and a `window-content` around `content`, which share the padding. Nothing of
/// the frame is behind `content`, so the
/// [`clear_color`](smudge_core::window::WindowAttributes::clear_color) of the window
/// shows there, or what is behind a transparent window. The edges have the classes `.top`,
/// `.right`, `.bottom` and `.left`. Each has two `window-corner` children, with
/// the class of the side they are on, which resize in both directions. The frame has the classes `.active`, `.maximized`,
/// `.fullscreen`, `.fixed-size`, `.tiled-top`, `.tiled-right`, `.tiled-bottom`
/// and `.tiled-left` while they hold.
///
/// Four custom properties of `window-frame` set its look, and each state still
/// takes away what it does not show: `--frame-border-width`,
/// `--frame-border-color`, `--frame-padding` between the border and what is
/// inside, and `--frame-background`, which the title bar shares. The edges are
/// as wide as the border and the padding together, and at least 5 pixels.
pub fn window_frame(content: impl IntoElement) -> WindowFrame {
    WindowFrame {
        content: content.into_any(),
        bar: title_bar().into_any(),
        floating: false,
    }
}

impl WindowFrame {
    /// Shows `bar` above the content, in place of the usual [`title_bar`].
    ///
    /// It can be any element. A [`title_area`] is one that moves the window.
    pub fn title_bar(mut self, bar: impl IntoElement) -> WindowFrame {
        self.bar = bar.into_any();
        self
    }

    /// Gives the window round corners and a shadow, and lets the edges resize it from
    /// beside it.
    ///
    /// This is the frame that the facade crate draws where the compositor leaves that
    /// to the app, through the `client_frame` of the window options. Only there does the
    /// window end at its round corners, with the shadow outside of it. Anywhere else the
    /// shadow has no room.
    ///
    /// The frame has the class `.floating`, and its edges reach 10 pixels out of the
    /// window. Two more custom properties set its look, `--frame-radius` and
    /// `--frame-shadow`. A maximized or fullscreen window has neither, and one that
    /// touches something has no shadow and no round corners at that edge.
    pub fn floating(mut self) -> WindowFrame {
        self.floating = true;
        self
    }
}

impl IntoElement for WindowFrame {
    fn into_any(self) -> AnyElement {
        use ResizeEdge::*;

        let mut frame = panel()
            .style_name("window-frame")
            .default_stylesheet(stylesheet())
            .class_if("floating", self.floating)
            .class_if("active", window::active)
            .class_if("maximized", window::maximized)
            .class_if("fullscreen", window::fullscreen)
            .class_if("fixed-size", || !window::resizable())
            .class_if("tiled-top", || TOP(window::tiled()))
            .class_if("tiled-right", || RIGHT(window::tiled()))
            .class_if("tiled-bottom", || BOTTOM(window::tiled()))
            .class_if("tiled-left", || LEFT(window::tiled()))
            .child(
                panel()
                    .style_name("window-body")
                    .child(
                        panel()
                            .style_name("window-bar")
                            .hidden(window::fullscreen)
                            .child(self.bar),
                    )
                    .child(panel().style_name("window-content").child(self.content)),
            );
        let (top, right) = (("top", TOP), ("right", RIGHT));
        let (bottom, left) = (("bottom", BOTTOM), ("left", LEFT));
        for ((class, side), edge, corners) in [
            (top, North, [(left, NorthWest), (right, NorthEast)]),
            (bottom, South, [(left, SouthWest), (right, SouthEast)]),
            (left, West, [(top, NorthWest), (bottom, SouthWest)]),
            (right, East, [(top, NorthEast), (bottom, SouthEast)]),
        ] {
            let mut strip = grip(edge)
                .style_name("window-edge")
                .class(class)
                .hidden(move || {
                    window::maximized() || window::fullscreen() || side(window::tiled())
                });
            for ((class, beside), corner) in corners {
                strip = strip.child(
                    grip(corner)
                        .style_name("window-corner")
                        .class(class)
                        .hidden(move || beside(window::tiled())),
                );
            }
            frame = frame.child(strip);
        }
        frame.into_any()
    }
}

/// Reads whether one side of a window is tiled.
type Side = fn(TiledEdges) -> bool;

const TOP: Side = |tiled| tiled.top;
const RIGHT: Side = |tiled| tiled.right;
const BOTTOM: Side = |tiled| tiled.bottom;
const LEFT: Side = |tiled| tiled.left;

/// A strip that resizes the window from `edge`. In a window of a fixed size it
/// only keeps a press on the border from taking the focus.
fn grip(edge: ResizeEdge) -> Element<Panel> {
    panel()
        .cursor(move || window::resizable().then_some(Cursor::Resize(edge)))
        .keeps_focus()
        .on_pointer_down(move |_| {
            if window::resizable() {
                window::start_resize(edge);
            }
        })
}

/// Returns the default look of the frame and its parts, which only apps with
/// one of them load.
fn stylesheet() -> Stylesheet {
    thread_local! {
        static FRAME: Stylesheet = Stylesheet::parse_default(
            "smudge-widgets/window_frame.css",
            include_str!("window_frame.css"),
        );
    }
    FRAME.with(Clone::clone)
}
