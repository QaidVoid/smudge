//! The trait every widget implements, and the widgets this crate provides.
//!
//! The tree stores widgets as `Box<dyn Widget>`, so the trait is object safe.
//! A widget never holds a reference to the tree: bindings push updates through
//! a queue, and the frame applies them.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use crate::brush::Brush;
use crate::editor::{EditorEdit, EditorState};
use crate::element::Element;
use crate::geometry::{Corners, Point, Rect, Size};
use crate::input::{Handled, ImePurpose, KeyEvent, TextTouch};
use crate::paint::{External, ExternalId, ExternalTable, PaintOp};
use crate::path::{Dash, Path, PathPaint, Stroke};
use crate::semantics::{Role, Semantics, TextSelection};
use crate::style::{
    ComputedPart, ComputedText, Edges, FontSize, GradientSlot, Part, Shadow, Style,
    WritingDirection,
};
use crate::text::TextScale;
use crate::theme::{ColorValue, Theme};
use crate::tree::Dirty;
use crate::tree::paint_pass::inner_radii;

/// The space a measure call offers on one axis, or the intrinsic size it asks
/// for instead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AvailableSpace {
    /// Space offered in logical pixels.
    Definite(f32),
    /// Asks for the smallest size the content fits in, such as the widest
    /// word of a text.
    MinContent,
    /// Asks for the size the content takes without wrapping.
    MaxContent,
}

/// What one measure call offers a widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasureInput {
    /// The width of the content box the layout engine treats as fixed for
    /// this call, inside the node's padding and border.
    ///
    /// A fixed size comes from the node's style or from a container that
    /// stretches the node across this axis. It can be absent even when the
    /// node's style fixes a width: the engine's final layout pass passes no
    /// fixed size at all.
    pub known_width: Option<f32>,
    /// The height of the content box the layout engine treats as fixed for
    /// this call, inside the node's padding and border.
    ///
    /// A fixed size comes from the node's style or from a container that
    /// stretches the node across this axis. It can be absent even when the
    /// node's style fixes a height: the engine's final layout pass passes no
    /// fixed size at all.
    pub known_height: Option<f32>,
    /// The space offered on the x axis, inside the node's padding and border.
    pub available_width: AvailableSpace,
    /// The space offered on the y axis, inside the node's padding and border.
    pub available_height: AvailableSpace,
    /// The number of physical pixels per logical pixel the window runs at,
    /// so a widget that sizes itself from pixel data, such as an image,
    /// can divide it out.
    pub scale: f32,
}

/// A piece of user interface owned by one tree node.
///
/// A widget holds its own state and is the only place that state lives. The
/// tree owns the widget and the [`Style`] that positions and paints it.
/// When the tree calls a mounted widget, its methods run in the node's
/// owner scope, including measurement, paint, input and semantics queries.
///
/// Implementing this trait requires the type to be `'static`, because the tree
/// downcasts to the concrete type when a binding updates a widget property.
/// The `TypeName` bound is met by every type without any code, and supplies
/// the name of the widget's type that diagnostics print.
///
/// # Panics during setting changes
///
/// The stored setting remains in effect if a widget callback or a deferred
/// redraw wake panics. Pending redraw wakes run even when widget dispatch
/// panics. A wake panic propagates if dispatch succeeded. If both panic,
/// the widget panic takes precedence.
///
/// A widget panic can leave style resolution, layout updates and repaint
/// invalidation incomplete
/// until the effective setting or the affected styles change again. Reporting
/// the same value or running another frame does not restart that work.
pub trait Widget: Any + type_name::TypeName {
    /// Returns the size of this widget's content, or `None` to let the layout
    /// engine size the node from its style.
    ///
    /// `input.known_width` and `input.known_height` hold the sizes the engine
    /// treats as fixed for this call, and either can be absent even when the
    /// node's style fixes a size. `input.available_width` and
    /// `input.available_height` are the space left on each axis inside the
    /// node's padding and border. An axis can also ask for an intrinsic size
    /// instead of offering space: [`AvailableSpace::MinContent`] asks for the
    /// smallest size the content fits in, such as the widest word of a text,
    /// and [`AvailableSpace::MaxContent`] asks for the size the content takes
    /// without wrapping. The returned size is the content size, so the engine
    /// adds padding and border around it.
    ///
    /// The engine may call this several times in one layout pass.
    ///
    /// The default returns `None`, which suits a widget that only paints. A
    /// widget that returns a size must return the same size for the same
    /// inputs, because the layout engine caches it until the node is marked
    /// for layout again.
    fn measure(&mut self, _input: MeasureInput) -> Option<Size> {
        None
    }

    /// Returns whether [`Dirty::Layout`] from this widget may count as
    /// [`Dirty::Paint`] while [`Widget::measure`] goes on to return the same
    /// sizes.
    ///
    /// The tree then measures the widget again for the inputs of the last
    /// layout, and lays the nodes around it out only when a size differs. A
    /// widget can return `true` when nothing but its measured size reaches
    /// other nodes, which is so for a plain text. One that scrolls something
    /// into view from its new content, such as a text field, needs the
    /// layout. The default returns `false`.
    fn layout_mark_keeps_size_if_measure_does(&self) -> bool {
        false
    }

    /// Takes out what [`Widget::measure`] left in this widget for paint and for
    /// its handlers, such as the lines of a text, and returns it.
    ///
    /// A window that asks for the size of its content measures the widgets for
    /// a size it does not show. Whatever the widget keeps of that is gone once
    /// [`Widget::restore_measured`] gets the returned value back, even when a
    /// change made the lines out of date before. The widget may leave a copy in
    /// place to spare itself work.
    ///
    /// The default returns `None`, which suits a widget whose `measure` keeps
    /// nothing. One that does keep something gets its last inputs measured
    /// again instead.
    fn set_measured_aside(&mut self) -> Option<Box<dyn Any>> {
        None
    }

    /// Puts back what [`Widget::set_measured_aside`] returned.
    fn restore_measured(&mut self, _kept: Box<dyn Any>) {}

    /// Returns the height the containing virtual list currently uses for this
    /// row, including its estimate before the first measurement arrives.
    /// Measured reveals use it to keep the row mounted until its index updates.
    fn indexed_row_height(&self) -> Option<f32> {
        None
    }

    /// Receives this node's new rectangle and content box before paint.
    ///
    /// Both are in the paint coordinates of [`Widget::paint`], so a pure
    /// scroll does not call this method. A padding or border change that
    /// moves only the content box does call it. A layout round delivers the
    /// changes in tree order, in each widget's owner. Signals written here
    /// settle in the same frame, up to the frame's update-round limit.
    ///
    /// The default does nothing. This hook is independent of any
    /// [`Element::on_layout`](crate::element::Element::on_layout) handler,
    /// which hears where the node is in the whole column when it lies in a
    /// row whose paint coordinates start at the top of the row.
    fn laid_out(&mut self, _rect: Rect, _content: Rect) {}

    /// Limits the scroll range to the first returned number of direct children
    /// and opts in to layout notifications through [`Self::scroll_end_laid_out`].
    /// Hidden and absolutely positioned children within that prefix are ignored.
    /// Use `usize::MAX` to include all children. By default, follow and reveal
    /// measure all children on demand and layout skips the range notification.
    /// This is a property of the widget and can be queried outside its owner.
    fn scroll_range_child_limit(&self) -> Option<usize> {
        None
    }

    /// Returns whether layout can scroll the widget horizontally and vertically,
    /// respectively. Follow and reveal use a zero range on each disabled axis.
    fn scroll_axes(&self) -> (bool, bool) {
        (true, true)
    }

    /// Receives the vertical offset chosen by an active layout follow pin,
    /// including when the view was already at that offset.
    fn follow_pinned(&self, _offset: f32) {}

    /// Receives the end of the scroll range after each layout pass when this
    /// node has an [`on_reveal`](crate::element::Element::on_reveal) handler,
    /// for the children selected by [`Self::scroll_range_child_limit`].
    /// Offsets use logical pixels along physical axes. The x component is
    /// negative for leftward overflow in a right-to-left view.
    /// Return the scroll offset to use within that range, or `None` to keep
    /// the current one. It applies before follow and reveal offsets, so both
    /// start from geometry inside the range. Pure scrolling and painting skip
    /// this hook. The default returns `None`.
    fn scroll_end_laid_out(&self, _end: Point) -> Option<Point> {
        None
    }

    /// Notifies the widget of its effective writing direction at mount and
    /// when that direction changes. The direction includes subtree overrides.
    /// Before the first layout, a builder override may replace the initial
    /// direction inherited at insertion. The next frame lays the widget out
    /// again, so it can discard cached direction-dependent measurements or
    /// paint data here. The default does nothing.
    fn writing_direction_changed(&mut self, _direction: WritingDirection) {}

    /// Tells the widget that it was switched off with
    /// [`Element::disabled`](crate::element::Element::disabled), so it can give
    /// up what it still waits for. The default does nothing.
    fn switched_off(&mut self) {}

    /// Receives the computed text style at mount and whenever it changes,
    /// including the sampled color of a running transition. A change during
    /// mounting can replace the initial inherited values before layout.
    /// Missing tokens provisionally supply magenta until bindings settle.
    /// Read [`PaintCx::text`] when painting to check the winning token.
    ///
    /// Return `Dirty::Layout` for changed text metrics and `Dirty::Paint` for
    /// a color change. Widgets that only read text during paint can rely
    /// on [`PaintCx::text`] instead. The default does nothing.
    fn text_changed(&mut self, _text: &ComputedText) -> Dirty {
        Dirty::Clean
    }

    /// Receives the layout part of this node's resolved style whenever it
    /// changes, before the layout that applies it. Lengths are in pixels or
    /// percent. This suits a widget that paints at a size of its style
    /// without taking that room in the layout. The default does nothing.
    #[doc(hidden)]
    fn layout_style_changed(&mut self, _layout: &crate::style::LayoutProps) {}

    /// Receives the text that `content` sets for this node whenever it
    /// changes, or `None` where no declaration applies. Return
    /// [`Dirty::Layout`] if this changes the size the widget measures. The
    /// default does nothing.
    #[doc(hidden)]
    fn content_changed(&mut self, _content: Option<&std::rc::Rc<str>>) -> Dirty {
        Dirty::Clean
    }

    /// Receives the time that `animation-duration` sets for this node whenever
    /// it changes, or `None` where no declaration applies. The node repaints
    /// by itself. A widget needs this only for a timer it keeps between its
    /// paints. The default does nothing.
    #[doc(hidden)]
    fn animation_duration_changed(&mut self, _duration: Option<std::time::Duration>) {}

    /// Parts whose styles the widget needs before measuring, fixed for
    /// the lifetime of the widget. The default is none. A widget that
    /// only paints a part can just call [`PaintCx::part`].
    fn measured_parts(&self) -> &'static [Part] {
        &[]
    }

    /// Receives each of [`Widget::measured_parts`] at mount and whenever
    /// its computed style changes. Return [`Dirty::Layout`] if this changes
    /// the size the widget measures. The default does nothing.
    fn part_changed(&mut self, _part: Part, _style: &Style) -> Dirty {
        Dirty::Clean
    }

    /// Whether this widget scrolls a list that mounts only the rows near its
    /// view. Tab then scrolls it to its first or last row before the focus
    /// goes in, and `entered` says that it does so now, with `true` for the
    /// last row. The default is false.
    #[doc(hidden)]
    fn mounts_rows_in_view(&self, _entered: Option<bool>) -> bool {
        false
    }

    /// Whether this widget's paint reads its immediate parent's text color.
    ///
    /// Opting in populates [`PaintCx::parent_text_color`] and repaints the
    /// node when that value changes, including during a color transition.
    /// The default is false. In debug builds, painting an opted-in widget
    /// checks for a missing parent color token as [`PaintCx::text`] does.
    fn uses_parent_text_color(&self) -> bool {
        false
    }

    /// Appends this widget's paint operations, in paint coordinates.
    ///
    /// Paint coordinates are logical window coordinates with the scroll
    /// offsets of the enclosing scroll views left out, so outside a scrolled
    /// subtree they are the window's own. A scroll then moves the operations
    /// without asking the widget to paint again. Inside a column with
    /// [`Element::pin_child`](crate::element::Element::pin_child), such as the
    /// rows of a virtual list, they start at the top of the row instead, so a
    /// row stays as it is while the rows around it come and go.
    ///
    /// `cx` carries the node's rectangle after layout, in paint coordinates,
    /// and its resolved style. Paint this node only: its children paint
    /// themselves.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>);

    /// Appends the operations this widget draws inside its own border, in
    /// the paint coordinates of [`Widget::paint`].
    ///
    /// They draw after the operations of [`Widget::paint`] and before the
    /// children, clipped to the node's rectangle inside its border, so
    /// content that scrolls or overflows, such as the text of a field, never
    /// covers the box `paint` drew. The default draws nothing.
    fn paint_inside(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    /// Returns the box that cuts off what [`Widget::paint_inside`] draws, in
    /// the paint coordinates of [`Widget::paint`]. `inside` is the node's
    /// rectangle inside its border, which the default returns.
    ///
    /// A widget returns a smaller box when something else stands along an
    /// edge, such as a column of numbers beside text that scrolls. The
    /// children and the pointer keep the whole of `inside`.
    ///
    /// ```
    /// use smudge_core::geometry::Rect;
    /// use smudge_core::paint::PaintOp;
    /// use smudge_core::widget::{PaintCx, Widget};
    ///
    /// struct Beside(f32);
    ///
    /// impl Widget for Beside {
    ///     fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    ///
    ///     fn paint_inside_clip(&self, inside: Rect) -> Rect {
    ///         Rect::new(inside.x0 + self.0, inside.y0, inside.x1, inside.y1)
    ///     }
    /// }
    /// ```
    fn paint_inside_clip(&self, inside: Rect) -> Rect {
        inside
    }

    /// Returns whether this widget still shows motion at the time it
    /// painted, so the next frame paints it again and the window keeps
    /// drawing paced frames while it does, as it does while a spring
    /// moves.
    ///
    /// The paint pass asks after [`Widget::paint`] with the same `cx`. A
    /// widget that animates paints its motion from [`PaintCx::now`] alone,
    /// so every frame it repaints shows the next step at the pace the
    /// window runs at, and answers `false` once the motion is done, or at
    /// once under [`PaintCx::reduced_motion`], so the window goes idle. A
    /// widget that moved through no motion of its own answers nothing and
    /// leaves the pacing to whoever changed it.
    ///
    /// The default reports `false`, which suits a widget that paints from
    /// state alone.
    ///
    /// # Examples
    ///
    /// A stripe that rides the frame's time for one second while motion
    /// runs at full:
    ///
    /// ```
    /// use smudge_core::paint::PaintOp;
    /// use smudge_core::widget::{PaintCx, Widget};
    ///
    /// struct Stripe;
    ///
    /// impl Widget for Stripe {
    ///     fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    ///
    ///     fn animating(&self, cx: &PaintCx<'_>) -> bool {
    ///         !cx.reduced_motion && cx.now < 1.0
    ///     }
    /// }
    /// ```
    fn animating(&self, _cx: &PaintCx<'_>) -> bool {
        false
    }

    /// Returns the rectangle the input method should anchor to while this
    /// widget holds the keyboard focus, in the paint coordinates of
    /// [`Widget::paint`].
    ///
    /// The app reports the rectangle in window coordinates: it moves the
    /// rectangle by minus the scroll offsets that move the widget at the time
    /// it asks.
    ///
    /// The app asks only the focused widget and reports [`None`] when nothing
    /// is focused or the widget has no area to report. The default reports
    /// [`None`], which suits a widget that takes no text.
    fn ime_area(&self) -> Option<Rect> {
        None
    }

    /// Returns the number of indexed keyboard stops this widget owns, in
    /// their reading order. A plain focusable widget has no indexed stops.
    /// The count must be available before layout for restoring focus.
    ///
    /// See [`Self::semantics`] for the accessibility state and marking contract.
    fn focus_stops(&self) -> usize {
        0
    }

    /// Returns the rectangle of an indexed stop relative to the content box,
    /// or `None` if it has no laid-out rectangle. Focus reveal uses this area.
    fn stop_rect(&self, _index: usize) -> Option<Rect> {
        None
    }

    /// Handles a key on the focused indexed stop. Keys this does not take
    /// continue through the normal widget and ancestor handlers.
    fn key_at_stop(&mut self, _index: usize, _event: &KeyEvent) -> Handled {
        Handled::No
    }

    /// Returns whether this widget holds an open input-method composition.
    ///
    /// While the focused widget reports `true`, keys skip the capture phase
    /// of [`Element::on_key_capture`](crate::element::Element::on_key_capture)
    /// and go straight to the widget, so a shortcut above it never takes a
    /// key the input method needs, such as the Escape that cancels the
    /// composition. The default reports `false`, which suits a widget that
    /// takes no text.
    fn composing(&self) -> bool {
        false
    }

    /// Returns what the text this widget takes is for, which the window
    /// passes to the input method while the widget holds the focus. The
    /// default is [`ImePurpose::Normal`], and a password field answers
    /// [`ImePurpose::Password`], which turns the input method off on
    /// platforms that cannot pass the purpose on, as [`ImePurpose`] says.
    fn ime_purpose(&self) -> ImePurpose {
        ImePurpose::Normal
    }

    /// Returns what a finger does to the text of this widget. The default
    /// says nothing.
    fn text_touch(&self) -> TextTouch {
        TextTouch::Idle
    }

    /// Hears that the platform closed the menu that [`TextTouch::Menu`]
    /// asked for, so [`Widget::text_touch`] no longer returns it.
    fn close_text_menu(&mut self) {}

    /// Returns the widget's text for an input method to read, or [`None`],
    /// the default, for a widget that edits no text. See
    /// [`crate::editor`] for the whole contract.
    fn editor_state(&self) -> Option<&dyn EditorState> {
        None
    }

    /// Applies an input method's edit as one change and one undo step, inside
    /// one [`editor_change`](crate::editor::editor_change), and returns what
    /// it made out of date. [`None`], the default, refuses the edit and
    /// leaves everything as it was.
    ///
    /// The app has checked the edit against the text of
    /// [`Widget::editor_state`], so its offsets fit. It ends a preedit the
    /// widget holds. A widget may adjust the text it takes, such as a single
    /// line that has no line breaks, and has to keep the selection and the
    /// composing range on character boundaries then.
    fn apply_editor_edit(&mut self, _edit: &EditorEdit) -> Option<Dirty> {
        None
    }

    /// Whether the widget provides accessibility text editing actions.
    /// Read-only text and ordinary widgets leave this false.
    fn text_editable(&self) -> bool {
        false
    }

    /// Changes an editor's selection at the byte positions it projects.
    fn set_text_selection(&mut self, _selection: TextSelection) -> bool {
        false
    }

    /// Replaces the editor's selection, without using the clipboard.
    fn replace_selected_text(&mut self, _text: &str) -> bool {
        false
    }

    /// Replaces an editor's entire value as one edit.
    fn set_text_value(&mut self, _text: &str) -> bool {
        false
    }

    /// Returns the accessibility description that places this widget in the
    /// projection, or [`None`] to leave it out.
    ///
    /// The default reports [`None`], which suits a widget that paints for
    /// sighted users alone. A widget that returns a description is projected
    /// with the role it reports, and an element can still override the role
    /// with [`Element::role`](crate::element::Element::role).
    ///
    /// The description, [role](Self::role) and [focus stops](Self::focus_stops)
    /// derive from the widget's own state. Bind changing inputs, including
    /// window settings and geometry, with [`Element::bind`](crate::element::Element::bind).
    /// Store the input in the widget and return [`Dirty::Paint`]
    /// or [`Dirty::Layout`] to mark it for accessibility.
    /// A widget mark, a change in layout bounds or a part callback that requests
    /// paint or layout queues one accessibility update for the widget, even while
    /// paint is pending. The projection reconciles its parent or the window's
    /// children when membership changes.
    fn semantics(&self) -> Option<Semantics> {
        None
    }

    /// Returns the role [`Widget::semantics`] reports, or [`None`] when the
    /// widget leaves the projection.
    ///
    /// Collection queries each marked widget's current role and reconciles
    /// it with the previously projected membership. See
    /// [`Self::semantics`] for the state and marking contract. The default
    /// reads the description. A widget with an expensive description can
    /// report its role here without building it.
    fn role(&self) -> Option<Role> {
        self.semantics().map(|semantics| semantics.role)
    }

    /// Returns what a press on the link at `index` of
    /// [`Semantics::links`] runs, or [`None`] when there is no such link.
    ///
    /// A screen reader presses a link through [`App::press_link`], which
    /// runs the action with no borrow of the tree held, so it can change
    /// the interface. The default has no links.
    ///
    /// [`App::press_link`]: crate::app::App::press_link
    fn link_action(&self, _index: usize) -> Option<std::rc::Rc<dyn Fn()>> {
        None
    }
}

/// The name of a widget's concrete type, which diagnostics print.
///
/// The trait is implemented for every type and cannot be named outside this
/// crate, so a widget can neither implement nor override it.
pub(crate) mod type_name {
    /// Reports the name of the implementing type.
    pub trait TypeName {
        /// Returns the full name of the implementing type, such as
        /// `smudge_core::widget::Panel`.
        fn type_name(&self) -> &'static str;
    }

    impl<T> TypeName for T {
        fn type_name(&self) -> &'static str {
            std::any::type_name::<T>()
        }
    }
}

#[derive(Default)]
pub(crate) struct PartStyles {
    pub(crate) styles: [OnceCell<Box<ComputedPart>>; Part::ALL.len()],
    pub(crate) read: Cell<u8>,
}

/// What a widget paints from.
pub struct PaintCx<'a> {
    /// The node's rectangle in logical pixels, in the paint coordinates of
    /// [`Widget::paint`], as the last layout pass left it. A scroll does not
    /// change it.
    pub rect: Rect,
    /// The node's content box in logical pixels, in paint coordinates: its
    /// rectangle inside the border and the padding, as the last layout pass
    /// left it.
    pub content: Rect,
    /// The node's resolved style.
    pub style: &'a Style,
    pub(crate) parts: PartStyles,
    pub(crate) resolve_part: Option<&'a dyn Fn(Part) -> ComputedPart>,
    pub(crate) text: ComputedText,
    pub(crate) text_read: Cell<bool>,
    #[cfg(debug_assertions)]
    pub(crate) missing_text: Option<crate::theme::ColorToken>,
    /// The logical direction used to project this node's style.
    pub writing_direction: crate::style::WritingDirection,
    /// The direct paint parent's computed text color, sampled for this frame.
    /// Filled only when [`Widget::uses_parent_text_color`] opts in. An overlay
    /// root has no paint parent, even though events may bubble to its host.
    pub parent_text_color: Option<crate::theme::ColorValue>,
    /// The theme that style values which name a token resolve against.
    pub theme: &'a Theme,
    /// The seconds on the app's clock this frame painted at, counted from
    /// the app's start, so a widget that animates paints the time's own
    /// motion while [`Widget::animating`] keeps the frames coming.
    pub now: f64,
    /// Whether animations stand still, as the app last read the setting,
    /// so a widget that animates stands still and pulses instead.
    pub reduced_motion: bool,
    pub(crate) focused_stop: Option<usize>,
    /// Where the widget registers content for its external operations.
    pub(crate) externals: PaintExternals<'a>,
}

/// The target for external content emitted by a paint context.
pub(crate) enum PaintExternals<'a> {
    /// Registers content for the current node in the tree's table.
    Widget(&'a dyn Fn(Rc<External>) -> ExternalId),
    /// Registers content directly in a caller's table.
    Synthetic(&'a RefCell<ExternalTable>),
}

impl<'a> PaintCx<'a> {
    /// The text properties for this paint, including the inherited and
    /// animated text color. Reading them requests a repaint on a change.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when the winning Rust text color names a
    /// token absent from the theme where it was set. Release builds use
    /// magenta for a missing color.
    pub fn text(&self) -> &ComputedText {
        #[cfg(debug_assertions)]
        if let Some(token) = self.missing_text {
            panic!("the theme defines no color token named {:?}", token.0);
        }
        self.text_read.set(true);
        &self.text
    }

    /// Returns what the text of this node is painted with: the color of
    /// [`PaintCx::text`], or the gradient that the node's own style gives its
    /// text, across the content box.
    ///
    /// # Panics
    ///
    /// Panics like [`PaintCx::text`].
    pub fn text_brush(&self) -> Brush {
        let color = self.text().color;
        let gradient = self.style.paint.gradient(GradientSlot::Text);
        match gradient.filter(|_| self.style.text.color.is_some()) {
            Some(gradient) => gradient.resolve(self.content, self.theme).into(),
            None => color.into(),
        }
    }

    /// Returns the computed style of a painted part. Its text starts from
    /// the node's text. Other properties start from their defaults. Rules
    /// on the part modify neither the node nor its children. The returned
    /// size is in logical pixels and the colors are resolved for this frame.
    /// Reading a part requests a repaint when its style changes.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when the part inherits a missing text color
    /// token, as with [`Self::text`]. Release builds use magenta.
    ///
    /// ```
    /// use smudge_core::style::Part;
    /// use smudge_core::widget::PaintCx;
    ///
    /// fn underlines_links(cx: &PaintCx<'_>) -> bool {
    ///     cx.part(Part::Link).paint.underline
    /// }
    /// ```
    pub fn part(&self, part: Part) -> &Style {
        self.parts
            .read
            .set(self.parts.read.get() | (1 << part as u8));
        let resolved = self.parts.styles[part as usize].get_or_init(|| {
            Box::new(match self.resolve_part {
                Some(resolve) => resolve(part),
                None => crate::stylesheet::cascade::synthetic_part(
                    part,
                    self.style,
                    &self.text,
                    self.theme,
                    self.writing_direction,
                ),
            })
        });
        #[cfg(debug_assertions)]
        if resolved.inherits_color {
            let _ = self.text();
        }
        &resolved.style
    }

    /// Returns the focused stop when it should display a keyboard focus ring.
    pub fn focused_stop(&self) -> Option<usize> {
        self.focused_stop
    }

    /// Resolves this node's logical corners and theme radii for painting.
    pub fn corner_radii(&self) -> crate::geometry::Corners {
        self.style
            .paint
            .corner_radius
            .resolve(self.writing_direction, self.theme)
    }

    /// Returns the physical border widths used by this node's layout.
    pub fn border_widths(&self) -> crate::style::Edges<f32> {
        self.style
            .layout
            .border_width
            .resolve(self.writing_direction)
    }

    /// Builds a paint context for calling a widget's paint methods without an app.
    ///
    /// Use the same external table when replaying the operations the widget
    /// emits. Do not hold a borrow of the table while the widget paints.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::cell::RefCell;
    /// use smudge_core::geometry::Rect;
    /// use smudge_core::style::Style;
    /// use smudge_core::theme::Theme;
    /// use smudge_core::widget::{PaintCx, Panel, Widget};
    ///
    /// let rect = Rect::new(0.0, 0.0, 8.0, 8.0);
    /// let style = Style::default();
    /// let theme = Theme::light();
    /// let externals = RefCell::default();
    /// let cx = PaintCx::synthetic(rect, rect, &style, &theme, 0.0, false, &externals);
    /// Panel.paint(&cx, &mut Vec::new());
    /// ```
    pub fn synthetic(
        rect: Rect,
        content: Rect,
        style: &'a Style,
        theme: &'a Theme,
        now: f64,
        reduced_motion: bool,
        externals: &'a RefCell<ExternalTable>,
    ) -> Self {
        let text = style.compute_text(
            &ComputedText::initial(theme),
            FontSize {
                parent: FontSize::INITIAL,
                scale: TextScale::default(),
            },
            theme,
        );
        #[cfg(debug_assertions)]
        let missing_text = match style.text.color {
            Some(value @ crate::theme::ColorValue::Token(token))
                if value.unresolved(text.color, theme) =>
            {
                Some(token)
            }
            _ => None,
        };
        Self {
            rect,
            content,
            style,
            parts: PartStyles::default(),
            resolve_part: None,
            parent_text_color: None,
            text,
            text_read: Cell::new(false),
            #[cfg(debug_assertions)]
            missing_text,
            writing_direction: crate::style::WritingDirection::LeftToRight,
            theme,
            now,
            reduced_motion,
            focused_stop: None,
            externals: PaintExternals::Synthetic(externals),
        }
    }

    /// Registers external content for an operation emitted by this paint.
    ///
    /// Use the returned ID in [`PaintOp::External`]. A widget registers again
    /// every time it paints instead of reusing an ID from an earlier paint.
    /// The tree keeps registrations for operations it replays without repainting.
    ///
    /// # Panics
    ///
    /// Panics if the process has exhausted its 64-bit registration IDs or if
    /// the table of a synthetic context is already borrowed.
    pub fn register_external(&self, content: Rc<External>) -> ExternalId {
        match self.externals {
            PaintExternals::Widget(register) => register(content),
            PaintExternals::Synthetic(table) => table.borrow_mut().insert(content),
        }
    }
}

/// A container that paints a background and a border and does nothing else.
///
/// Each side of a solid border paints at its own width. A dashed border
/// uses the widest side for all four sides.
pub struct Panel;

/// Creates a [`Panel`] with the default style.
#[cfg_attr(feature = "devtools", track_caller)]
pub fn panel() -> Element<Panel> {
    Element::new(Panel)
}

impl Widget for Panel {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let paint = &cx.style.paint;
        // The radius is resolved only for an operation that uses it, so a node
        // that paints nothing never consults the theme and a theme switch
        // leaves it alone.
        if let Some(brush) = paint.background_brush(cx.rect, cx.theme) {
            out.push(PaintOp::FillRect {
                rect: cx.rect,
                radius: cx.corner_radii(),
                brush,
            });
        }
        if let Some(layers) = paint.inner_shadows() {
            push_inner_shadows(cx, layers, out);
        }
        let side_colors = paint.border_side_colors();
        if paint.border_color.is_some() || side_colors.is_some() {
            let widths = cx.border_widths();
            let sides = [widths.top, widths.right, widths.bottom, widths.left];
            if !sides.iter().any(|side| *side > 0.0) {
                return;
            }
            let rect = cx.rect;
            let radius = cx.corner_radii();
            let brush = paint.border_brush(rect, cx.theme);
            if let Some(colors) = side_colors.filter(|_| paint.border_dash.is_none()) {
                let side = |color: Option<ColorValue>| {
                    color
                        .map(|color| color.resolve(cx.theme).into())
                        .or_else(|| brush.clone())
                };
                let brushes = Edges {
                    top: side(colors.top),
                    right: side(colors.right),
                    bottom: side(colors.bottom),
                    left: side(colors.left),
                };
                crate::border::push_sides(rect, radius, widths, brushes, out);
                return;
            }
            let Some(brush) = brush else {
                return;
            };
            if let Some(dash) = &paint.border_dash {
                let width = sides.into_iter().fold(0.0, f32::max);
                out.push(dashed_border(rect, radius, width, brush, Dash::clone(dash)));
                return;
            }
            // Four equal sides keep the single stroke, whose rounded corners
            // keep an even thickness all the way round.
            if sides.iter().all(|side| *side == widths.top) {
                out.push(PaintOp::StrokeRect {
                    rect,
                    radius,
                    width: widths.top,
                    brush,
                });
            } else {
                out.push(PaintOp::StrokeSides {
                    rect,
                    radius,
                    widths,
                    brush,
                });
            }
        }
    }
}

fn push_inner_shadows(cx: &PaintCx<'_>, layers: &[Shadow], out: &mut Vec<PaintOp>) {
    let widths = cx.border_widths();
    let rect = Rect::new(
        cx.rect.x0 + widths.left,
        cx.rect.y0 + widths.top,
        cx.rect.x1 - widths.right,
        cx.rect.y1 - widths.bottom,
    );
    if rect.is_empty() {
        return;
    }
    let radius = inner_radii(cx.corner_radii(), cx.rect, rect);
    let largest = radius
        .top_left
        .max(radius.top_right)
        .max(radius.bottom_right)
        .max(radius.bottom_left);
    for layer in layers {
        if !layer.offset.x.is_finite() || !layer.offset.y.is_finite() {
            continue;
        }
        let spread = if layer.spread.is_finite() {
            layer.spread
        } else {
            0.0
        };
        let free = rect.translated(layer.offset);
        out.push(PaintOp::InnerShadow {
            rect,
            radius,
            hole: Rect::new(
                free.x0 + spread,
                free.y0 + spread,
                free.x1 - spread,
                free.y1 - spread,
            ),
            hole_radius: (largest - spread).max(0.0),
            blur: layer.blur,
            color: layer.color.resolve(cx.theme),
        });
    }
}

/// Strokes `dash` along the middle of a border `width` wide inside `rect`,
/// whose outer corners have `radius`.
fn dashed_border(rect: Rect, radius: Corners, width: f32, brush: Brush, dash: Dash) -> PaintOp {
    let half = width / 2.0;
    let line = Rect::new(
        rect.x0 + half,
        rect.y0 + half,
        rect.x1 - half,
        rect.y1 - half,
    );
    let inset = |outer: f32| outer - half;
    let radii = Corners {
        top_left: inset(radius.top_left),
        top_right: inset(radius.top_right),
        bottom_right: inset(radius.bottom_right),
        bottom_left: inset(radius.bottom_left),
    };
    let path = Path::rounded_rect(line, radii);
    PaintOp::Path(Arc::new(PathPaint::stroked(
        path,
        Stroke::new(width, brush).with_dash(dash),
    )))
}

#[cfg(test)]
#[path = "widget_tests.rs"]
mod tests;
