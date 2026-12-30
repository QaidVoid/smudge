//! A table: a header over a virtual list of rows, whose columns scroll
//! sideways together, whose cells truncate to one line, whose header
//! resizes and sorts its columns, and whose rows select with the pointer
//! and the keyboard.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

use crate::activation::Activation;
use crate::containers::row;
use crate::marks::{Mark, Shape, mark_showing};
use crate::scroll::{ScrollAxis, ScrollExt, scroll};
use crate::signal;
use crate::virtual_list_keyed::{ListScroll, RowFocus, ViewMemo, keyed, view_effect};

use smudge_core::element::{AnyElement, Element, FocusTarget, IntoElement, Value, show};
use smudge_core::geometry::{Point, Size};
use smudge_core::hot;
use smudge_core::input::{Drag, Handled, Key, PointerButton};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*, write_back};
use smudge_core::semantics::{Role, SortDirection};
use smudge_core::style::{
    Align, Direction, EdgeValues, Edges, Justify, Length, WritingDirection, pct, px,
};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::window::Cursor;
use smudge_text::{LabelExt, label};

/// The height of every row in logical pixels, unless
/// [`TableView::row_height`] sets another. The header is as high by default,
/// and a stylesheet sets its `height`. When the person wants larger text, as
/// [`text_scale`](smudge_core::text::text_scale) tells, the header and the
/// rows are as much higher as body text is larger.
pub const ROW_HEIGHT: f32 = 28.0;

/// How wide the strip at a header cell's right edge is, where a press
/// starts a resize drag.
const RESIZE_ZONE: f32 = 6.0;

/// One column of a table, which [`table`] takes.
#[derive(Clone, Debug)]
pub struct Column {
    /// The name the header cell shows.
    pub title: String,
    /// How wide the column starts out, in logical pixels. A drag on the
    /// header cell's edge, or a write to the widths signal the view
    /// exposes, moves it from here. An infinite width takes the space that the
    /// other columns leave, as [`Column::fill`] says.
    pub width: f32,
    /// How narrow the column may become before a resize stops it, in
    /// logical pixels.
    pub min_width: f32,
    /// Where the cell's content sits across the column.
    pub alignment: Align,
    /// Whether pressing the header may sort by the column.
    pub sortable: bool,
}

impl Column {
    /// Creates a column titled `title` that starts `width` logical pixels
    /// wide, never narrows below `min_width`, whose cells align along
    /// `alignment`, and that sorts only when `sortable` holds.
    #[track_caller]
    pub fn new(
        title: impl Into<String>,
        width: f32,
        min_width: f32,
        alignment: Align,
        sortable: bool,
    ) -> Column {
        Column {
            title: title.into(),
            width,
            min_width,
            alignment,
            sortable,
        }
    }

    /// Lets the column take the space that the others leave in the table, and
    /// never less than its minimum. Several such columns share the space.
    ///
    /// It sets [`width`](Self::width) to infinity. A drag on the edge of the
    /// column gives it a width of its own from then on.
    ///
    /// ```
    /// use smudge_core::style::Align;
    /// use smudge_widgets::Column;
    ///
    /// let columns = [
    ///     Column::new("Name", 180.0, 80.0, Align::Start, true).fill(),
    ///     Column::new("Size", 80.0, 40.0, Align::End, false),
    /// ];
    /// ```
    pub fn fill(self) -> Column {
        Column {
            width: f32::INFINITY,
            ..self
        }
    }
}

/// A table, which [`table`] creates.
pub struct TableView<K: Eq + Hash + Clone> {
    /// How wide every column is, in order. A resize writes it, and the
    /// header and the mounted rows lay out from it.
    widths: RwSignal<Vec<f32>>,
    /// Which column the user asked to sort by, and which way. The table
    /// never reorders the rows; the application reads this and sorts its
    /// own data.
    sort: RwSignal<Option<(usize, SortDirection)>>,
    /// The keys of the rows the user selected.
    selection: RwSignal<HashSet<K>>,
    /// The key of the row the keyboard focus sits on.
    focused: RwSignal<Option<K>>,
    /// Whether presses add to the selection beside the rows already
    /// selected.
    multiple: Rc<Cell<bool>>,
    /// Whether the user can select rows.
    selectable: Rc<Cell<bool>>,
    /// The height of a row while the person wants no larger text.
    row_height: RwSignal<f32>,
    /// What the app does with a row that the person opens.
    activation: Rc<Activation<K>>,
    /// Whether the header shows.
    header: RwSignal<bool>,
    /// The table's element.
    content: Element<Panel>,
}

impl<K: Eq + Hash + Clone + 'static> TableView<K> {
    /// Returns the requested column widths, so the application can
    /// change or persist them. A column keeps at least 16 logical
    /// pixels on screen for sorting and resizing. A smaller request,
    /// including zero, stays in the signal and is the starting width
    /// of the next drag. Missing slots use their columns' declared widths.
    /// A resize fills missing slots through the resized column and preserves
    /// any other saved values. Trailing values are ignored by layout. An
    /// infinite width is that of a column that [fills](Column::fill) the table.
    pub fn widths(&self) -> RwSignal<Vec<f32>> {
        self.widths.clone()
    }

    /// Returns the signal holding the column the user asked to sort by and
    /// the direction, so the application can sort its rows to match.
    pub fn sort(&self) -> RwSignal<Option<(usize, SortDirection)>> {
        self.sort.clone()
    }

    /// Returns the signal holding the keys of the selected rows, so the
    /// application can select rows itself or read the selection. A table that
    /// is not [`selectable`](Self::selectable) leaves what it holds alone.
    pub fn selection(&self) -> RwSignal<HashSet<K>> {
        self.selection.clone()
    }

    /// Returns the signal holding the key of the row the keyboard focus
    /// sits on, so the application can move the focus itself.
    ///
    /// Each write of `Some(key)` requests the focus for that row once and
    /// scrolls the row into view, mounting it if it is far away. Later
    /// scrolls are free to leave it. A request made before the first layout
    /// waits for it. The newest write or user move of the focus wins. A dialog
    /// that traps the focus keeps it, and the request ends.
    ///
    /// Writing `None` or a key no row has drops a pending request and leaves
    /// the focus where it is. Removing the requested row drops the request
    /// too, so a row added later under the same key does not take the focus.
    ///
    /// The signal keeps the last key after the focus leaves the table. That
    /// key is only a record: its row does not take the focus when it mounts
    /// again. Tab enters the table at the selected row, or else at the row that
    /// had the focus last, or else at the first row that shows. A selected or
    /// last focused row that has scrolled far away does not count.
    pub fn focused(&self) -> RwSignal<Option<K>> {
        self.focused.clone()
    }

    /// Lets pointer and keyboard actions add to the selection beside the
    /// rows already selected. Without this, selecting a row replaces the
    /// selection with that row.
    pub fn multiple(self, multiple: bool) -> TableView<K> {
        self.multiple.set(multiple);
        self
    }

    /// Runs `activate` with the key of a row that the person opens with Enter or
    /// a double click. Without this Enter goes on to the handlers around the
    /// table.
    ///
    /// ```
    /// use std::rc::Rc;
    ///
    /// use smudge_core::style::{Align, px};
    /// use smudge_text::label;
    /// use smudge_widgets::{Column, table};
    ///
    /// let maps: Rc<[&str]> = Rc::from(["Valley", "Ridge"]);
    /// let view = table(
    ///     [Column::new("Map", 120.0, 60.0, Align::Start, false).fill()],
    ///     move || Rc::clone(&maps),
    ///     |map| *map,
    ///     |map, _| label(*map),
    /// )
    /// .header(false)
    /// .on_activate(|map| println!("opens {map}"))
    /// .height(px(240.0));
    /// ```
    pub fn on_activate(self, activate: impl Fn(&K) + 'static) -> TableView<K> {
        self.activation.set(hot::wrap1_ref(activate));
        self
    }

    /// Sets whether the header shows, which it does by default. A screen reader
    /// still hears the titles of a header that does not.
    pub fn header(self, shows: bool) -> TableView<K> {
        self.header.set(shows);
        self
    }

    /// Sets whether the user can select rows, which a table that only shows
    /// its data has no use for. It starts as `true`.
    ///
    /// With `false` a press or a key only moves the focus, Space goes on to
    /// the handlers around the table, no row matches `:selected`, and a screen
    /// reader hears nothing about a selection. It overrides
    /// [`multiple`](Self::multiple).
    ///
    /// ```
    /// use std::rc::Rc;
    ///
    /// use smudge_core::style::{Align, px};
    /// use smudge_text::label;
    /// use smudge_widgets::{Column, table};
    ///
    /// let laps: Rc<[u32]> = Rc::from([62, 58, 61]);
    /// let view = table(
    ///     [Column::new("Seconds", 120.0, 60.0, Align::End, false)],
    ///     move || Rc::clone(&laps),
    ///     |lap| *lap,
    ///     |lap, _| label(lap.to_string()),
    /// )
    /// .selectable(false)
    /// .row_height(48.0)
    /// .height(px(240.0));
    /// ```
    pub fn selectable(self, selectable: bool) -> TableView<K> {
        self.selectable.set(selectable);
        self
    }

    /// Sets the height of every row in logical pixels, [`ROW_HEIGHT`] by
    /// default. The rows grow with the text that the person wants, as the
    /// header does, whose own height is the `height` of `table-header` in a
    /// stylesheet. The place of each row follows from this height, so a
    /// stylesheet cannot set it. A height that is not positive and finite
    /// changes nothing.
    pub fn row_height(self, height: f32) -> TableView<K> {
        if height.is_finite() && height > 0.0 {
            self.row_height.set(height);
        }
        self
    }

    /// Names the table, which a screen reader announces before its rows.
    pub fn accessible_label(mut self, name: impl Into<Value<String>>) -> TableView<K> {
        self.content = self.content.accessible_label(name);
        self
    }

    /// Sets the height, which the scroll view inside needs to virtualize.
    pub fn height(mut self, height: impl Into<Value<Length>>) -> TableView<K> {
        self.content = self.content.height(height);
        self
    }

    /// Sets the width.
    pub fn width(mut self, width: impl Into<Value<Length>>) -> TableView<K> {
        self.content = self.content.width(width);
        self
    }
}

impl<K: Eq + Hash + Clone + 'static> IntoElement for TableView<K> {
    fn into_any(self) -> AnyElement {
        self.content.into_any()
    }
}

/// Creates a table of `columns` over `rows`, whose rows the `key` function
/// identifies and whose cells the `cell` function builds.
///
/// The `rows` and `key` callbacks may read signals and memos but must not
/// write signals, flush, or clean up owners, even indirectly.
///
/// The body is a keyed virtual list in a scroll view that also scrolls
/// sideways, so a table whose columns add up wider than the table scrolls
/// sideways under a header that stays in view: the header sits above the
/// body, outside its vertical scroll, and its offset follows the body's
/// horizontal one. The rows mount only near the viewport, and only the
/// mounted rows have nodes, exactly as the keyed lists report.
///
/// Size the table like any scroll view, with the width and height
/// builders: its columns never stretch it past the width the app gives
/// it.
///
/// A drag on a header cell's right edge resizes the column, never below
/// its minimum, and writes the widths the [`TableView::widths`] signal
/// holds, so the header and the mounted rows lay out from the same
/// numbers. A press on a sortable header cycles its sort through
/// ascending, descending and none, written to [`TableView::sort`]; the
/// table never reorders the rows, the application does.
///
/// A press selects its row. With [`TableView::multiple`], Ctrl or Command
/// toggles the row and Shift adds the range from the anchor. A row press or
/// an arrow, page, Home or End move without Shift anchors its destination.
/// Space anchors the row it toggles. Without [`TableView::multiple`] a move with
/// the keys selects the row it goes to. Movement and ranges use the current row
/// order. If the anchor is gone, a Shift extension starts at its target.
/// [`TableView::selectable`] turns the selection off.
///
/// Up and Down stop at the ends of the current order. Page Up and Page Down
/// move by a page, Home and End go to the ends, and Space toggles the focused
/// row. [`TableView::on_activate`] hears of Enter and of a double click. The view is
/// one Tab stop and scrolls a keyboard destination into view.
///
/// The `table` has a `table-header` with a `table-header-cell` per column.
/// Each cell has a `table-resize-handle` and a `table-heading` containing
/// a `label` and, while sorted, a `table-sort-arrow` drawn in its `color`.
/// Each mounted `table-row` contains a `table-cell` per column and matches
/// `:selected` while selected. The body uses the parts of [`scroll`].
/// Both body scroll views keep their content flush with the header.
/// The table sets the scroll insets, column widths, row heights and
/// six-pixel resize targets inline. Each named cell sits in a fixed
/// slot that clips excess padding. Use descendant selectors such as
/// `table-row table-cell` for the cell's background and padding.
/// Avoid changing the geometry in state rules or with
/// `!important`, which can override inline styles.
///
/// A screen reader hears a table: the table reports how many rows and
/// columns it holds, the ones off screen included, each mounted row its
/// row index, and each cell its row and column index, and each sorted
/// header its sort direction. Name the table with
/// [`TableView::accessible_label`].
///
/// A row's index and a cell's indexes are read when the row mounts, so a
/// row that stays mounted while an edit reorders the rows keeps the index
/// it was built with until its key leaves the window.
///
/// Build the table inside the app's build closure or before the app exists. A
/// table built with no current owner belongs to the app that mounts it. Either
/// way, the rows and the captures of the callbacks go when the view does.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
/// In debug builds, indexing rows with duplicate keys also panics.
///
/// # Examples
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::{Align, px};
/// use smudge_text::label;
/// use smudge_widgets::{Column, table};
///
/// let rows: RwSignal<Rc<[u64]>> = RwSignal::new(Rc::from([7, 3, 11]));
/// let view = table(
///     [
///         Column::new("Name", 180.0, 80.0, Align::Start, true),
///         Column::new("Size", 80.0, 40.0, Align::End, false),
///     ],
///     move || rows.get().clone(),
///     |row| *row,
///     |row, column_index| {
///         if column_index == 0 {
///             label(format!("Item {row}"))
///         } else {
///             label(format!("{row} kB"))
///         }
///     },
/// )
/// .multiple(true)
/// .width(px(300.0))
/// .height(px(400.0));
/// ```
#[track_caller]
pub fn table<T, K, E>(
    columns: impl IntoIterator<Item = Column>,
    rows: impl Fn() -> Rc<[T]> + 'static,
    key: impl Fn(&T) -> K + 'static,
    cell: impl Fn(&T, usize) -> E + 'static,
) -> TableView<K>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    E: IntoElement,
{
    let columns: Rc<[Column]> = columns.into_iter().collect();
    let column_count = columns.len();
    let horizontal = signal(0.0f32);
    let offset = signal(0.0f32);
    let visible: RwSignal<Option<f32>> = signal(None);
    let widths: RwSignal<Vec<f32>> = signal(
        columns
            .iter()
            .map(|column| column.width)
            .collect::<Vec<_>>(),
    );
    let sort: RwSignal<Option<(usize, SortDirection)>> = signal(None);
    let selection: RwSignal<HashSet<K>> = signal(HashSet::new());
    let focused: RwSignal<Option<K>> = signal(None);
    let multiple = Rc::new(Cell::new(false));
    let selectable = Rc::new(Cell::new(true));
    let row_height = signal(ROW_HEIGHT);
    let activation = Rc::new(Activation::new());
    let shows_header = signal(true);
    let rows = hot::wrap(rows);
    let key = hot::wrap1_ref(key);
    let cell = RefCell::new(hot::wrap2_ref_mut(cell));
    let current_rows = ViewMemo::new(move || {
        let rows = rows();
        let items = rows
            .iter()
            .enumerate()
            .map(|(index, row)| IndexedRow {
                row: row.clone(),
                key: key(row),
                index,
            })
            .collect::<Vec<_>>();
        RowOrder(Rc::new(IndexedRows {
            items: Rc::from(items),
            positions: OnceCell::new(),
        }))
    });

    let header = {
        let columns = Rc::clone(&columns);
        let horizontal = horizontal.clone();
        let direction = signal(WritingDirection::LeftToRight);
        let offset_direction = direction.clone();
        let resize_direction = direction.clone();
        let filled = widths.clone();
        table_strip(Element::new(TableHeader(direction)))
            .grow(move || {
                let fills = filled.with(|all| all.contains(&f32::INFINITY));
                if fills { 1.0 } else { 0.0 }
            })
            .style_name("table-header")
            .height_follows_text()
            // The titles slide sideways under an offset scope, the way the
            // body's scroll view moves its content, so a scroll repaints
            // neither the header's cells nor the body's rows. The offset is
            // the row's own, so the row's children move by minus it.
            .scroll_offset(move || Point {
                x: match offset_direction.get() {
                    WritingDirection::LeftToRight => horizontal.get(),
                    WritingDirection::RightToLeft => -horizontal.get(),
                },
                y: 0.0,
            })
            .children(
                (0..columns.len())
                    .map(|index| header_cell(index, &columns, &widths, &sort, &resize_direction)),
            )
    };

    let list_view = current_rows.clone();
    let row_widths = widths.clone();
    let row_state = Rc::new(RowState {
        selection: selection.clone(),
        focused: focused.clone(),
        multiple: Rc::clone(&multiple),
        selectable: Rc::clone(&selectable),
        row_height: row_height.clone(),
        activation: Rc::clone(&activation),
        anchor: RefCell::new(None),
        visible: visible.clone(),
        seen: Cell::new(focused.write_revision()),
        focus: RowFocus::new(),
        reveal_hint: Cell::new(0),
        reveal_source: RefCell::new(None),
        active_row: RefCell::new(None),
        press_echo: signal(None),
        current_rows: current_rows.clone(),
    });
    let settle_requests = view_effect({
        let state = row_state.clone();
        move || {
            state.settle_requests();
            if state.press_echo.with(Option::is_some) {
                write_back(|| state.press_echo.set(None));
            }
        }
    });
    let reveal = row_state.focus.reveal.clone();
    let table_focus = row_state.clone();
    let pointer_focus = row_state.clone();
    let estimate = row_height.clone();
    let list = keyed(
        move || list_view.with(|rows| Rc::clone(&rows.0.items)),
        |indexed: &IndexedRow<T, K>| indexed.key.clone(),
        move || crate::height_for_text(estimate.get()),
        move |indexed: &IndexedRow<T, K>| {
            let row_index = indexed.index;
            let item = &indexed.row;
            let columns = Rc::clone(&columns);
            let widths = row_widths.clone();
            let mut cell = cell.borrow_mut();
            let cells = columns
                .iter()
                .enumerate()
                .map(|(column_index, column)| {
                    let content: AnyElement = cell(item, column_index).into_any();
                    cell_slot(column_index, column, &widths)
                        .role(Role::Cell)
                        .accessible_row_index(row_index)
                        .accessible_column_index(column_index)
                        .child(
                            cell_box(column.alignment)
                                .style_name("table-cell")
                                .child(content),
                        )
                })
                .collect::<Vec<_>>();
            table_row(&row_state, indexed, cells)
        },
        false,
        Some(ListScroll::with_signals(offset.clone(), visible.clone())),
        Some(reveal),
    );
    // The body's list fills the view it sits in: the view stretches its
    // content box to its own height, so the list keeps the vertical scroll
    // and the view keeps the sideways one. A view that scrolled both ways
    // would lay its content out at the content's own height instead, and
    // the list inside it would have no height to keep.
    let list = table_origin(list)
        .border(0.0)
        .grow(1.0)
        // A focus the framework moves, such as Tab, writes the offset the list
        // scrolls with, so a focused row at the edge pulls the body to it.
        .on_reveal(move |revealed| offset.set(revealed.y));

    TableView {
        widths,
        sort,
        selection,
        focused,
        multiple,
        selectable,
        row_height,
        activation,
        header: shows_header.clone(),
        content: panel()
            .style_name("table")
            .default_stylesheet(crate::default_stylesheet())
            .column()
            .role(Role::Table)
            .on_pointer_focus_gesture(move || pointer_focus.supersede_pending_focus())
            .navigate_with_arrows(Direction::Column)
            .focus_target(&FocusTarget::default())
            .on_focus_within(move |inside| {
                if !inside {
                    *table_focus.active_row.borrow_mut() = None;
                }
            })
            .accessible_row_count(move || {
                settle_requests();
                current_rows.with(|rows| rows.0.items.len())
            })
            .accessible_column_count(column_count)
            .child(
                panel()
                    .row()
                    .clip(true)
                    .shrink(0.0)
                    .height(move || {
                        if shows_header.get() {
                            Length::Auto
                        } else {
                            px(0.0)
                        }
                    })
                    .child(header),
            )
            .child(
                table_origin(scroll(list))
                    .border(0.0)
                    .axis(ScrollAxis::Horizontal)
                    .horizontal_offset(horizontal)
                    .grow(1.0),
            ),
    }
}

/// The header follows the body's scroll offset, not any extra space
/// around the rows or inside either of the body's scroll views.
fn table_origin<W: Widget>(element: Element<W>) -> Element<W> {
    element
        .padding(px(0.0))
        .margin(px(0.0))
        .inset(Edges::all(Length::Auto))
        .justify_content(Justify::Start)
}

/// Header and body measure each column from the same origin. Space between
/// their cells would put the resize targets out of line with the rows.
fn table_strip<W: Widget>(element: Element<W>) -> Element<W> {
    table_origin(element).row().gap(Size::default()).shrink(0.0)
}

/// Reserve ten logical pixels beside the grip so a press can still
/// sort the column when its requested width reaches zero.
fn slot_width(requested: f32) -> f32 {
    requested.max(RESIZE_ZONE + 10.0)
}

fn requested_width(widths: &[f32], index: usize, declared: f32) -> f32 {
    widths.get(index).copied().unwrap_or(declared)
}

/// A padded box cannot shrink below its insets. Keep the accessible
/// bounds and the column stride on a separate, unpadded slot.
fn cell_slot(index: usize, column: &Column, widths: &RwSignal<Vec<f32>>) -> Element<Panel> {
    let (declared, least) = (column.width, column.min_width);
    let (widths, fills) = (widths.clone(), widths.clone());
    let requested = move |all: &Vec<f32>| requested_width(all, index, declared);
    panel()
        .width(move || {
            let requested = widths.with(requested);
            px(slot_width(if requested == f32::INFINITY {
                least
            } else {
                requested
            }))
        })
        .grow(move || {
            if fills.with(requested) == f32::INFINITY {
                1.0
            } else {
                0.0
            }
        })
        .height(pct(100.0))
        .shrink(0.0)
        .clip(true)
}

fn cell_box(alignment: Align) -> Element<Panel> {
    panel()
        .width(pct(100.0))
        .min_width(Length::Auto)
        .max_width(Length::Auto)
        .height(pct(100.0))
        .min_height(pct(100.0))
        .max_height(pct(100.0))
        .basis(Length::Auto)
        .grow(0.0)
        .shrink(0.0)
        .margin(px(0.0))
        .inset(Edges::all(Length::Auto))
        .justify_content(justify(alignment))
}

struct TableHeader(RwSignal<WritingDirection>);

impl Widget for TableHeader {
    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if self.0.read(|current| *current != direction) {
            self.0.set(direction);
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

struct RowState<T, K> {
    selection: RwSignal<HashSet<K>>,
    focused: RwSignal<Option<K>>,
    multiple: Rc<Cell<bool>>,
    selectable: Rc<Cell<bool>>,
    row_height: RwSignal<f32>,
    activation: Rc<Activation<K>>,
    anchor: RefCell<Option<(K, usize)>>,
    visible: RwSignal<Option<f32>>,
    /// The write of `focused` the table made or acted on last. A different
    /// revision is a request from the application.
    seen: Cell<Option<u32>>,
    focus: RowFocus<K>,
    reveal_hint: Cell<usize>,
    reveal_source: RefCell<Option<K>>,
    active_row: RefCell<Option<(K, usize)>>,
    press_echo: RwSignal<Option<K>>,
    current_rows: Rc<ViewMemo<RowOrder<T, K>>>,
}

impl<T: 'static, K: Eq + Hash + Clone + 'static> RowState<T, K> {
    fn rows(&self) -> Rc<IndexedRows<T, K>> {
        self.current_rows.read(|rows| Rc::clone(&rows.0))
    }

    /// Writes the row the focus sits on without requesting the focus for it.
    fn publish(&self, key: Option<K>) {
        self.focused.set(key);
        self.seen.set(self.focused.write_revision());
    }

    fn cancel(&self) {
        self.focus.cancel();
        self.seen.set(self.focused.write_revision());
    }

    /// Acts on the application's last write of `focused`, and drops a pending
    /// request whose row is gone.
    ///
    /// A request made before the first layout stays pending until the list
    /// learns its viewport. Reading the viewport here first makes a write that
    /// cancels the request in that frame land before the list scrolls to it.
    fn settle_requests(&self) {
        self.visible.with(|_| ());
        let rows = self.current_rows.with(|rows| Rc::clone(&rows.0));
        let wanted = self.focused.get();
        let position = |key: &K| rows.position(key, self.reveal_hint.get());
        if self.seen.get() == self.focused.write_revision() {
            self.focus.retain(|key| position(key).is_some());
            return;
        }
        self.cancel();
        if self.focused.written_since_focus_move()
            && let Some(key) = wanted
            && let Some(index) = position(&key)
        {
            self.reveal_hint.set(index);
            self.focus.request(key);
        }
    }

    /// Records the destination of a move from the row `source`, so a key
    /// pressed before the next frame continues from there.
    fn queue_from(&self, source: &K, index: usize) {
        if self.focus.reveal.read(Option::is_none)
            || self.reveal_source.borrow().as_ref() != Some(source)
        {
            *self.reveal_source.borrow_mut() = Some(source.clone());
        }
        self.reveal_hint.set(index);
    }

    fn supersede_pending_focus(&self) {
        let written = self.seen.get() != self.focused.write_revision();
        let pending = if written {
            self.focused.read(Clone::clone)
        } else {
            self.focus.pending()
        };
        self.cancel();
        let Some(key) = pending.or_else(|| self.press_echo.read(Clone::clone)) else {
            return;
        };
        let active = self
            .active_row
            .borrow_mut()
            .as_mut()
            .and_then(|(key, hint)| {
                *hint = self.rows().position(key, *hint)?;
                Some(key.clone())
            });
        let focused = self.focused.read(Clone::clone);
        if focused.as_ref() == Some(&key) && focused != active {
            self.publish(active.clone());
        }
        self.press_echo
            .set(active.filter(|row| self.focused.read(|focused| focused.as_ref() == Some(row))));
    }

    fn extend_to(&self, rows: &IndexedRows<T, K>, to: usize) {
        let from = {
            let mut anchor = self.anchor.borrow_mut();
            if let Some((key, hint)) = anchor.as_mut()
                && let Some(index) = rows.position(key, *hint)
            {
                *hint = index;
                index
            } else {
                *anchor = Some((rows.items[to].key.clone(), to));
                to
            }
        };
        self.selection.update(|set| {
            for row in &rows.items[from.min(to)..=from.max(to)] {
                set.insert(row.key.clone());
            }
        });
    }

    fn select_only(&self, key: &K) {
        self.selection.update(|set| {
            set.clear();
            set.insert(key.clone());
        });
    }

    fn toggle(&self, key: &K) {
        self.selection.update(|set| {
            if !set.remove(key) {
                if !self.multiple.get() {
                    set.clear();
                }
                set.insert(key.clone());
            }
        });
    }
}

/// Builds one row of the body over `indexed`, holding `cells`, with the
/// selection, the keyboard and the focus of its table.
fn table_row<T, K>(
    state: &Rc<RowState<T, K>>,
    indexed: &IndexedRow<T, K>,
    cells: Vec<Element<Panel>>,
) -> Element<Panel>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
{
    let index = indexed.index;
    let selected_key = indexed.key.clone();
    let selected_signal = state.selection.clone();
    let press_key = indexed.key.clone();
    let press = Rc::clone(state);
    let mut press_hint = index;
    let when_key = indexed.key.clone();
    let when = Rc::clone(state);
    let claim_key = indexed.key.clone();
    let claim = Rc::clone(state);
    let focus_key = indexed.key.clone();
    let focus = Rc::clone(state);
    let mut focus_hint = index;
    let within = Rc::clone(state);
    let move_key = indexed.key.clone();
    let navigation = Rc::clone(state);
    let mut move_hint = index;
    let (height, least) = (state.row_height.clone(), state.row_height.clone());

    let row = table_strip(panel())
        .height(move || px(crate::height_for_text(height.get())))
        .min_height(move || px(least.get()))
        .max_height(Length::Auto)
        .style_name("table-row")
        .role(Role::Row)
        .accessible_row_index(index)
        .focusable()
        .focus_on_request(
            move || when.focus.wants(&when_key),
            move || claim.focus.claim(&claim_key),
        )
        .on_focus_within(move |_| within.supersede_pending_focus())
        .on_focus(move |gained| {
            if gained {
                let current = focus.rows().position(&focus_key, focus_hint);
                if let Some(index) = current {
                    focus_hint = index;
                }
                *focus.active_row.borrow_mut() = Some((focus_key.clone(), focus_hint));
                if current.is_some() {
                    focus.publish(Some(focus_key.clone()));
                }
            } else {
                let mut active = focus.active_row.borrow_mut();
                if active.as_ref().is_some_and(|(key, _)| key == &focus_key) {
                    *active = None;
                }
            }
        })
        .on_button_down(move |event| {
            press.activation.press(&press_key, &event);
            if event.button != PointerButton::Primary || !press.selectable.get() {
                return Handled::No;
            }
            let rows = press.rows();
            let Some(index) = rows.position(&press_key, press_hint) else {
                return Handled::No;
            };
            press_hint = index;
            if event.modifiers.shift && press.multiple.get() {
                press.extend_to(&rows, index);
                return Handled::Yes;
            }
            *press.anchor.borrow_mut() = Some((press_key.clone(), index));
            if press.multiple.get() && event.modifiers.command() {
                press.toggle(&press_key);
                return Handled::Yes;
            }
            press.select_only(&press_key);
            Handled::Yes
        })
        .on_key(move |event| {
            if !event.pressed
                || !matches!(
                    event.key,
                    Key::ArrowUp
                        | Key::ArrowDown
                        | Key::Home
                        | Key::End
                        | Key::PageUp
                        | Key::PageDown
                        | Key::Space
                        | Key::Enter
                )
            {
                return Handled::No;
            }
            let selectable = navigation.selectable.get();
            let ignored = match event.key {
                Key::Space => !selectable,
                Key::Enter => event.repeat || !navigation.activation.is_set(),
                _ => false,
            };
            if ignored {
                return Handled::No;
            }
            let rows = navigation.rows();
            let count = rows.items.len();
            if count == 0 {
                return Handled::Yes;
            }
            let target = match event.key {
                Key::Home => 0,
                Key::End => count - 1,
                _ => {
                    let requested = navigation.focus.reveal.read(Clone::clone).filter(|key| {
                        navigation.reveal_source.borrow().as_ref() == Some(&move_key)
                            && navigation
                                .focused
                                .read(|focused| focused.as_ref() == Some(key))
                    });
                    let queued = requested.as_ref().and_then(|key| {
                        rows.position(key, navigation.reveal_hint.get())
                            .map(|index| (key, index))
                    });
                    let cancel_if_missing = || {
                        if requested.is_some() && queued.is_none() {
                            navigation.supersede_pending_focus();
                        }
                    };
                    let (source, index) = if let Some(queued) = queued {
                        queued
                    } else {
                        let Some(index) = rows.position(&move_key, move_hint) else {
                            cancel_if_missing();
                            return Handled::Yes;
                        };
                        move_hint = index;
                        (&move_key, index)
                    };
                    match event.key {
                        Key::Space => {
                            cancel_if_missing();
                            *navigation.anchor.borrow_mut() = Some((source.clone(), index));
                            navigation.toggle(source);
                            return Handled::Yes;
                        }
                        Key::Enter => {
                            cancel_if_missing();
                            if selectable && !navigation.multiple.get() {
                                navigation.select_only(source);
                            }
                            navigation.activation.run(source);
                            return Handled::Yes;
                        }
                        Key::ArrowUp if index > 0 => index - 1,
                        Key::ArrowDown if index + 1 < count => index + 1,
                        Key::ArrowUp | Key::ArrowDown => {
                            cancel_if_missing();
                            navigation.queue_from(&move_key, index);
                            navigation.focus.reveal.set(Some(source.clone()));
                            return Handled::Yes;
                        }
                        Key::PageUp | Key::PageDown => {
                            let page = navigation
                                .visible
                                .read(|height| {
                                    let row = navigation.row_height.read(|row| *row);
                                    let row = crate::height_for_text(row);
                                    height.map(|height| ((height / row) as usize).max(1))
                                })
                                .unwrap_or(1);
                            if event.key == Key::PageUp {
                                let Some(target) = index.checked_sub(page) else {
                                    cancel_if_missing();
                                    navigation.queue_from(&move_key, index);
                                    navigation.focus.reveal.set(Some(source.clone()));
                                    return Handled::No;
                                };
                                target
                            } else {
                                index.saturating_add(page).min(count - 1)
                            }
                        }
                        _ => return Handled::No,
                    }
                }
            };
            let key = rows.items[target].key.clone();
            if event.modifiers.shift && navigation.multiple.get() && selectable {
                navigation.extend_to(&rows, target);
            } else {
                *navigation.anchor.borrow_mut() = Some((key.clone(), target));
                if selectable && !navigation.multiple.get() {
                    navigation.select_only(&key);
                }
            }
            navigation.publish(Some(key.clone()));
            navigation.queue_from(&move_key, target);
            navigation.focus.request(key);
            Handled::Yes
        })
        .children(cells);
    let opens = Rc::clone(state);
    let open_key = indexed.key.clone();
    let row = if state.selectable.get() || state.activation.is_set() {
        row.on_press(move || {
            if opens.activation.release(&open_key) {
                return;
            }
            // A screen reader presses here without a button.
            let Some(index) = opens.rows().position(&open_key, index) else {
                return;
            };
            if !opens.selectable.get() {
                opens.activation.run(&open_key);
                return;
            }
            *opens.anchor.borrow_mut() = Some((open_key.clone(), index));
            if opens.multiple.get() {
                opens.toggle(&open_key);
            } else {
                opens.select_only(&open_key);
            }
        })
    } else {
        row
    };
    if state.selectable.get() {
        row.accessible_selected(move || selected_signal.with(|set| set.contains(&selected_key)))
    } else {
        row
    }
}

/// A row of the data with its index beside it, which the body's list keys
/// by the row's key.
struct IndexedRow<T, K> {
    /// The row itself.
    row: T,
    /// The row's key, which the list keys the row by.
    key: K,
    /// The row's place in the rows the data holds.
    index: usize,
}

struct IndexedRows<T, K> {
    items: Rc<[IndexedRow<T, K>]>,
    positions: OnceCell<HashMap<K, usize>>,
}

impl<T, K: Eq + Hash + Clone> IndexedRows<T, K> {
    fn position(&self, key: &K, hint: usize) -> Option<usize> {
        if self.items.get(hint).is_some_and(|row| &row.key == key) {
            return Some(hint);
        }
        self.positions
            .get_or_init(|| {
                self.items
                    .iter()
                    .map(|row| (row.key.clone(), row.index))
                    .collect()
            })
            .get(key)
            .copied()
    }
}

struct RowOrder<T, K>(Rc<IndexedRows<T, K>>);

impl<T, K> PartialEq for RowOrder<T, K> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Measures the side borders of a header cell. The resize strip is placed
/// inside them and has to stay at the end of the column.
#[derive(Clone)]
struct HeaderBorders {
    /// Where the column starts and ends on the screen.
    slot: Rc<Cell<(f32, f32)>>,
    /// Where the space inside the borders starts and ends.
    inside: Rc<Cell<(f32, f32)>>,
    /// The widths of the left and the right border.
    widths: RwSignal<(f32, f32)>,
}

impl HeaderBorders {
    fn new() -> Self {
        Self {
            slot: Rc::default(),
            inside: Rc::default(),
            widths: signal((0.0, 0.0)),
        }
    }

    fn measure(&self) {
        let (slot, inside) = (self.slot.get(), self.inside.get());
        let widths = (inside.0 - slot.0, slot.1 - inside.1);
        if self.widths.read(|current| *current != widths) {
            self.widths.set(widths);
        }
    }

    /// Returns the widths of the borders at the start and at the end of a line.
    fn along(&self, direction: WritingDirection) -> (f32, f32) {
        let (left, right) = self.widths.get();
        match direction {
            WritingDirection::LeftToRight => (left, right),
            WritingDirection::RightToLeft => (right, left),
        }
    }
}

/// Builds one header cell for the column at `index`, with the resize strip
/// at its edge and the sort the column carries.
fn header_cell(
    index: usize,
    columns: &Rc<[Column]>,
    widths: &RwSignal<Vec<f32>>,
    sort: &RwSignal<Option<(usize, SortDirection)>>,
    direction: &RwSignal<WritingDirection>,
) -> Element<Panel> {
    let column = &columns[index];
    let title = column.title.clone();
    let press_sort = sort.clone();
    let shown_sort = sort.clone();
    let cell_sort = sort.clone();
    let arrow_sort = sort.clone();
    let borders = HeaderBorders::new();
    let (slot_borders, inside_borders) = (borders.clone(), borders.clone());
    let slot = cell_slot(index, column, widths)
        .on_layout(move |rect| {
            slot_borders.slot.set((rect.x0, rect.x1));
            slot_borders.measure();
        })
        .role(Role::ColumnHeader)
        .accessible_column_index(index)
        .accessible_sort_direction(move || {
            shown_sort.with(|sorted| {
                sorted
                    .as_ref()
                    .filter(|(at, _)| *at == index)
                    .map(|(_, way)| *way)
            })
        });
    let slot = if column.sortable {
        slot.on_press(move || {
            press_sort.update(|sorted| {
                *sorted = if let Some((at, way)) = *sorted
                    && at == index
                {
                    match way {
                        SortDirection::Ascending => Some((index, SortDirection::Descending)),
                        SortDirection::Descending | SortDirection::Other => None,
                    }
                } else {
                    Some((index, SortDirection::Ascending))
                };
            });
        })
    } else {
        slot
    };
    let face = cell_box(column.alignment)
        .style_name("table-header-cell")
        .child(
            row()
                .style_name("table-heading")
                .child(label(title).max_lines(Some(1)))
                .child(show(
                    move || {
                        arrow_sort
                            .with(|sorted| sorted.as_ref().is_some_and(|(at, _)| *at == index))
                    },
                    move || {
                        let cell_sort = cell_sort.clone();
                        sort_arrow(move || {
                            cell_sort.with(|sorted| {
                                sorted
                                    .as_ref()
                                    .filter(|(at, _)| *at == index)
                                    .map(|(_, way)| *way)
                            })
                        })
                    },
                )),
        )
        .child(
            panel()
                .absolute()
                .inset(Edges {
                    top: px(0.0),
                    right: px(0.0),
                    bottom: Length::Auto,
                    left: px(0.0),
                })
                .height(px(0.0))
                .on_layout(move |rect| {
                    inside_borders.inside.set((rect.x0, rect.x1));
                    inside_borders.measure();
                }),
        )
        .child(resize_strip(
            index,
            widths,
            Rc::clone(columns),
            direction,
            borders,
        ));
    slot.child(face)
}

/// Draws the triangle that points the way the column sorts.
fn sort_arrow(direction: impl Fn() -> Option<SortDirection> + 'static) -> Element<Mark> {
    let shape = Rc::new(move || {
        direction().map(|way| match way {
            SortDirection::Ascending | SortDirection::Other => Shape::Ascending,
            SortDirection::Descending => Shape::Descending,
        })
    });
    let (up, down) = (Rc::clone(&shape), Rc::clone(&shape));
    mark_showing(move || shape())
        .style_name("table-sort-arrow")
        .class_if("ascending", move || up() == Some(Shape::Ascending))
        .class_if("descending", move || down() == Some(Shape::Descending))
}

/// Builds the strip at a header cell's inline end edge that drags the column's
/// width, never below `min_width`. Each move adds to the width that the pointer
/// asks for, so a drag goes on from there when the direction changes.
fn resize_strip(
    index: usize,
    widths: &RwSignal<Vec<f32>>,
    columns: Rc<[Column]>,
    direction: &RwSignal<WritingDirection>,
    borders: HeaderBorders,
) -> Element<Panel> {
    let declared = columns[index].width;
    let min_width = columns[index].min_width;
    let slot = Rc::clone(&borders.slot);
    let start: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));
    let down_start = Rc::clone(&start);
    let drag_widths = widths.clone();
    let down_widths = widths.clone();
    let strip_widths = widths.clone();
    let direction = direction.clone();
    let inset_direction = direction.clone();
    panel()
        .style_name("table-resize-handle")
        .absolute()
        .inset(move || {
            let width = strip_widths.with(|all| requested_width(all, index, declared));
            let (before, after) = borders.along(inset_direction.get());
            let (start, end) = if width == f32::INFINITY {
                (Length::Auto, px(-after))
            } else {
                (px(slot_width(width) - RESIZE_ZONE - before), Length::Auto)
            };
            EdgeValues::Logical {
                start,
                end,
                top: px(0.0),
                bottom: px(0.0),
            }
        })
        .width(px(RESIZE_ZONE))
        .min_width(px(RESIZE_ZONE))
        .max_width(px(RESIZE_ZONE))
        .height(pct(100.0))
        .min_height(pct(100.0))
        .max_height(pct(100.0))
        .margin(px(0.0))
        .padding(px(0.0))
        .shrink(0.0)
        .cursor(Cursor::ColumnResize)
        // The strip takes the press so a release over it never runs the
        // press of the header cell around it: a drag that starts here
        // resizes and sorts nothing.
        .on_press(move || {})
        .on_button_down(move |event| {
            if event.button != PointerButton::Primary {
                return Handled::No;
            }
            let width = down_widths.read(|all| requested_width(all, index, declared));
            let width = if width == f32::INFINITY {
                let (start, end) = slot.get();
                end - start
            } else {
                width
            };
            down_start.set(Some((width, 0.0)));
            Handled::Yes
        })
        .on_drag_delta(move |step| match step {
            Drag::Moved(delta) => {
                if let Some((width, last)) = start.get() {
                    let wanted = match direction.get() {
                        WritingDirection::LeftToRight => width + (delta.x - last),
                        WritingDirection::RightToLeft => width - (delta.x - last),
                    };
                    start.set(Some((wanted, delta.x)));
                    let next = wanted.max(min_width);
                    drag_widths.update(|all| {
                        if let Some(slot) = all.get_mut(index) {
                            *slot = next;
                        } else {
                            all.extend(columns[all.len()..index].iter().map(|column| column.width));
                            all.push(next);
                        }
                    });
                }
                Handled::Yes
            }
            _ => {
                start.set(None);
                Handled::No
            }
        })
}

/// Maps a column's alignment onto where the content sits on the main axis.
fn justify(alignment: Align) -> Justify {
    match alignment {
        Align::End => Justify::End,
        Align::Center => Justify::Center,
        Align::Start | Align::Stretch => Justify::Start,
    }
}
