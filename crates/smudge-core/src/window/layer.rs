//! Surfaces of a desktop shell, which stick to the edges of a monitor.

use std::sync::atomic::{AtomicBool, Ordering};

use super::WindowCommand;
use crate::style::Edges;

/// How a surface of a desktop shell sits on its monitor, such as a panel, a
/// wallpaper or a notification.
///
/// The monitor is that of [`WindowAttributes::output`]. Without one, or with
/// one that is gone, the window system chooses. When the monitor goes, the
/// window system closes the surface, and its handle says
/// [`SurfaceState::Closed`](super::SurfaceState::Closed).
///
/// [`WindowAttributes::size`] is the size of the surface. On an axis where it
/// is anchored to both edges, the window system fits it between them instead.
/// The other settings of a window, such as its limits and its decorations,
/// have no meaning here.
///
/// It needs [`Capability::LayerShell`](super::Capability::LayerShell).
///
/// [`WindowAttributes::output`]: super::WindowAttributes::output
/// [`WindowAttributes::size`]: super::WindowAttributes::size
///
/// # Examples
///
/// A panel at the bottom of the monitor, 32 pixels high, that no maximized
/// window covers:
///
/// ```
/// use smudge_core::geometry::Size;
/// use smudge_core::style::Edges;
/// use smudge_core::window::{ExclusiveZone, LayerAttributes, WindowAttributes};
///
/// let panel = LayerAttributes::new()
///     .anchor(Edges { top: false, ..Edges::all(true) })
///     .exclusive_zone(ExclusiveZone::Auto)
///     .namespace("panel");
/// let attributes = WindowAttributes::new()
///     .size(Size::new(0.0, 32.0))
///     .layer(panel);
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LayerAttributes {
    /// What the surface is above and below.
    pub layer: ShellLayer,
    /// The edges of the monitor that the surface sticks to. Between two
    /// opposite edges it takes the whole length, and along an axis with none
    /// it is centered.
    pub anchor: Edges<bool>,
    /// The space along an edge that other windows leave free.
    pub exclusive_zone: ExclusiveZone,
    /// The distance to each edge that the surface sticks to, in logical
    /// pixels.
    pub margin: Edges<f32>,
    /// When the surface gets the keyboard.
    pub keyboard: KeyboardInteractivity,
    /// What the surface is for, by which a window system can tell the kinds
    /// apart, such as `panel` or `notification`. It is never shown.
    pub namespace: String,
}

impl LayerAttributes {
    /// Returns the default attributes: a surface on the top layer in the middle
    /// of its monitor, which reserves no space and takes no keys.
    pub fn new() -> LayerAttributes {
        LayerAttributes::default()
    }

    /// Returns these attributes with the layer set to `layer`.
    pub fn layer(mut self, layer: ShellLayer) -> Self {
        self.layer = layer;
        self
    }

    /// Returns these attributes with the surface sticking to the edges that
    /// `anchor` names.
    pub fn anchor(mut self, anchor: Edges<bool>) -> Self {
        self.anchor = anchor;
        self
    }

    /// Returns these attributes with the reserved space set to `zone`.
    pub fn exclusive_zone(mut self, zone: ExclusiveZone) -> Self {
        self.exclusive_zone = zone;
        self
    }

    /// Returns these attributes with the distance to the edges set to `margin`.
    pub fn margin(mut self, margin: Edges<f32>) -> Self {
        self.margin = margin;
        self
    }

    /// Returns these attributes with the keyboard going to the surface as
    /// `keyboard` says.
    pub fn keyboard(mut self, keyboard: KeyboardInteractivity) -> Self {
        self.keyboard = keyboard;
        self
    }

    /// Returns these attributes with the purpose set to `namespace`.
    pub fn namespace(mut self, namespace: impl Into<String>) -> Self {
        self.namespace = namespace.into();
        self
    }
}

/// Whether an app has made attributes of a layer surface.
static MADE: AtomicBool = AtomicBool::new(false);

/// Returns whether the app has made any [`LayerAttributes`]. Until it has, no
/// surface has the role [`SurfaceRole::Layer`](super::SurfaceRole::Layer).
///
/// The linker leaves the backend of layer surfaces out of a program where only
/// the backend itself makes such attributes, because this is then always
/// `false`.
#[doc(hidden)]
pub fn layer_made() -> bool {
    MADE.load(Ordering::Relaxed)
}

impl Default for LayerAttributes {
    fn default() -> LayerAttributes {
        MADE.store(true, Ordering::Relaxed);
        LayerAttributes::uncounted()
    }
}

impl LayerAttributes {
    /// Returns the default attributes for a backend to compare with or to fill,
    /// which [`layer_made`] does not count.
    #[doc(hidden)]
    pub fn uncounted() -> LayerAttributes {
        LayerAttributes {
            layer: ShellLayer::default(),
            anchor: Edges::all(false),
            exclusive_zone: ExclusiveZone::default(),
            margin: Edges::all(0.0),
            keyboard: KeyboardInteractivity::default(),
            namespace: String::new(),
        }
    }
}

/// The layers of a desktop, from the lowest to the highest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShellLayer {
    /// Below everything, as a wallpaper is.
    Background,
    /// Above the wallpaper and below the windows.
    Bottom,
    /// Above the windows, as a panel is.
    #[default]
    Top,
    /// Above everything, as a volume display is.
    Overlay,
}

/// The space that a surface reserves for itself along an edge.
///
/// Only a surface that sticks to one edge, or to one and the two beside it, can
/// reserve space. The [margin](LayerAttributes::margin) to that edge comes on
/// top of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExclusiveZone {
    /// Reserves nothing, and stays out of the space that others reserve.
    #[default]
    None,
    /// Reserves as much as the surface is thick, also when that changes.
    Auto,
    /// Reserves this many logical pixels.
    Pixels(u32),
    /// Reserves nothing and ignores what others reserve, so the surface reaches
    /// the very edge, as a wallpaper does.
    Ignore,
}

/// When a surface of a desktop shell gets the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KeyboardInteractivity {
    /// Never.
    #[default]
    None,
    /// As long as it shows, before every window, as a launcher needs it. On the
    /// two lower layers the window system may treat it like
    /// [`OnDemand`](Self::OnDemand).
    Exclusive,
    /// When the person chooses it, for example with a click, like a window.
    OnDemand,
}

/// Changes how the surface of a desktop shell sits on its monitor, all at once.
///
/// `change` gets how the surface sits now, with every earlier change, and
/// returns how it should. A builder method of [`LayerAttributes`] changes one
/// thing and keeps the rest.
///
/// Another [namespace](LayerAttributes::namespace) takes the surface off the
/// screen for a moment, because a window system hears it only when the surface
/// opens. What the surface shows and the state of its widgets stay.
///
/// In a window with another role, and with no application above the running
/// code, `change` is not called.
///
/// # Examples
///
/// ```
/// use smudge_core::window::{self, ShellLayer};
///
/// fn raise() {
///     window::update_layer(|layer| layer.layer(ShellLayer::Overlay));
/// }
/// ```
pub fn update_layer(change: impl FnOnce(LayerAttributes) -> LayerAttributes) {
    let Some(book) = super::running_book() else {
        return;
    };
    let Some(before) = book.borrow().layer.clone() else {
        return;
    };
    let after = change(before.clone());
    if after != before {
        book.borrow_mut().layer = Some(after.clone());
        super::queue(WindowCommand::SetLayer(after));
    }
}
