//! Where a popup goes beside its parent.

use crate::geometry::{Rect, Size};
use crate::style::{Edges, WritingDirection};
use crate::tree::overlay::{aligned, beside};

/// The place of a popup beside its parent, and what the popup needs there.
///
/// It says where the popup wants to be, and the window system finds the place
/// that it gets, with [`place`](Self::place) or by the same rules.
///
/// # Examples
///
/// ```
/// use smudge_core::geometry::{Rect, Size};
/// use smudge_core::widget::panel;
/// use smudge_core::window::{self, PopupPlace, SurfaceRole, WindowAttributes};
///
/// let button = panel().on_press(|| {
///     let below = PopupPlace::new(Rect::new(8.0, 4.0, 48.0, 24.0)).grab(true);
///     let attributes = WindowAttributes::new().role(SurfaceRole::Popup(below));
///     window::open(attributes, || panel().size(Size::new(160.0, 200.0)));
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PopupPlace {
    /// What the popup belongs to, in the logical pixels of the parent, such
    /// as a button or the item of a submenu.
    ///
    /// A rectangle without a size, such as the place of the pointer, has no
    /// edges to line up with. A popup below it opens to the right where there
    /// is room and to the left where there is not, in both writing directions.
    pub anchor: Rect,
    /// The side of the anchor that the popup is on.
    pub side: PopupSide,
    /// Which edges of the popup and the anchor line up.
    pub align: PopupAlign,
    /// The direction that [`PopupSide`] and [`PopupAlign`] follow. `None`, the
    /// default, stands for that of the app, which
    /// [`window::open`](super::open) fills in, so a host always reads one.
    pub direction: Option<WritingDirection>,
    /// Whether the popup wants the pointer and the keyboard until it closes,
    /// as a menu does and a tooltip does not.
    ///
    /// A press of Escape that nothing in such a popup takes closes it, and so
    /// does a press outside of it and of what it belongs to.
    pub grab: bool,
    /// How much of each edge of the popup is only its shadow, in logical
    /// pixels.
    ///
    /// The shadow is part of the size of the popup. It may lie over the anchor
    /// and outside of the room, and a click on it goes to what is below.
    pub shadow: Edges<f32>,
}

/// The sides of an anchor that a popup can be on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PopupSide {
    /// Below the anchor, as a dropdown opens.
    #[default]
    Below,
    /// Above the anchor.
    Above,
    /// Toward the end of a line, as a submenu opens: to the right, or to the
    /// left from right to left.
    After,
    /// Toward the start of a line.
    Before,
}

/// The edges of a popup and its anchor that line up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PopupAlign {
    /// Those where a line starts for a popup above or below its anchor, and
    /// the top ones for a popup beside it.
    #[default]
    Start,
    /// Those where a line ends, or the bottom ones.
    End,
}

impl PopupPlace {
    /// Returns a place below `anchor`, with the edges lined up where a line
    /// starts.
    pub fn new(anchor: Rect) -> PopupPlace {
        PopupPlace {
            anchor,
            side: PopupSide::default(),
            align: PopupAlign::default(),
            direction: None,
            grab: false,
            shadow: Edges::all(0.0),
        }
    }

    /// Sets the side of the anchor that the popup is on.
    pub fn side(mut self, side: PopupSide) -> Self {
        self.side = side;
        self
    }

    /// Sets which edges of the popup and the anchor line up.
    pub fn align(mut self, align: PopupAlign) -> Self {
        self.align = align;
        self
    }

    /// Sets the direction that the side and the edges follow.
    pub fn direction(mut self, direction: WritingDirection) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Sets whether the popup wants the pointer and the keyboard.
    pub fn grab(mut self, grab: bool) -> Self {
        self.grab = grab;
        self
    }

    /// Sets how much of each edge of the popup is only its shadow.
    ///
    /// ```
    /// use smudge_core::geometry::{Rect, Size};
    /// use smudge_core::style::Edges;
    /// use smudge_core::window::PopupPlace;
    ///
    /// let place = PopupPlace::new(Rect::new(10.0, 0.0, 60.0, 30.0));
    /// let room = Rect::new(0.0, 0.0, 500.0, 300.0);
    /// let menu = place.shadow(Edges::all(8.0)).place(Size::new(136.0, 96.0), room);
    /// assert_eq!(menu, Rect::new(2.0, 22.0, 138.0, 118.0));
    /// ```
    pub fn shadow(mut self, shadow: Edges<f32>) -> Self {
        self.shadow = shadow;
        self
    }

    /// Finds the area for a popup of `size` inside `room`, all in the logical
    /// pixels of the parent, where `room` is what the output or its work area
    /// covers.
    ///
    /// The popup changes the side when it does not fit on its own and does on
    /// the other. Then it moves along as little as it takes to stay inside, and
    /// a popup larger than the room gets the size of the room. Its shadow counts
    /// as part of `size` and of the area, and needs no room. The overlays of a
    /// window follow the same rules, see
    /// [`Placement`](crate::element::Placement).
    ///
    /// ```
    /// use smudge_core::geometry::{Rect, Size};
    /// use smudge_core::window::PopupPlace;
    ///
    /// let place = PopupPlace::new(Rect::new(10.0, 0.0, 60.0, 30.0));
    /// let room = Rect::new(-100.0, -300.0, 500.0, 90.0);
    /// let menu = place.place(Size::new(120.0, 80.0), room);
    /// assert_eq!(menu, Rect::new(10.0, -80.0, 130.0, 0.0));
    /// ```
    pub fn place(&self, size: Size, room: Rect) -> Rect {
        let anchor = self.anchor;
        let shadow = self.shadow;
        let width = size.width - shadow.left - shadow.right;
        let height = size.height - shadow.top - shadow.bottom;
        let width = width.min(room.width()).max(0.0);
        let height = height.min(room.height()).max(0.0);
        let across = (anchor.x0 - room.x0, anchor.x1 - room.x0);
        let down = (anchor.y0 - room.y0, anchor.y1 - room.y0);
        let mirrored = self.direction == Some(WritingDirection::RightToLeft);
        let at_end = self.align == PopupAlign::End;
        let x = match self.side {
            PopupSide::After => beside(across, width, room.width(), !mirrored),
            PopupSide::Before => beside(across, width, room.width(), mirrored),
            _ if across.0 == across.1 => beside(across, width, room.width(), true),
            PopupSide::Below | PopupSide::Above => aligned(across, width, at_end != mirrored),
        };
        let y = match self.side {
            PopupSide::Below => beside(down, height, room.height(), true),
            PopupSide::Above => beside(down, height, room.height(), false),
            _ if down.0 == down.1 => beside(down, height, room.height(), true),
            PopupSide::After | PopupSide::Before => aligned(down, height, at_end),
        };
        let x = (room.x0 + x).min(room.x1 - width).max(room.x0);
        let y = (room.y0 + y).min(room.y1 - height).max(room.y0);
        Rect::new(
            x - shadow.left,
            y - shadow.top,
            x + width + shadow.right,
            y + height + shadow.bottom,
        )
    }
}

#[cfg(test)]
#[path = "popup_tests.rs"]
mod tests;
