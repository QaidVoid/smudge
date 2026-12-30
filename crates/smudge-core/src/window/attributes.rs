//! What a window is opened with, and what became of it.

use super::*;

/// The settings a window opens with.
///
/// Every setting is a request, which the window system may refuse or change.
/// More settings may follow, so the attributes are built from the default and
/// the methods named after the settings:
///
/// ```
/// use smudge_core::geometry::Size;
/// use smudge_core::window::WindowAttributes;
///
/// let attributes = WindowAttributes::new()
///     .title("Colors")
///     .size(Size::new(240.0, 320.0))
///     .resizable(false);
/// assert_eq!(attributes.title, "Colors");
/// assert!(attributes.decorations);
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct WindowAttributes {
    /// The text shown in the window's title bar.
    pub title: String,
    /// The initial unmaximized content size in logical pixels.
    pub size: Size,
    /// The smallest content size the user can resize the window to, in
    /// logical pixels. `None`, the default, puts no limit on the resize.
    pub min_size: Option<Size>,
    /// The largest content size the user can resize the window to, in
    /// logical pixels. `None`, the default, puts no limit on the resize.
    pub max_size: Option<Size>,
    /// Whether an ordinary window is as large as its content, and for how long.
    /// `None`, the default, opens it with its [`size`](Self::size).
    ///
    /// The content then gets at most that size and [`max_size`](Self::max_size), and
    /// never more than the monitor. The window is at least as large as
    /// [`min_size`](Self::min_size). [`set_size`](super::set_size) ends it.
    /// The web and Android ignore this.
    pub fit_content: Option<FitContent>,
    /// The initial top-left corner in logical desktop pixels.
    ///
    /// An off-screen or ambiguous position is ignored, as is any position on
    /// Wayland or the web.
    pub position: Option<Point>,
    /// The monitor the window opens on, in its middle unless
    /// [`position`](Self::position) puts it elsewhere.
    ///
    /// Without [`Capability::OutputPlacement`] only a layer surface and a window
    /// that starts [`fullscreen`](Self::fullscreen) follow it. One that is gone
    /// counts as left out.
    pub output: Option<OutputId>,
    /// Whether the window shows from the start, which is the default. A window that
    /// does not still runs its effects and timers, and can open others.
    /// [`set_visible`](super::set_visible) shows it later.
    ///
    /// It is for a window that shows once there is something to see, and for the
    /// first window of an app whose windows all come and go, such as a desktop
    /// shell with a panel on each monitor. It needs [`Capability::Hide`]. A host
    /// program that draws the surfaces of an app reads the wish itself.
    pub visible: bool,
    /// Whether the window starts maximized. The web ignores it.
    pub maximized: bool,
    /// Whether the window starts covering the whole screen it opens on. The
    /// web ignores it.
    pub fullscreen: bool,
    /// Whether the window system draws its own decorations around the
    /// window, which is the default.
    ///
    /// An application that draws its own title bar turns this off and starts
    /// moves and resizes itself through the window commands.
    pub decorations: bool,
    /// Whether the user can resize the window, which is the default.
    pub resizable: bool,
    /// The name the window system reports for the application.
    ///
    /// On Wayland this is the `xdg_toplevel` app id, and on X11 both parts of
    /// the WM_CLASS, so a desktop can match the window to a `.desktop` entry.
    /// On the other platforms the setting has no effect.
    pub app_id: Option<String>,
    /// The window's icon, which [`set_icon`] changes while it is open.
    ///
    /// On Wayland the desktop takes the icon from the desktop file that
    /// [`app_id`](Self::app_id) names, except where the compositor shows an icon
    /// for each window. On macOS and the web the window has no icon, so the setting
    /// has no effect there.
    pub icon: Option<Image>,
    /// The color the renderer fills the surface with before it draws.
    ///
    /// The default is the theme's window color.
    ///
    /// A surface with the role [`Layer`](SurfaceRole::Layer) or
    /// [`Popup`](SurfaceRole::Popup) lets what is behind it through where this is a
    /// translucent literal, such as [`Color::TRANSPARENT`]. An ordinary window needs an
    /// opaque color, and does not open with a translucent literal. It lets what is
    /// behind it through with [`transparent`](Self::transparent).
    pub clear_color: ColorValue,
    /// Whether what is behind an ordinary window shows wherever its content leaves room
    /// or is translucent. The default is `false`.
    ///
    /// With [`Capability::Transparency`] the window starts out empty in place of the
    /// [`clear_color`](Self::clear_color). Elsewhere it opens with that color, so choose
    /// one that suits the content. The window keeps what it opened with.
    ///
    /// It changes nothing for a surface with the role [`Layer`](SurfaceRole::Layer) or
    /// [`Popup`](SurfaceRole::Popup). Give that a translucent literal as its
    /// `clear_color`.
    pub transparent: bool,
    /// What the window is for.
    pub role: SurfaceRole,
}

impl WindowAttributes {
    /// Returns the default attributes: a decorated, resizable window of 1024
    /// by 768 logical pixels without a title.
    pub fn new() -> WindowAttributes {
        WindowAttributes::default()
    }

    /// Returns these attributes with the title set to `title`.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Returns these attributes with the initial content size set to `size`.
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// Returns these attributes with the smallest content size set to `size`.
    pub fn min_size(mut self, size: Size) -> Self {
        self.min_size = Some(size);
        self
    }

    /// Returns these attributes with the largest content size set to `size`.
    pub fn max_size(mut self, size: Size) -> Self {
        self.max_size = Some(size);
        self
    }

    /// Returns these attributes with the window as large as its content, for as long
    /// as `fit` says.
    ///
    /// ```
    /// use smudge_core::geometry::Size;
    /// use smudge_core::window::{FitContent, WindowAttributes};
    ///
    /// // A question that grows with its text, up to a width of 480.
    /// let question = WindowAttributes::new()
    ///     .size(Size::new(480.0, 600.0))
    ///     .min_size(Size::new(240.0, 100.0))
    ///     .fit_content(FitContent::AtStart);
    /// ```
    pub fn fit_content(mut self, fit: FitContent) -> Self {
        self.fit_content = Some(fit);
        self
    }

    /// Returns these attributes with the initial position set to `position`.
    pub fn position(mut self, position: Point) -> Self {
        self.position = Some(position);
        self
    }

    /// Returns these attributes with the window opening on the monitor
    /// `output`.
    pub fn output(mut self, output: OutputId) -> Self {
        self.output = Some(output);
        self
    }

    /// Returns these attributes with the window showing or not.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Returns these attributes with the window maximized at the start, or
    /// not.
    pub fn maximized(mut self, maximized: bool) -> Self {
        self.maximized = maximized;
        self
    }

    /// Returns these attributes with the window covering its screen at the
    /// start, or not.
    pub fn fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;
        self
    }

    /// Returns these attributes with the window system's decorations on or
    /// off.
    pub fn decorations(mut self, decorations: bool) -> Self {
        self.decorations = decorations;
        self
    }

    /// Returns these attributes with resizing by the user allowed or not.
    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Returns these attributes with the application's name set to `app_id`.
    pub fn app_id(mut self, app_id: impl Into<String>) -> Self {
        self.app_id = Some(app_id.into());
        self
    }

    /// Returns these attributes with the icon set to `icon`.
    pub fn icon(mut self, icon: Image) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Returns these attributes with the clear color set to `color`.
    pub fn clear_color(mut self, color: impl Into<ColorValue>) -> Self {
        self.clear_color = color.into();
        self
    }

    /// Returns these attributes with what is behind an ordinary window showing through
    /// it, or not.
    pub fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }

    /// Returns the color that the surface starts out with where the window system lets
    /// what is behind an ordinary window through or, with `shows_through` false, not.
    #[doc(hidden)]
    pub fn clears_with(&self, shows_through: bool) -> ColorValue {
        let is_window = matches!(self.role, SurfaceRole::Toplevel(_));
        if self.transparent && shows_through && is_window {
            Color::TRANSPARENT.into()
        } else {
            self.clear_color
        }
    }

    /// Returns these attributes with the role set to `role`.
    pub fn role(mut self, role: SurfaceRole) -> Self {
        self.role = role;
        self
    }

    /// Returns these attributes for a surface of a desktop shell that sits on
    /// its monitor as `layer` says.
    pub fn layer(self, layer: LayerAttributes) -> Self {
        self.role(SurfaceRole::Layer(layer))
    }
}

impl Default for WindowAttributes {
    fn default() -> WindowAttributes {
        WindowAttributes {
            title: String::new(),
            size: Size::new(1024.0, 768.0),
            min_size: None,
            max_size: None,
            fit_content: None,
            position: None,
            output: None,
            visible: true,
            maximized: false,
            fullscreen: false,
            decorations: true,
            resizable: true,
            app_id: None,
            icon: None,
            clear_color: ColorToken::WINDOW.into(),
            transparent: false,
            role: SurfaceRole::default(),
        }
    }
}

impl std::fmt::Debug for WindowAttributes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowAttributes")
            .field("title", &self.title)
            .field("size", &self.size)
            .field("min_size", &self.min_size)
            .field("max_size", &self.max_size)
            .field("fit_content", &self.fit_content)
            .field("position", &self.position)
            .field("output", &self.output)
            .field("visible", &self.visible)
            .field("maximized", &self.maximized)
            .field("fullscreen", &self.fullscreen)
            .field("decorations", &self.decorations)
            .field("resizable", &self.resizable)
            .field("app_id", &self.app_id)
            .field("icon", &self.icon.is_some())
            .field("clear_color", &self.clear_color)
            .field("transparent", &self.transparent)
            .field("role", &self.role)
            .finish()
    }
}

/// For how long a window is as large as its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FitContent {
    /// Until its first frame, which has the right size already. Then the user can
    /// resize it.
    AtStart,
    /// As long as it is open. Each time that the content wants another size the
    /// window takes it, also after the user resized it.
    Always,
}

/// What a surface is for, which decides what the window system makes of it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SurfaceRole {
    /// A window of its own. It needs [`Capability::Toplevel`].
    Toplevel(ToplevelKind),
    /// A popup beside the surface whose code opens it, such as a menu that
    /// extends past its window. It needs [`Capability::Popup`].
    Popup(PopupPlace),
    /// A surface of a desktop shell, such as a panel at the edge of a monitor.
    /// It needs [`Capability::LayerShell`].
    Layer(LayerAttributes),
}

impl Default for SurfaceRole {
    fn default() -> SurfaceRole {
        SurfaceRole::Toplevel(ToplevelKind::Normal)
    }
}

/// The kinds of windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ToplevelKind {
    /// An ordinary window.
    #[default]
    Normal,
    /// A dialog of the surface whose code opened it.
    Dialog {
        /// Whether the dialog has to be answered first: the surface that
        /// opened it takes no pointer and no keyboard input until the dialog
        /// is gone.
        modal: bool,
    },
    /// A window with tools that accompanies the others.
    Utility,
}

/// Something only some window systems can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Capability {
    /// Showing more than one window.
    SeveralWindows,
    /// Showing ordinary windows. Every window system can, except a Wayland
    /// compositor that only shows the surfaces of a desktop shell.
    Toplevel,
    /// Keeping a dialog above the window whose code opened it.
    DialogParent,
    /// Maximizing a window from code.
    Maximize,
    /// Minimizing a window from code.
    Minimize,
    /// Letting a window cover a whole screen from code. A window can start so
    /// without it.
    Fullscreen,
    /// Showing the window system's own menu for a window.
    WindowMenu,
    /// Choosing the monitor of a window that does not cover its screen.
    ///
    /// The answer is about windows like the first one of the app. A layer surface
    /// chooses its monitor in any app, so [`LayerShell`](Self::LayerShell) tells
    /// whether that is possible. An ordinary window on Wayland chooses only when it
    /// covers the screen, also where this is there because the app starts with a
    /// layer surface.
    OutputPlacement,
    /// Moving a window to a place on the desktop. X11, Windows and macOS have it.
    Position,
    /// Keeping a window above or below the others. Windows and macOS have it, and so
    /// do most window managers on X11.
    Level,
    /// Leaving a window out of the taskbar and the pager. Windows has it, and so do
    /// most window managers on X11.
    TaskbarExclusion,
    /// Showing a popup that extends past its window. Wayland, X11, Windows and macOS
    /// have it.
    Popup,
    /// Showing surfaces of a desktop shell. A Wayland compositor can offer them, and
    /// Linux has them on X11, where the window manager decides how much of
    /// [`LayerAttributes`](super::LayerAttributes) counts.
    LayerShell,
    /// Taking a window off the screen and showing it again.
    ///
    /// Wayland, X11, Windows and macOS have it.
    Hide,
    /// Letting clicks through parts of a window.
    InputRegion,
    /// Letting what is behind an ordinary window through. The surfaces of a desktop
    /// shell and popups can do so everywhere on Wayland, and on X11 with this.
    Transparency,
    /// Blurring what is behind a window. A compositor can take it back and offer it
    /// again while the app runs, for example to save power.
    BackgroundBlur,
    /// Composing text with an input method, as many languages need it. Without
    /// one, a field takes what the keys type. The web composes text too, but
    /// [`supports`](super::supports) knows nothing of it there.
    InputMethod,
    /// Tokens for the front: a program that the app starts comes to the front with
    /// one, and so does an ordinary window of the app that
    /// [`WindowHandle::focus`](super::WindowHandle::focus) asks it for. A Wayland
    /// compositor can offer them. Other window systems let a window ask for the front
    /// without one.
    Activate,
    /// Locking the session, with a surface of the app on each monitor. A Wayland
    /// compositor can offer it.
    SessionLock,
    /// Handing what is dragged to other apps, and to the other windows of this one.
    ///
    /// X11, Windows and macOS have it, and a Wayland compositor can offer it. Where it is
    /// missing, a drag stays in its window.
    DragOut,
    /// Letting another app refer to what is dragged, in place of a copy.
    ///
    /// X11 has it.
    DragLink,
    /// Telling the display which parts of a frame changed, so that one that is slow to
    /// reach or saves power takes only those. An app that runs on a bare display has it
    /// where the driver of the graphics card does.
    AtomicDamage,
}

impl std::fmt::Display for Capability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Capability::SeveralWindows => "showing more than one window",
            Capability::Toplevel => "showing an ordinary window",
            Capability::DialogParent => "keeping a dialog above its parent",
            Capability::Maximize => "maximizing a window",
            Capability::Minimize => "minimizing a window",
            Capability::Fullscreen => "covering a screen from code",
            Capability::WindowMenu => "showing the menu of a window",
            Capability::OutputPlacement => "placing a window on a monitor",
            Capability::Position => "placing a window from code",
            Capability::Level => "keeping a window above or below the others",
            Capability::TaskbarExclusion => "leaving a window out of the taskbar",
            Capability::Popup => "showing a popup outside of its window",
            Capability::LayerShell => "showing surfaces of a desktop shell",
            Capability::Hide => "hiding a window",
            Capability::InputRegion => "letting clicks through a window",
            Capability::Transparency => "showing what is behind a window",
            Capability::BackgroundBlur => "blurring what is behind a window",
            Capability::InputMethod => "composing text with an input method",
            Capability::Activate => "bringing windows to the front with tokens",
            Capability::SessionLock => "locking the session",
            Capability::DragOut => "dragging something out of the app",
            Capability::DragLink => "dragging a link to something",
            Capability::AtomicDamage => "telling the display what changed",
        })
    }
}

/// Why a surface has no window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SurfaceError {
    /// The window system cannot do what the attributes ask for.
    Unsupported(Capability),
    /// The window system refused the window.
    Refused,
    /// The window opened, and later nothing could be drawn to it anymore.
    Lost,
    /// The connection to the window system is gone.
    Disconnected,
}

impl std::fmt::Display for SurfaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SurfaceError::Unsupported(capability) => {
                write!(f, "the window system does not support {capability}")
            }
            SurfaceError::Refused => f.write_str("the window system refused the window"),
            SurfaceError::Lost => f.write_str("the window can no longer be drawn to"),
            SurfaceError::Disconnected => {
                f.write_str("the connection to the window system is gone")
            }
        }
    }
}

impl std::error::Error for SurfaceError {}

/// Where the window of a surface is in its life.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum SurfaceState {
    /// The window system has not shown the window yet.
    #[default]
    Opening,
    /// The window is there.
    Open,
    /// The window never opened, or its window system took it away for good.
    Failed(SurfaceError),
    /// The window was closed.
    Closed,
}

impl SurfaceState {
    /// Returns whether the window is gone or never came, which no later
    /// state follows.
    pub fn is_over(self) -> bool {
        matches!(self, SurfaceState::Failed(_) | SurfaceState::Closed)
    }
}
