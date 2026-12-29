//! Theme tokens for colors, corner radii and spacing.
//!
//! A style can name a theme token instead of a literal value. Colors and
//! radii resolve when a node paints. Spacing resolves when a node's layout
//! style is set and whenever a theme switch changes the spacing it uses.
//! [`Theme`] reads tokens from the computed stylesheet scope at one node.
//! The application sets tokens through stylesheets and follows the platform's
//! color scheme unless it chooses an override.
//!
//! ```
//! use smudge_core::geometry::Color;
//! use smudge_core::theme::{ColorToken, Theme};
//! use smudge_core::widget::panel;
//!
//! let card = panel().background(ColorToken::SURFACE);
//! let theme = Theme::light();
//! assert_eq!(theme.color(ColorToken::SURFACE), Color::WHITE);
//! ```

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::geometry::{Color, Corners, Size};
use crate::style::Length;

/// The color a missing token resolves to, so the mistake stays visible on
/// screen even in a release build.
const MISSING_COLOR: Color = Color::rgb(255, 0, 255);

/// The radius a missing token resolves to.
///
/// Unlike the color fallback it is not visible on screen, since it paints
/// square corners. The debug assertion is what reports a missing radius.
const MISSING_RADIUS: f32 = 0.0;

/// The name of a color in a [`Theme`].
///
/// A token is a name, not a value: the value comes from the theme that is
/// current when the node paints. The built-in constants name the tokens every
/// theme should define.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ColorToken(
    /// The token's name, which themes key their colors by.
    pub &'static str,
);

impl ColorToken {
    pub(crate) fn builtin(name: &str) -> bool {
        matches!(
            name,
            "surface"
                | "surface-hover"
                | "surface-pressed"
                | "surface-selected"
                | "text"
                | "text-muted"
                | "code-keyword"
                | "code-string"
                | "code-comment"
                | "code-function"
                | "code-type"
                | "code-number"
                | "chart-1"
                | "chart-2"
                | "chart-3"
                | "chart-4"
                | "chart-5"
                | "chart-6"
                | "chart-7"
                | "chart-8"
                | "diff-added"
                | "diff-removed"
                | "accent"
                | "accent-hover"
                | "accent-pressed"
                | "accent-text"
                | "border"
                | "link"
                | "focus-ring"
                | "backdrop"
                | "error"
                | "success"
                | "info"
                | "warning"
                | "success-surface"
                | "info-surface"
                | "warning-surface"
                | "error-surface"
                | "selection"
                | "window"
        )
    }

    /// The opaque color behind the window's content.
    pub const WINDOW: ColorToken = ColorToken("window");
    /// The color behind the content of a plain surface.
    pub const SURFACE: ColorToken = ColorToken("surface");
    /// The surface color while the pointer is over a control.
    pub const SURFACE_HOVER: ColorToken = ColorToken("surface-hover");
    /// The surface color while a press is held on a control.
    pub const SURFACE_PRESSED: ColorToken = ColorToken("surface-pressed");
    /// The surface color of a row or item the user has chosen, such as the
    /// picked row of a table.
    pub const SURFACE_SELECTED: ColorToken = ColorToken("surface-selected");
    /// The background behind selected text.
    pub const SELECTION: ColorToken = ColorToken("selection");
    /// The color of primary text.
    pub const TEXT: ColorToken = ColorToken("text");
    /// The color of secondary text, such as captions and placeholders.
    pub const TEXT_MUTED: ColorToken = ColorToken("text-muted");
    /// A reserved word in highlighted code.
    pub const CODE_KEYWORD: ColorToken = ColorToken("code-keyword");
    /// A string or character literal in highlighted code.
    pub const CODE_STRING: ColorToken = ColorToken("code-string");
    /// A comment in highlighted code.
    pub const CODE_COMMENT: ColorToken = ColorToken("code-comment");
    /// A function or method name in highlighted code.
    pub const CODE_FUNCTION: ColorToken = ColorToken("code-function");
    /// A type name in highlighted code.
    pub const CODE_TYPE: ColorToken = ColorToken("code-type");
    /// A numeric literal in highlighted code.
    pub const CODE_NUMBER: ColorToken = ColorToken("code-number");
    /// The background of a source line added by a diff.
    pub const DIFF_ADDED: ColorToken = ColorToken("diff-added");
    /// The background of a source line removed by a diff.
    pub const DIFF_REMOVED: ColorToken = ColorToken("diff-removed");
    /// The color of interactive accents, such as a primary button.
    pub const ACCENT: ColorToken = ColorToken("accent");
    /// The accent color while the pointer is over a control that uses it.
    pub const ACCENT_HOVER: ColorToken = ColorToken("accent-hover");
    /// The accent color while a press is held on a control that uses it.
    pub const ACCENT_PRESSED: ColorToken = ColorToken("accent-pressed");
    /// The color of text painted over [`ColorToken::ACCENT`].
    pub const ACCENT_TEXT: ColorToken = ColorToken("accent-text");
    /// The color of borders around controls.
    pub const BORDER: ColorToken = ColorToken("border");
    /// The color of the text and underline of a hyperlink.
    pub const LINK: ColorToken = ColorToken("link");
    /// The color of the ring around the keyboard-focused control.
    pub const FOCUS_RING: ColorToken = ColorToken("focus-ring");
    /// The translucent color that dims the window behind a modal dialog.
    pub const BACKDROP: ColorToken = ColorToken("backdrop");
    /// The color that marks a value the app rejects, as the border of an
    /// invalid field, and the border of a toast that reports a failure.
    pub const ERROR: ColorToken = ColorToken("error");
    /// The color of the border of a toast that reports a success.
    pub const SUCCESS: ColorToken = ColorToken("success");
    /// The color of the border of a toast that reports something to know.
    pub const INFO: ColorToken = ColorToken("info");
    /// The color of the border of a toast that reports a risk.
    pub const WARNING: ColorToken = ColorToken("warning");
    /// The background for content that reports a success, such as a toast of
    /// that kind. Text in the `TEXT` color keeps its contrast on it.
    pub const SUCCESS_SURFACE: ColorToken = ColorToken("success-surface");
    /// The background for content that reports something to know, such as a
    /// toast of that kind. Text in the `TEXT` color keeps its contrast on it.
    pub const INFO_SURFACE: ColorToken = ColorToken("info-surface");
    /// The background for content that reports a risk, such as a toast of
    /// that kind. Text in the `TEXT` color keeps its contrast on it.
    pub const WARNING_SURFACE: ColorToken = ColorToken("warning-surface");
    /// The background for content that reports a failure, such as a toast of
    /// that kind. Text in the `TEXT` color keeps its contrast on it.
    pub const ERROR_SURFACE: ColorToken = ColorToken("error-surface");
}

/// Whether the system would rather show light or dark colors.
///
/// The application override takes precedence over the platform report.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ColorScheme {
    /// The system prefers light colors.
    Light,
    /// The system prefers dark colors.
    Dark,
}

/// The name of a corner radius in a [`Theme`].
///
/// A token is a name, not a value: the value comes from the theme that is
/// current when the node paints.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RadiusToken(
    /// The token's name, which themes key their radii by.
    pub &'static str,
);

impl RadiusToken {
    pub(crate) fn builtin(name: &str) -> bool {
        matches!(name, "radius-small" | "radius-medium" | "radius-large")
    }

    /// A small radius, for chips and small controls.
    pub const SMALL: RadiusToken = RadiusToken("radius-small");
    /// A medium radius, for buttons and input fields.
    pub const MEDIUM: RadiusToken = RadiusToken("radius-medium");
    /// A large radius, for cards and dialogs.
    pub const LARGE: RadiusToken = RadiusToken("radius-large");
}

/// A color that is either a literal or a named theme token.
///
/// A literal paints the same under every theme. A token resolves against the
/// theme that is current when the node paints, so switching the theme
/// repaints it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ColorValue {
    /// A fixed color.
    Literal(Color),
    /// A color looked up in the current theme.
    Token(ColorToken),
}

impl From<Color> for ColorValue {
    fn from(color: Color) -> ColorValue {
        ColorValue::Literal(color)
    }
}

impl From<ColorToken> for ColorValue {
    fn from(token: ColorToken) -> ColorValue {
        ColorValue::Token(token)
    }
}

impl ColorValue {
    pub(crate) fn provisional(self, theme: &Theme) -> Color {
        match self {
            Self::Literal(value) => value,
            Self::Token(token) => theme.lookup_color(token, false),
        }
    }

    pub(crate) fn unresolved(self, provisional: Color, theme: &Theme) -> bool {
        cfg!(debug_assertions)
            && provisional == MISSING_COLOR
            && matches!(self, Self::Token(token) if theme.try_color(token).is_none())
    }

    /// Resolves the value to a color.
    ///
    /// A literal is itself. A token is looked up in `theme`.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when the theme does not define the token.
    /// A release build falls back to magenta, which shows the mistake on
    /// screen.
    pub fn resolve(&self, theme: &Theme) -> Color {
        match self {
            ColorValue::Literal(color) => *color,
            ColorValue::Token(token) => theme.color(*token),
        }
    }
}

/// A corner radius that is either a literal or a named theme token.
///
/// A literal is the same under every theme. A token resolves against the
/// theme that is current when the node paints, so switching the theme
/// repaints it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum RadiusValue {
    /// A fixed radius in logical pixels.
    Literal(f32),
    /// A radius looked up in the current theme.
    Token(RadiusToken),
}

impl From<f32> for RadiusValue {
    fn from(radius: f32) -> RadiusValue {
        RadiusValue::Literal(radius)
    }
}

impl From<RadiusToken> for RadiusValue {
    fn from(token: RadiusToken) -> RadiusValue {
        RadiusValue::Token(token)
    }
}

impl Default for RadiusValue {
    /// A radius of zero, which gives square corners.
    fn default() -> RadiusValue {
        RadiusValue::Literal(0.0)
    }
}

impl RadiusValue {
    /// Resolves the value to a radius in logical pixels.
    ///
    /// A literal is itself. A token is looked up in `theme`.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when the theme does not define the token.
    /// A release build falls back to zero, which gives square corners.
    pub fn resolve(&self, theme: &Theme) -> f32 {
        match self {
            RadiusValue::Literal(radius) => *radius,
            RadiusValue::Token(token) => theme.radius(*token),
        }
    }
}

/// The radius of each corner of a box, each a literal or a theme token.
///
/// [`CornerRadii::all`] rounds every corner alike, and the default is square
/// all round. A [`Corners`] of literal radii converts into one, and so does
/// a single radius, an [`f32`], a [`RadiusToken`] or a [`RadiusValue`], which
/// rounds every corner.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct CornerRadii {
    /// The radius of the top left corner.
    pub top_left: RadiusValue,
    /// The radius of the top right corner.
    pub top_right: RadiusValue,
    /// The radius of the bottom right corner.
    pub bottom_right: RadiusValue,
    /// The radius of the bottom left corner.
    pub bottom_left: RadiusValue,
}

impl CornerRadii {
    /// Every corner rounded by `radius`.
    pub fn all(radius: impl Into<RadiusValue>) -> CornerRadii {
        let radius = radius.into();
        CornerRadii {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    /// Resolves every corner to a radius in logical pixels, as
    /// [`RadiusValue::resolve`] resolves one.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when the theme does not define a token one of
    /// the corners names. A release build gives that corner zero, which
    /// makes it square.
    pub fn resolve(&self, theme: &Theme) -> Corners {
        Corners {
            top_left: self.top_left.resolve(theme),
            top_right: self.top_right.resolve(theme),
            bottom_right: self.bottom_right.resolve(theme),
            bottom_left: self.bottom_left.resolve(theme),
        }
    }
}

impl From<RadiusValue> for CornerRadii {
    fn from(radius: RadiusValue) -> CornerRadii {
        CornerRadii::all(radius)
    }
}

impl From<f32> for CornerRadii {
    fn from(radius: f32) -> CornerRadii {
        CornerRadii::all(radius)
    }
}

impl From<RadiusToken> for CornerRadii {
    fn from(token: RadiusToken) -> CornerRadii {
        CornerRadii::all(token)
    }
}

impl From<Corners> for CornerRadii {
    fn from(radius: Corners) -> CornerRadii {
        CornerRadii {
            top_left: radius.top_left.into(),
            top_right: radius.top_right.into(),
            bottom_right: radius.bottom_right.into(),
            bottom_left: radius.bottom_left.into(),
        }
    }
}

/// Radii with either physical corner names or block/inline logical names.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum CornerValues {
    /// The physical top-left, top-right, bottom-right and bottom-left.
    Physical(CornerRadii),
    /// The four logical corners, named in block, then inline order.
    Logical {
        /// Top inline start.
        start_start: RadiusValue,
        /// Top inline end.
        start_end: RadiusValue,
        /// Bottom inline start.
        end_start: RadiusValue,
        /// Bottom inline end.
        end_end: RadiusValue,
    },
}

impl Default for CornerValues {
    fn default() -> Self {
        Self::Physical(CornerRadii::default())
    }
}

impl CornerValues {
    /// Makes every corner the same, independently of writing direction.
    pub fn all(radius: impl Into<RadiusValue>) -> Self {
        Self::Physical(CornerRadii::all(radius))
    }

    /// Projects the corner names into physical space without resolving tokens.
    pub fn physical(self, direction: crate::style::WritingDirection) -> CornerRadii {
        use crate::style::WritingDirection;
        match self {
            Self::Physical(radii) => radii,
            Self::Logical {
                start_start,
                start_end,
                end_start,
                end_end,
            } => match direction {
                WritingDirection::LeftToRight => CornerRadii {
                    top_left: start_start,
                    top_right: start_end,
                    bottom_left: end_start,
                    bottom_right: end_end,
                },
                WritingDirection::RightToLeft => CornerRadii {
                    top_left: start_end,
                    top_right: start_start,
                    bottom_left: end_end,
                    bottom_right: end_start,
                },
            },
        }
    }

    /// Produces the physical corners in logical pixels for this node.
    pub fn resolve(self, direction: crate::style::WritingDirection, theme: &Theme) -> Corners {
        self.physical(direction).resolve(theme)
    }
}

impl From<CornerRadii> for CornerValues {
    fn from(radii: CornerRadii) -> Self {
        Self::Physical(radii)
    }
}

impl From<Corners> for CornerValues {
    fn from(radii: Corners) -> Self {
        Self::Physical(radii.into())
    }
}

impl From<RadiusValue> for CornerValues {
    fn from(radius: RadiusValue) -> Self {
        Self::all(radius)
    }
}

impl From<RadiusToken> for CornerValues {
    fn from(radius: RadiusToken) -> Self {
        Self::all(radius)
    }
}

impl From<f32> for CornerValues {
    fn from(radius: f32) -> Self {
        Self::all(radius)
    }
}

/// The name of a spacing value in a [`Theme`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SpaceToken(
    /// The token's name, which themes key their spacing values by.
    pub &'static str,
);

impl SpaceToken {
    pub(crate) fn builtin(name: &str) -> bool {
        matches!(name, "space-small" | "space-medium" | "space-large")
    }

    /// A small space. The built-in themes use four logical pixels.
    pub const SMALL: SpaceToken = SpaceToken("space-small");
    /// A medium space. The built-in themes use eight logical pixels.
    pub const MEDIUM: SpaceToken = SpaceToken("space-medium");
    /// A large space. The built-in themes use twelve logical pixels.
    pub const LARGE: SpaceToken = SpaceToken("space-large");
}

/// A literal length or a spacing token resolved against the current theme.
///
/// Layout uses zero for an undefined token. This allows an element to name a
/// custom token before the application installs the theme that defines it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LengthValue {
    /// A length that does not depend on the theme.
    Literal(Length),
    /// A spacing value looked up in the current theme.
    Token(SpaceToken),
}

impl From<Length> for LengthValue {
    fn from(length: Length) -> LengthValue {
        LengthValue::Literal(length)
    }
}

impl From<SpaceToken> for LengthValue {
    fn from(token: SpaceToken) -> LengthValue {
        LengthValue::Token(token)
    }
}

impl LengthValue {
    /// Resolves a literal to itself and a token to a length in logical pixels.
    /// An undefined token resolves to zero.
    pub fn resolve(&self, theme: &Theme) -> Length {
        match *self {
            LengthValue::Literal(length) => length,
            LengthValue::Token(token) => Length::px(theme.space(token)),
        }
    }
}

/// Horizontal and vertical spacing, each a literal length or a theme token.
///
/// ```
/// use smudge_core::style::px;
/// use smudge_core::theme::{SpaceToken, Spacing};
/// use smudge_core::widget::panel;
///
/// let card = panel().padding_xy(Spacing::xy(SpaceToken::MEDIUM, px(6.0)));
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Spacing {
    /// The horizontal spacing.
    pub width: LengthValue,
    /// The vertical spacing.
    pub height: LengthValue,
}

impl Spacing {
    /// Uses the same spacing on both axes.
    pub fn all(value: impl Into<LengthValue>) -> Spacing {
        let value = value.into();
        Spacing::xy(value, value)
    }

    /// Specifies horizontal and vertical spacing separately.
    pub fn xy(width: impl Into<LengthValue>, height: impl Into<LengthValue>) -> Spacing {
        Spacing {
            width: width.into(),
            height: height.into(),
        }
    }
}

impl From<Size> for Spacing {
    fn from(size: Size) -> Spacing {
        Spacing::xy(Length::px(size.width), Length::px(size.height))
    }
}

impl From<f32> for Spacing {
    fn from(pixels: f32) -> Spacing {
        Spacing::all(Length::px(pixels))
    }
}

impl From<SpaceToken> for Spacing {
    fn from(token: SpaceToken) -> Spacing {
        Spacing::all(token)
    }
}

impl From<Length> for Spacing {
    fn from(length: Length) -> Spacing {
        Spacing::all(length)
    }
}

/// A view of the computed stylesheet tokens at one node.
#[derive(Debug)]
pub struct Theme {
    scope: Rc<Scope>,
    current: Color,
    consulted: Cell<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scope {
    /// The same scope without desktop overrides. Rust lookups consult it
    /// only after a failed interpretation. CSS keeps its ordinary winners.
    pub(crate) app: Option<Rc<Scope>>,
    pub(crate) raw: HashMap<Rc<str>, Option<Rc<str>>>,
    pub(crate) system_colors: (Color, Color),
    pub(crate) contextual_raw: bool,
    /// Canonicalizing a typed color erases its `currentColor` expression.
    /// Keep that dependency through substitutions and inherited scopes.
    pub(crate) text_tokens: HashMap<Rc<str>, crate::stylesheet::Ink>,
    pub(crate) colors: HashMap<Rc<str>, Color>,
    pub(crate) radii: HashMap<Rc<str>, f32>,
    pub(crate) spaces: HashMap<Rc<str>, f32>,
}

impl Clone for Theme {
    fn clone(&self) -> Self {
        Self {
            scope: Rc::clone(&self.scope),
            current: self.current,
            consulted: Cell::new(false),
        }
    }
}

impl PartialEq for Theme {
    fn eq(&self, other: &Theme) -> bool {
        self.current == other.current
            && (Rc::ptr_eq(&self.scope, &other.scope) || self.scope == other.scope)
    }
}

impl Theme {
    pub(crate) fn scope(&self) -> &Scope {
        &self.scope
    }

    pub(crate) fn into_scope(self) -> Rc<Scope> {
        self.scope
    }

    pub(crate) fn from_scope(scope: Rc<Scope>) -> Self {
        Self {
            scope,
            current: Color::BLACK,
            consulted: Cell::new(false),
        }
    }

    pub(crate) fn set_current(&mut self, color: Color) {
        if self.scope.contextual_raw {
            self.current = color;
        }
    }

    /// The default stylesheet's light palette.
    pub fn light() -> Self {
        crate::stylesheet::default_palette(ColorScheme::Light, None, false)
    }

    /// The default stylesheet's dark palette.
    pub fn dark() -> Self {
        crate::stylesheet::default_palette(ColorScheme::Dark, None, false)
    }

    /// Iterates the names and values of resolved color tokens.
    pub fn colors(&self) -> impl Iterator<Item = (&str, Color)> {
        self.consulted.set(true);
        self.scope
            .colors
            .iter()
            .map(|(name, &value)| (name.as_ref(), value))
    }

    /// Iterates the names and values of resolved corner-radius tokens.
    pub fn radii(&self) -> impl Iterator<Item = (&str, f32)> {
        self.consulted.set(true);
        self.scope
            .radii
            .iter()
            .map(|(name, &value)| (name.as_ref(), value))
    }

    /// Iterates the names and values of resolved spacing tokens.
    pub fn spaces(&self) -> impl Iterator<Item = (&str, f32)> {
        self.consulted.set(true);
        self.scope
            .spaces
            .iter()
            .map(|(name, &value)| (name.as_ref(), value))
    }

    /// Iterates computed CSS variables that have a value in this scope.
    /// Names omit the leading `--`, as Rust token names do.
    pub fn custom_properties(&self) -> impl Iterator<Item = (&str, &str)> {
        self.consulted.set(true);
        self.scope
            .raw
            .iter()
            .filter_map(|(name, value)| Some((name.strip_prefix("--")?, value.as_deref()?)))
    }

    /// Returns the color `token` resolves to. A CSS-only custom property
    /// is interpreted as a color at this node, using its current text
    /// color and the system colors, just as a CSS color property would.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when the theme does not define the token. A
    /// release build falls back to magenta, which shows the mistake on
    /// screen.
    pub fn color(&self, token: ColorToken) -> Color {
        self.lookup_color(token, true)
    }

    pub(crate) fn lookup_color(&self, token: ColorToken, required: bool) -> Color {
        self.try_color(token).unwrap_or_else(|| {
            debug_assert!(
                !required,
                "the theme defines no color token named {:?}",
                token.0
            );
            MISSING_COLOR
        })
    }

    pub(crate) fn try_color(&self, token: ColorToken) -> Option<Color> {
        self.consulted.set(true);
        if let Some(&color) = self.scope.colors.get(token.0) {
            return Some(color);
        }
        let (accent, accent_text) = self.scope.system_colors;
        self.typed_raw(token.0, |raw| {
            crate::stylesheet::token_color(raw, self.current, accent, accent_text).ok()
        })
    }

    /// Returns the radius in logical pixels that `token` resolves to.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when the theme does not define the token. A
    /// release build falls back to zero, which gives square corners.
    pub fn radius(&self, token: RadiusToken) -> f32 {
        self.lookup_radius(token, true)
    }

    pub(crate) fn lookup_radius(&self, token: RadiusToken, required: bool) -> f32 {
        self.consulted.set(true);
        match self.scope.radii.get(token.0) {
            Some(radius) => *radius,
            None => {
                if let Some(radius) =
                    self.typed_raw(token.0, |raw| crate::stylesheet::token_length(raw).ok())
                {
                    return radius;
                }
                debug_assert!(
                    !required,
                    "the theme defines no radius token named {:?}",
                    token.0
                );
                MISSING_RADIUS
            }
        }
    }

    /// Returns the spacing in logical pixels that `token` resolves to.
    ///
    /// An undefined token resolves to zero, since an application may install
    /// its custom theme after mounting. A lookup during paint registers the
    /// node for repaint when the theme changes.
    pub fn space(&self, token: SpaceToken) -> f32 {
        self.consulted.set(true);
        self.scope
            .spaces
            .get(token.0)
            .copied()
            .or_else(|| self.typed_raw(token.0, |raw| crate::stylesheet::token_length(raw).ok()))
            .unwrap_or(0.0)
    }

    pub(crate) fn typed_raw<T>(&self, name: &str, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
        let key = format!("--{name}");
        let read = |scope: &Scope| parse(scope.raw.get(key.as_str())?.as_deref()?);
        read(&self.scope).or_else(|| read(self.scope.app.as_deref()?))
    }

    /// Clears the consultation flag, before a widget paints.
    pub(crate) fn reset_consulted(&self) {
        self.consulted.set(false);
    }

    /// Returns whether a token lookup ran since the flag was last cleared.
    pub(crate) fn consulted(&self) -> bool {
        self.consulted.get()
    }
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
