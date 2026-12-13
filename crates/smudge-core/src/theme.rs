//! Theme tokens for colors, corner radii and spacing.
//!
//! A style can name a theme token instead of a literal value. Colors and
//! radii resolve when a node paints. Spacing resolves when a node's layout
//! style is set and whenever a theme switch changes the spacing it uses.
//! [`Theme`] holds the values the tokens resolve against; an application
//! picks the built-in light or dark theme with [`Theme::light`] and
//! [`Theme::dark`], or fills one of its own.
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
    /// The color behind the content of a plain surface.
    pub const SURFACE: ColorToken = ColorToken("surface");
    /// The surface color while the pointer is over a control.
    pub const SURFACE_HOVER: ColorToken = ColorToken("surface_hover");
    /// The surface color while a press is held on a control.
    pub const SURFACE_PRESSED: ColorToken = ColorToken("surface_pressed");
    /// The surface color of a row or item the user has chosen, such as the
    /// picked row of a table.
    pub const SURFACE_SELECTED: ColorToken = ColorToken("surface_selected");
    /// The color of primary text.
    pub const TEXT: ColorToken = ColorToken("text");
    /// The color of secondary text, such as captions and placeholders.
    pub const TEXT_MUTED: ColorToken = ColorToken("text_muted");
    /// A reserved word in highlighted code.
    pub const CODE_KEYWORD: ColorToken = ColorToken("code_keyword");
    /// A string or character literal in highlighted code.
    pub const CODE_STRING: ColorToken = ColorToken("code_string");
    /// A comment in highlighted code.
    pub const CODE_COMMENT: ColorToken = ColorToken("code_comment");
    /// A function or method name in highlighted code.
    pub const CODE_FUNCTION: ColorToken = ColorToken("code_function");
    /// A type name in highlighted code.
    pub const CODE_TYPE: ColorToken = ColorToken("code_type");
    /// A numeric literal in highlighted code.
    pub const CODE_NUMBER: ColorToken = ColorToken("code_number");
    /// The background of a source line added by a diff.
    pub const DIFF_ADDED: ColorToken = ColorToken("diff_added");
    /// The background of a source line removed by a diff.
    pub const DIFF_REMOVED: ColorToken = ColorToken("diff_removed");
    /// The color of interactive accents, such as a primary button.
    pub const ACCENT: ColorToken = ColorToken("accent");
    /// The accent color while the pointer is over a control that uses it.
    pub const ACCENT_HOVER: ColorToken = ColorToken("accent_hover");
    /// The accent color while a press is held on a control that uses it.
    pub const ACCENT_PRESSED: ColorToken = ColorToken("accent_pressed");
    /// The color of text painted over [`ColorToken::ACCENT`].
    pub const ACCENT_TEXT: ColorToken = ColorToken("accent_text");
    /// The color of borders around controls.
    pub const BORDER: ColorToken = ColorToken("border");
    /// The color of the text and underline of a hyperlink.
    pub const LINK: ColorToken = ColorToken("link");
    /// The color of the ring around the keyboard-focused control.
    pub const FOCUS_RING: ColorToken = ColorToken("focus_ring");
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
    pub const SUCCESS_SURFACE: ColorToken = ColorToken("success_surface");
    /// The background for content that reports something to know, such as a
    /// toast of that kind. Text in the `TEXT` color keeps its contrast on it.
    pub const INFO_SURFACE: ColorToken = ColorToken("info_surface");
    /// The background for content that reports a risk, such as a toast of
    /// that kind. Text in the `TEXT` color keeps its contrast on it.
    pub const WARNING_SURFACE: ColorToken = ColorToken("warning_surface");
    /// The background for content that reports a failure, such as a toast of
    /// that kind. Text in the `TEXT` color keeps its contrast on it.
    pub const ERROR_SURFACE: ColorToken = ColorToken("error_surface");
}

/// Whether the system would rather show light or dark colors.
///
/// The desktop reports it; [`App::follow_color_scheme`](crate::app::App::follow_color_scheme)
/// switches the app's theme when it changes.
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
    /// A small radius, for chips and small controls.
    pub const SMALL: RadiusToken = RadiusToken("small");
    /// A medium radius, for buttons and input fields.
    pub const MEDIUM: RadiusToken = RadiusToken("medium");
    /// A large radius, for cards and dialogs.
    pub const LARGE: RadiusToken = RadiusToken("large");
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
    /// A small space. The built-in themes use four logical pixels.
    pub const SMALL: SpaceToken = SpaceToken("space_small");
    /// A medium space. The built-in themes use eight logical pixels.
    pub const MEDIUM: SpaceToken = SpaceToken("space_medium");
    /// A large space. The built-in themes use twelve logical pixels.
    pub const LARGE: SpaceToken = SpaceToken("space_large");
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

/// The values that theme tokens resolve against.
///
/// The maps are keyed by the token names, so an application can add its own
/// tokens by inserting under names of its own. Built-in themes come from
/// [`Theme::light`] and [`Theme::dark`].
pub struct Theme {
    /// The colors, keyed by [`ColorToken`] name.
    pub colors: HashMap<&'static str, Color>,
    /// The corner radii in logical pixels, keyed by [`RadiusToken`] name.
    pub radii: HashMap<&'static str, f32>,
    /// The spacing values in logical pixels, keyed by [`SpaceToken`] name.
    pub space: HashMap<&'static str, f32>,
    /// Whether a token lookup ran since the flag was last cleared. The paint
    /// pass clears it before a widget paints and reads it after, so a node is
    /// repainted on a theme switch exactly when its paint consults the theme.
    consulted: Cell<bool>,
}

impl Clone for Theme {
    fn clone(&self) -> Theme {
        // The clone has not been consulted; only the theme a widget paints
        // with earns the flag.
        Theme {
            colors: self.colors.clone(),
            radii: self.radii.clone(),
            space: self.space.clone(),
            consulted: Cell::new(false),
        }
    }
}

impl PartialEq for Theme {
    fn eq(&self, other: &Theme) -> bool {
        // Consultation says how the theme was used, not what it holds, so a
        // theme switch ignores it.
        self.colors == other.colors && self.radii == other.radii && self.space == other.space
    }
}

impl std::fmt::Debug for Theme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Theme")
            .field("colors", &self.colors)
            .field("radii", &self.radii)
            .field("space", &self.space)
            .finish()
    }
}

impl Theme {
    /// A light theme that defines every built-in token.
    ///
    /// ```
    /// use smudge_core::theme::{ColorToken, Theme};
    ///
    /// let theme = Theme::light();
    /// let surface = theme.color(ColorToken::SURFACE);
    /// assert!(surface.is_opaque());
    /// ```
    pub fn light() -> Theme {
        Theme::new(
            [
                (ColorToken::SURFACE, Color::WHITE),
                (ColorToken::SURFACE_HOVER, Color::rgb(240, 240, 240)),
                (ColorToken::SURFACE_PRESSED, Color::rgb(224, 224, 224)),
                (ColorToken::SURFACE_SELECTED, Color::rgb(204, 229, 255)),
                (ColorToken::TEXT, Color::rgb(26, 26, 26)),
                (ColorToken::TEXT_MUTED, Color::rgb(102, 102, 102)),
                (ColorToken::CODE_KEYWORD, Color::rgb(119, 29, 105)),
                (ColorToken::CODE_STRING, Color::rgb(25, 92, 57)),
                (ColorToken::CODE_COMMENT, Color::rgb(85, 96, 101)),
                (ColorToken::CODE_FUNCTION, Color::rgb(9, 71, 145)),
                (ColorToken::CODE_TYPE, Color::rgb(25, 84, 100)),
                (ColorToken::CODE_NUMBER, Color::rgb(137, 55, 17)),
                (ColorToken::DIFF_ADDED, Color::rgb(222, 244, 226)),
                (ColorToken::DIFF_REMOVED, Color::rgb(252, 229, 230)),
                (ColorToken::ACCENT, Color::rgb(0, 95, 204)),
                (ColorToken::ACCENT_HOVER, Color::rgb(0, 84, 181)),
                (ColorToken::ACCENT_PRESSED, Color::rgb(0, 71, 153)),
                (ColorToken::ACCENT_TEXT, Color::WHITE),
                (ColorToken::BORDER, Color::rgb(204, 204, 204)),
                (ColorToken::LINK, Color::rgb(11, 87, 208)),
                (ColorToken::FOCUS_RING, Color::rgb(0, 120, 215)),
                (ColorToken::BACKDROP, Color::rgba(0, 0, 0, 100)),
                (ColorToken::ERROR, Color::rgb(196, 30, 58)),
                (ColorToken::SUCCESS, Color::rgb(22, 163, 74)),
                (ColorToken::INFO, Color::rgb(2, 132, 199)),
                (ColorToken::WARNING, Color::rgb(217, 119, 6)),
                (ColorToken::SUCCESS_SURFACE, Color::rgb(227, 244, 233)),
                (ColorToken::INFO_SURFACE, Color::rgb(225, 240, 248)),
                (ColorToken::WARNING_SURFACE, Color::rgb(250, 239, 225)),
                (ColorToken::ERROR_SURFACE, Color::rgb(248, 228, 231)),
            ],
            [
                (RadiusToken::SMALL, 2.0),
                (RadiusToken::MEDIUM, 4.0),
                (RadiusToken::LARGE, 8.0),
            ],
        )
    }

    /// A dark theme that defines every built-in token.
    pub fn dark() -> Theme {
        Theme::new(
            [
                (ColorToken::SURFACE, Color::rgb(30, 30, 30)),
                (ColorToken::SURFACE_HOVER, Color::rgb(42, 42, 42)),
                (ColorToken::SURFACE_PRESSED, Color::rgb(56, 56, 56)),
                (ColorToken::SURFACE_SELECTED, Color::rgb(28, 60, 94)),
                (ColorToken::TEXT, Color::rgb(240, 240, 240)),
                (ColorToken::TEXT_MUTED, Color::rgb(153, 153, 153)),
                (ColorToken::CODE_KEYWORD, Color::rgb(238, 145, 221)),
                (ColorToken::CODE_STRING, Color::rgb(156, 215, 157)),
                (ColorToken::CODE_COMMENT, Color::rgb(165, 183, 190)),
                (ColorToken::CODE_FUNCTION, Color::rgb(143, 197, 251)),
                (ColorToken::CODE_TYPE, Color::rgb(126, 215, 222)),
                (ColorToken::CODE_NUMBER, Color::rgb(242, 179, 119)),
                (ColorToken::DIFF_ADDED, Color::rgb(31, 57, 39)),
                (ColorToken::DIFF_REMOVED, Color::rgb(64, 37, 42)),
                (ColorToken::ACCENT, Color::rgb(77, 163, 255)),
                (ColorToken::ACCENT_HOVER, Color::rgb(110, 180, 255)),
                (ColorToken::ACCENT_PRESSED, Color::rgb(140, 196, 255)),
                (ColorToken::ACCENT_TEXT, Color::rgb(11, 11, 11)),
                (ColorToken::BORDER, Color::rgb(68, 68, 68)),
                (ColorToken::LINK, Color::rgb(138, 180, 248)),
                (ColorToken::FOCUS_RING, Color::rgb(77, 163, 255)),
                (ColorToken::BACKDROP, Color::rgba(0, 0, 0, 150)),
                (ColorToken::ERROR, Color::rgb(255, 107, 120)),
                (ColorToken::SUCCESS, Color::rgb(74, 222, 128)),
                (ColorToken::INFO, Color::rgb(56, 189, 248)),
                (ColorToken::WARNING, Color::rgb(251, 191, 36)),
                (ColorToken::SUCCESS_SURFACE, Color::rgb(37, 61, 46)),
                (ColorToken::INFO_SURFACE, Color::rgb(34, 55, 65)),
                (ColorToken::WARNING_SURFACE, Color::rgb(65, 56, 31)),
                (ColorToken::ERROR_SURFACE, Color::rgb(66, 42, 44)),
            ],
            [
                (RadiusToken::SMALL, 2.0),
                (RadiusToken::MEDIUM, 4.0),
                (RadiusToken::LARGE, 8.0),
            ],
        )
    }

    /// Builds a theme with the given colors and radii and the default spacing values.
    fn new<const C: usize, const R: usize>(
        colors: [(ColorToken, Color); C],
        radii: [(RadiusToken, f32); R],
    ) -> Theme {
        Theme {
            colors: colors
                .into_iter()
                .map(|(token, color)| (token.0, color))
                .collect(),
            radii: radii
                .into_iter()
                .map(|(token, radius)| (token.0, radius))
                .collect(),
            space: HashMap::from([
                (SpaceToken::SMALL.0, 4.0),
                (SpaceToken::MEDIUM.0, 8.0),
                (SpaceToken::LARGE.0, 12.0),
            ]),
            consulted: Cell::new(false),
        }
    }

    /// Returns the color `token` resolves to.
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
        self.consulted.set(true);
        match self.colors.get(token.0) {
            Some(color) => *color,
            None => {
                debug_assert!(
                    !required,
                    "the theme defines no color token named {:?}",
                    token.0
                );
                MISSING_COLOR
            }
        }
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
        match self.radii.get(token.0) {
            Some(radius) => *radius,
            None => {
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
        self.space.get(token.0).copied().unwrap_or(0.0)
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
