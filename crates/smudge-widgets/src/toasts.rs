//! Toasts: short notices that show in a corner of the window and leave on
//! their own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, Layer, Placement, for_each};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Announcer, Politeness, Role};
use smudge_core::style::{Align, WritingDirection, px};
use smudge_core::timer::{after, now};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_text::label;
use web_time::Instant;

use crate::button::button;
use crate::containers::{column, row};

/// How long a toast shows when [`Toasts::show`] does not say.
pub const TOAST_DURATION: Duration = Duration::from_secs(4);

/// How long a toast with an action shows when [`Toast::duration`] does not
/// say, longer than [`TOAST_DURATION`] so the user has time to reach it.
pub const TOAST_ACTION_DURATION: Duration = Duration::from_secs(10);

/// The most toasts that show at once by default, for a handle made with
/// [`Toasts::new`]. A new one closes the oldest. [`Toasts::with_limit`] sets
/// another limit.
pub const MAX_TOASTS: usize = 4;

/// What a toast reports, which sets the colors of its card.
///
/// A toast of a kind draws a border in the kind's color on a tint of it
/// mixed over the surface color, light in a light theme and dark in a dark
/// one, so the user sees at a glance whether the message is good news, a
/// warning or a failure. A screen reader hears the message alone, so word it
/// for what it reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// Something worked.
    Success,
    /// Something worth knowing, neither good nor bad.
    Info,
    /// Something may go wrong.
    Warning,
    /// Something failed. A screen reader speaks it at once.
    Error,
}

impl ToastKind {
    /// The class added to cards of this kind.
    fn class(self) -> &'static str {
        match self {
            ToastKind::Success => "success",
            ToastKind::Info => "info",
            ToastKind::Warning => "warning",
            ToastKind::Error => "error",
        }
    }

    /// How urgently a screen reader speaks a toast of this kind.
    fn politeness(self) -> Politeness {
        match self {
            ToastKind::Error => Politeness::Assertive,
            _ => Politeness::Polite,
        }
    }
}

/// The handler of a toast's action.
type ActionHandler = Rc<RefCell<dyn FnMut()>>;

/// A toast to show with [`Toasts::show_toast`]: its message, and optionally
/// its kind, its duration, its urgency and one action.
///
/// A toast with an action shows a button labeled for it after its message.
/// Pressing the button runs the action, then closes the toast. A press
/// elsewhere on the toast closes it without running the action. The button
/// takes the keyboard focus as any button does: Tab reaches it after the
/// window's last focusable node, and Escape with the focus inside the toast
/// closes it. A screen reader announces the message alone and finds the
/// button as an ordinary labeled button, so word the message so it makes
/// sense without the action.
///
/// A toast that is itself the target, such as one that says a download
/// finished and opens it, takes a handler with [`Toast::on_press`]. A press
/// on the card then runs it before the toast closes, and the card is a
/// focusable button labeled with the message, pressed with Enter or Space.
/// A toast may have both a press handler and an action.
///
/// A toast that stays until it is closed, see [`Toast::duration`], is such a
/// button without a handler too, so that the keyboard and assistive technology
/// can close it.
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_widgets::{Toast, ToastKind, Toasts};
///
/// let toasts = Toasts::new();
/// let deleted = RwSignal::new(true);
/// toasts.show_toast(
///     Toast::new("Message deleted")
///         .kind(ToastKind::Info)
///         .action("Undo", move || deleted.set(false)),
/// );
/// ```
pub struct Toast {
    /// What it says.
    message: String,
    /// Its kind, which sets its colors. `None` for a toast of no kind.
    kind: Option<ToastKind>,
    /// How long it shows, when set.
    duration: Option<Duration>,
    /// Whether a screen reader speaks it at once.
    urgent: bool,
    /// The label of its action and the handler that runs it.
    action: Option<(String, ActionHandler)>,
    /// What a press on the card runs before it closes the toast.
    on_press: Option<ActionHandler>,
}

impl Toast {
    /// Creates a toast that says `message`, of no kind, spoken politely and
    /// with no action.
    pub fn new(message: impl Into<String>) -> Toast {
        Toast {
            message: message.into(),
            kind: None,
            duration: None,
            urgent: false,
            action: None,
            on_press: None,
        }
    }

    /// Draws the toast in the colors of `kind`, as [`Toasts::show_kind`]
    /// does. An error is spoken at once.
    pub fn kind(mut self, kind: ToastKind) -> Toast {
        self.kind = Some(kind);
        self
    }

    /// Shows the toast for `duration` instead of [`TOAST_DURATION`], or
    /// [`TOAST_ACTION_DURATION`] for one with an action. A duration too long
    /// for the clock to count, such as [`Duration::MAX`], keeps the toast
    /// until it is closed. Its card is then a focusable button labeled with
    /// the message, which a press, Enter, Space and Escape close.
    pub fn duration(mut self, duration: Duration) -> Toast {
        self.duration = Some(duration);
        self
    }

    /// Has a screen reader speak the toast at once, interrupting what it was
    /// saying, as [`Toasts::show_urgent`] does.
    pub fn urgent(mut self) -> Toast {
        self.urgent = true;
        self
    }

    /// Gives the toast one action: a button labeled `label` after its
    /// message, whose press runs `on_press` and closes the toast. A later
    /// call replaces the action.
    pub fn action(mut self, label: impl Into<String>, on_press: impl FnMut() + 'static) -> Toast {
        self.action = Some((label.into(), Rc::new(RefCell::new(on_press))));
        self
    }

    /// Runs `handler` when the card is pressed, then closes the toast. The
    /// card becomes a focusable button labeled with the message, which
    /// Enter and Space press too. A press on the action's button never runs
    /// `handler`. A later call replaces the handler.
    ///
    /// ```
    /// use smudge_widgets::{Toast, Toasts};
    ///
    /// let toasts = Toasts::new();
    /// toasts.show_toast(Toast::new("Download finished").on_press(|| {
    ///     // Open the download.
    /// }));
    /// ```
    pub fn on_press(mut self, handler: impl FnMut() + 'static) -> Toast {
        self.on_press = Some(Rc::new(RefCell::new(handler)));
        self
    }
}

/// One toast the host shows.
#[derive(Clone)]
struct Shown {
    /// Tells this toast from the others.
    id: u64,
    /// What it says.
    message: String,
    /// Its kind, which sets its colors. `None` for a toast of no kind.
    kind: Option<ToastKind>,
    /// How long it shows while the pointer and the focus are not on it.
    duration: Duration,
    /// The label of its action and the handler that runs it.
    action: Option<(String, ActionHandler)>,
    /// What a press on the card runs before it closes the toast.
    on_press: Option<ActionHandler>,
}

/// A handle that shows toasts, which [`toast_host`] draws. It is cheap to
/// clone, and every clone shows toasts in the same host.
///
/// A toast that leaves on its own, with neither an action nor a press handler,
/// never takes the keyboard focus. The action button of a toast with an
/// action, and the card of one with [`Toast::on_press`] or of one that stays
/// until it is closed, take it as any button does. See [`Toast`]. A screen
/// reader hears a toast through the host's announcer, politely, or
/// at once for one shown with [`Toasts::show_urgent`] or
/// [`Toasts::show_kind`] with [`ToastKind::Error`].
#[derive(Clone)]
pub struct Toasts {
    /// The toasts that show, oldest first.
    shown: RwSignal<Vec<Shown>>,
    /// The most toasts that show at once.
    limit: usize,
    /// The id the next toast takes.
    next: Rc<Cell<u64>>,
    /// Speaks each toast as it shows.
    announcer: Announcer,
}

impl Default for Toasts {
    fn default() -> Self {
        Toasts::new()
    }
}

impl Toasts {
    /// Creates a handle with no toast showing, which shows at most
    /// [`MAX_TOASTS`] at once.
    pub fn new() -> Toasts {
        Toasts::with_limit(MAX_TOASTS)
    }

    /// Creates a handle with no toast showing, which shows at most `limit`
    /// at once, and at least one even when `limit` is zero. A toast beyond
    /// the limit closes the oldest.
    pub fn with_limit(limit: usize) -> Toasts {
        Toasts {
            shown: RwSignal::new(Vec::new()),
            limit: limit.max(1),
            next: Rc::new(Cell::new(0)),
            announcer: Announcer::new(),
        }
    }

    /// Shows `message` for [`TOAST_DURATION`].
    ///
    /// Call it from a handler, or from the handler of a message a worker
    /// sent, on the thread the window runs on. A toast beyond the limit,
    /// [`MAX_TOASTS`] unless [`Toasts::with_limit`] set another, closes the
    /// oldest.
    pub fn show(&self, message: impl Into<String>) {
        self.show_toast(Toast::new(message));
    }

    /// Shows `message` for `duration`, as [`Toasts::show`] does. A duration
    /// too long for the clock to count, such as [`Duration::MAX`], keeps the
    /// toast until it is closed, as [`Toast::duration`] tells.
    pub fn show_for(&self, message: impl Into<String>, duration: Duration) {
        self.show_toast(Toast::new(message).duration(duration));
    }

    /// Shows `message` for [`TOAST_DURATION`] and has a screen reader speak
    /// it at once, interrupting what it was saying, for what the user must
    /// hear now.
    pub fn show_urgent(&self, message: impl Into<String>) {
        self.show_toast(Toast::new(message).urgent());
    }

    /// Shows `message` for [`TOAST_DURATION`] in the colors of its `kind`: a
    /// border in the kind's color on a tint of it mixed over the surface
    /// color, from the theme's `SUCCESS`, `INFO`, `WARNING` and `ERROR`
    /// tokens and their surfaces.
    ///
    /// An error is spoken at once, as [`Toasts::show_urgent`] does, and the
    /// other kinds politely. The reader hears the message alone, so word it
    /// for what it reports.
    pub fn show_kind(&self, kind: ToastKind, message: impl Into<String>) {
        self.show_kind_for(kind, message, TOAST_DURATION);
    }

    /// Shows `message` in the colors of its `kind` for `duration`, as
    /// [`Toasts::show_kind`] and [`Toasts::show_for`] do.
    pub fn show_kind_for(&self, kind: ToastKind, message: impl Into<String>, duration: Duration) {
        self.show_toast(Toast::new(message).kind(kind).duration(duration));
    }

    /// Shows `toast` and announces its message, as the other `show` methods
    /// do. A toast beyond the limit closes the oldest.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use smudge_widgets::{Toast, ToastKind, Toasts};
    ///
    /// let toasts = Toasts::with_limit(6);
    /// toasts.show_toast(
    ///     Toast::new("Upload failed")
    ///         .kind(ToastKind::Error)
    ///         .duration(Duration::from_secs(8))
    ///         .action("Retry", || {}),
    /// );
    /// ```
    pub fn show_toast(&self, toast: Toast) {
        let id = self.next.get();
        self.next.set(id.wrapping_add(1));
        let politeness = match toast.kind {
            _ if toast.urgent => Politeness::Assertive,
            Some(kind) => kind.politeness(),
            None => Politeness::Polite,
        };
        self.announcer.announce(toast.message.clone(), politeness);
        let duration = toast.duration.unwrap_or(if toast.action.is_some() {
            TOAST_ACTION_DURATION
        } else {
            TOAST_DURATION
        });
        let limit = self.limit;
        self.shown.update(|shown| {
            shown.push(Shown {
                id,
                message: toast.message,
                kind: toast.kind,
                duration,
                action: toast.action,
                on_press: toast.on_press,
            });
            while shown.len() > limit {
                shown.remove(0);
            }
        });
    }

    /// Closes the toast `id`, when it still shows.
    fn dismiss(&self, id: u64) {
        if self
            .shown
            .read(|shown| shown.iter().any(|toast| toast.id == id))
        {
            self.shown
                .update(|shown| shown.retain(|toast| toast.id != id));
        }
    }
}

/// Creates the element that draws the toasts `toasts` shows, in the window's
/// bottom right corner over everything else, newest at the bottom, as
/// [`toast_host_at`] with [`Placement::BottomRight`] does.
///
/// The overlay stack is `toast-host`. Its `toast` cards each contain a
/// `label` and optionally a `button`. A [`ToastKind`] adds `.success`, `.info`,
/// `.warning` or `.error` to the card.
///
/// Mount it once, anywhere in the tree, and keep it mounted for as long as
/// toasts can show: it takes no room where it sits. A toast shown while no
/// host is mounted is not announced, and its time starts once a host draws
/// it. Each toast leaves after its duration, and sooner when pressed. Its
/// timer pauses while the pointer is over it, so it can be read, and while
/// the keyboard focus is inside it, and runs on when both leave. When a
/// toast that holds the focus closes, the focus goes back to the node that
/// held it before it entered the toasts.
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_widgets::{Toasts, button, column, toast_host};
///
/// let toasts = Toasts::new();
/// let saved = toasts.clone();
/// let view = column()
///     .child(button("Save").on_press(move || saved.show("Saved")))
///     .child(toast_host(&toasts));
/// ```
#[track_caller]
pub fn toast_host(toasts: &Toasts) -> Element<Panel> {
    toast_host_at(toasts, Placement::BottomRight)
}

/// Creates the element that draws the toasts `toasts` shows in the window's
/// corner `placement` names, over everything else, as [`toast_host`] does in
/// the bottom right one.
///
/// As in [`toast_host`], `toast-host` contains `toast` cards with a `label`
/// and an optional `button`. A kind adds `.success`, `.info`, `.warning` or
/// `.error` to its card.
///
/// `placement` is one of the corner placements: [`Placement::BottomRight`],
/// [`Placement::BottomLeft`], [`Placement::TopRight`] or
/// [`Placement::TopLeft`]. Another placement lays the stack out as that
/// placement lays out any overlay, which can cover the window and take its
/// presses.
///
/// In a top corner, [`Placement::TopLeft`] or [`Placement::TopRight`], the
/// newest toast shows at the top, nearest the edge, and Tab reaches the
/// actions from the top down, newest first. In a bottom corner the newest
/// shows at the bottom and Tab reaches the oldest first. A left corner
/// aligns the toasts to the left edge and any other placement to the
/// right.
///
/// ```
/// use smudge_core::element::Placement;
/// use smudge_widgets::{Toasts, column, toast_host_at};
///
/// let toasts = Toasts::new();
/// let view = column().child(toast_host_at(&toasts, Placement::TopRight));
/// ```
#[track_caller]
pub fn toast_host_at(toasts: &Toasts, placement: Placement) -> Element<Panel> {
    let open = crate::signal(true);
    let list = toasts.clone();
    let top = matches!(placement, Placement::TopLeft | Placement::TopRight);
    let physical_left = matches!(placement, Placement::TopLeft | Placement::BottomLeft);
    let writing = crate::signal(WritingDirection::LeftToRight);
    panel()
        .default_stylesheet(crate::default_stylesheet())
        .absolute()
        .width(px(0.0))
        .height(px(0.0))
        .announcer(&toasts.announcer)
        .child(
            Element::new(ToastDirection(writing.clone()))
                .absolute()
                .hidden(true),
        )
        .overlay_in(Layer::Toast, open, placement, move || {
            let (ids, toasts) = (list.clone(), list.clone());
            let align_direction = writing.clone();
            for_each(
                move || {
                    ids.shown.with(|shown| {
                        let ids = shown.iter().map(|toast| toast.id);
                        if top {
                            ids.rev().collect()
                        } else {
                            ids.collect()
                        }
                    })
                },
                |id: &u64| *id,
                move |id| toast(&toasts, id),
            )
            .style_name("toast-host")
            .column()
            .align_items(move || {
                let ltr = align_direction.get() == WritingDirection::LeftToRight;
                if physical_left == ltr {
                    Align::Start
                } else {
                    Align::End
                }
            })
        })
}

/// Observes the host's inherited direction without forcing its cards LTR.
struct ToastDirection(RwSignal<WritingDirection>);

impl Widget for ToastDirection {
    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<smudge_core::paint::PaintOp>) {}

    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        self.0.set(direction);
    }
}

/// The timer of one toast, which pauses while the pointer is over it or
/// the focus is inside it.
struct Countdown {
    /// Whether the pointer is over the toast.
    hovered: Cell<bool>,
    /// Whether the keyboard focus is inside the toast.
    focused: Cell<bool>,
    /// Whether the timer is paused.
    paused: Cell<bool>,
    /// How long the toast still shows once its timer runs again.
    remaining: Cell<Duration>,
    /// When the timer last started.
    started: Cell<Instant>,
    /// Counts the starts and pauses, so a timer an earlier start set closes
    /// nothing.
    wait: Cell<u64>,
}

impl Countdown {
    /// Starts the timer that closes toast `id` of `toasts` once the
    /// remaining time is up.
    fn start(self: &Rc<Self>, toasts: &Toasts, id: u64) {
        let expected = self.wait.get().wrapping_add(1);
        self.wait.set(expected);
        self.started.set(now());
        let (countdown, toasts) = (Rc::clone(self), toasts.clone());
        after(self.remaining.get(), move || {
            if countdown.wait.get() == expected {
                toasts.dismiss(id);
            }
        });
    }

    /// Pauses the timer while the pointer or the focus is on toast `id` of
    /// `toasts`, and runs it on once neither is.
    fn hold(self: &Rc<Self>, toasts: &Toasts, id: u64) {
        let held = self.hovered.get() || self.focused.get();
        if held == self.paused.get() {
            return;
        }
        self.paused.set(held);
        if held {
            self.pause();
        } else {
            self.start(toasts, id);
        }
    }

    /// Pauses the timer, keeping the time it has left.
    fn pause(&self) {
        self.wait.set(self.wait.get().wrapping_add(1));
        let ran = now().saturating_duration_since(self.started.get());
        self.remaining.set(self.remaining.get().saturating_sub(ran));
    }
}

/// Builds the toast `id` of `toasts`: its message on a raised surface, and
/// its action's button when it has one, closed by a press, by Escape with
/// the focus inside it or once its time is up.
fn toast(toasts: &Toasts, id: u64) -> Element<Panel> {
    let Some(shown) = toasts
        .shown
        .read(|shown| shown.iter().find(|toast| toast.id == id).cloned())
    else {
        return panel();
    };
    let countdown = Rc::new(Countdown {
        hovered: Cell::new(false),
        focused: Cell::new(false),
        paused: Cell::new(false),
        remaining: Cell::new(shown.duration),
        started: Cell::new(now()),
        wait: Cell::new(0),
    });
    countdown.start(toasts, id);
    let (hovered, focused, pressed, escaped) = (
        toasts.clone(),
        toasts.clone(),
        toasts.clone(),
        toasts.clone(),
    );
    let focus_countdown = Rc::clone(&countdown);
    let card = row()
        .style_name("toast")
        .align_items(Align::Center)
        .on_hover(move |inside| {
            countdown.hovered.set(inside);
            countdown.hold(&hovered, id);
        })
        .on_focus_within(move |inside| {
            focus_countdown.focused.set(inside);
            focus_countdown.hold(&focused, id);
        })
        .on_unhandled_key(move |event| {
            if event.pressed && event.key == Key::Escape {
                escaped.dismiss(id);
                return Handled::Yes;
            }
            Handled::No
        })
        .child(column().child(label(shown.message.clone())));
    let card = match shown.kind {
        Some(kind) => card.class(kind.class()),
        None => card,
    };
    let stays = now().checked_add(shown.duration).is_none();
    let card = if stays || shown.on_press.is_some() {
        card.focusable()
            .activate_on_keys()
            .role(Role::Button)
            .accessible_label(shown.message)
    } else {
        card
    };
    let on_press = shown.on_press;
    let card = card.on_press(move || {
        if let Some(on_press) = &on_press {
            (on_press.borrow_mut())();
        }
        pressed.dismiss(id);
    });
    match shown.action {
        Some((text, on_press)) => {
            let acted = toasts.clone();
            card.child(button(text).on_press(move || {
                (on_press.borrow_mut())();
                acted.dismiss(id);
            }))
        }
        None => card,
    }
}
