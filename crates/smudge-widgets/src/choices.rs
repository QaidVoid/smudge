//! The list of choices under a field that filters them: which rows match,
//! which one the keys act on, and how the rows look.
//!
//! The keyboard focus stays in the field, so typing goes on while the list
//! moves. The rows are those of a keyed virtual list, and only the ones that
//! show are mounted.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use smudge_core::element::{AnyElement, Element, IntoElement};
use smudge_core::geometry::Rect;
use smudge_core::input::{Key, KeyEvent};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Announcer, Politeness, Role};
use smudge_core::style::{ComputedText, Edges, TextAlign, WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_text::{Label, LabelExt, TextStyle, label, line_ranges};

use crate::containers::row;
use crate::fuzzy::Matcher;
use crate::marks::{Shape, mark};
use crate::scroll::ScrollView;
use crate::virtual_list_keyed::{ListScroll, ViewMemo, keyed};

/// The height the list counts with before it was laid out.
const VIEW: f32 = 320.0;

/// What tells a choice from the others.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// Its place in the list the app gave.
    Index(usize),
    /// A name of its own.
    Name(Rc<str>),
}

/// Returns whether a choice is the one picked before, as a tracked read.
pub(crate) type Picked = Rc<dyn Fn(&Choice) -> bool>;

/// Builds the picture of a choice.
type Icon = Rc<dyn Fn() -> AnyElement>;

/// What the row of a choice shows.
///
/// Two are equal when their rows look the same, so a list that comes again
/// with the same content keeps its rows. An icon does not count.
#[derive(Clone)]
pub(crate) struct Choice {
    /// What tells it from the others.
    pub(crate) id: Id,
    /// Its text, which the query matches first.
    pub(crate) title: Rc<str>,
    /// What it says beside the title.
    pub(crate) detail: Rc<str>,
    /// The keys it shows at the end of the row.
    pub(crate) shortcut: Rc<str>,
    /// Whether it cannot be picked.
    pub(crate) disabled: bool,
    /// Its picture.
    pub(crate) icon: Option<Icon>,
}

impl PartialEq for Choice {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.title == other.title
            && self.detail == other.detail
            && self.shortcut == other.shortcut
            && self.disabled == other.disabled
            && self.icon.is_some() == other.icon.is_some()
    }
}

impl Eq for Choice {}

impl Hash for Choice {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// One row of the list.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Row {
    /// A heading over the rows after it, and its place among the headings.
    Heading(usize, Rc<str>),
    /// A choice.
    Choice(Rc<Choice>),
    /// The note that nothing matches.
    Empty,
}

/// The rows of a list, which are the same only while nothing built them again.
pub(crate) struct Rows(pub(crate) Rc<[Row]>);

impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Returns the choice in `row` if it can be picked.
fn enabled(row: &Row) -> Option<&Rc<Choice>> {
    match row {
        Row::Choice(choice) if !choice.disabled => Some(choice),
        _ => None,
    }
}

/// Returns the row of `rows` that shows the choice `id` and can be picked.
fn row_of(rows: &[Row], id: &Id) -> Option<usize> {
    rows.iter()
        .position(|row| enabled(row).is_some_and(|choice| choice.id == *id))
}

/// Where the highlight of a list starts.
type Start = Rc<dyn Fn(&[Row]) -> Option<usize>>;

/// Returns the first row of `rows` that can be picked.
pub(crate) fn first(rows: &[Row]) -> Option<usize> {
    rows.iter().position(|row| enabled(row).is_some())
}

/// The state of a list of choices that a field filters. Clones share it.
#[derive(Clone)]
pub(crate) struct Choices {
    rows: Rc<ViewMemo<Rows>>,
    start: Start,
    /// The choice that the person moved the highlight to.
    moved: RwSignal<Option<Id>>,
    active: Rc<ViewMemo<Option<Rc<Choice>>>>,
    reveal: RwSignal<Option<Row>>,
    /// Whether the field has the focus.
    pub(crate) typing: RwSignal<bool>,
    scroll: Rc<RefCell<Option<ListScroll>>>,
}

impl Choices {
    /// Creates the state of a list that shows `rows` and starts at the row
    /// that `start` returns.
    pub(crate) fn new(
        rows: impl Fn() -> Rc<[Row]> + 'static,
        start: impl Fn(&[Row]) -> Option<usize> + 'static,
    ) -> Choices {
        let rows = ViewMemo::new(move || Rows(rows()));
        let start: Start = Rc::new(start);
        let moved = crate::signal(None::<Id>);
        let active = {
            let (rows, start, moved) = (Rc::clone(&rows), Rc::clone(&start), moved.clone());
            ViewMemo::new(move || {
                let moved = moved.get();
                rows.with(|Rows(rows)| {
                    let kept = moved.and_then(|id| row_of(rows, &id));
                    let at = kept.or_else(|| start(rows))?;
                    enabled(&rows[at]).cloned()
                })
            })
        };
        Choices {
            rows,
            start,
            moved,
            active,
            reveal: crate::signal(None),
            typing: crate::signal(false),
            scroll: Rc::default(),
        }
    }

    /// Returns the choice that the keys act on.
    pub(crate) fn active(&self) -> Option<Rc<Choice>> {
        self.active.read(Clone::clone)
    }

    /// Returns whether the list has no rows at all, as a tracked read.
    pub(crate) fn has_no_rows(&self) -> bool {
        self.rows.with(|rows| rows.0.is_empty())
    }

    /// Puts the highlight back to where it starts and shows that row.
    pub(crate) fn restart(&self) {
        if self.moved.read(Option::is_some) {
            self.moved.set(None);
        }
        let rows = self.rows.read(|rows| Rc::clone(&rows.0));
        self.show(&rows, (self.start)(&rows).unwrap_or(0));
    }

    /// Scrolls the row `at` into view, and with the first choice the heading
    /// over it.
    fn show(&self, rows: &[Row], at: usize) {
        let at = if first(rows) == Some(at) { 0 } else { at };
        if let Some(row) = rows.get(at) {
            self.reveal.set(Some(row.clone()));
        }
    }

    /// Moves the highlight as `event` asks for, and returns whether it is one
    /// of the keys that do.
    ///
    /// The arrows go around at the ends, but not while the key repeats, so a
    /// held arrow stops there. Page Up and Page Down move by what shows.
    pub(crate) fn step(&self, event: &KeyEvent) -> bool {
        let (forward, page) = match event.key {
            Key::ArrowDown => (true, false),
            Key::ArrowUp => (false, false),
            Key::PageDown => (true, true),
            Key::PageUp => (false, true),
            _ => return false,
        };
        let held = event.modifiers;
        if held.control || held.meta || held.shift {
            return false;
        }
        let rows = self.rows.read(|rows| Rc::clone(&rows.0));
        let places: Vec<usize> = (0..rows.len())
            .filter(|&at| enabled(&rows[at]).is_some())
            .collect();
        let Some(last) = places.len().checked_sub(1) else {
            return true;
        };
        let now = self.active().and_then(|active| row_of(&rows, &active.id));
        let now = now.and_then(|row| places.binary_search(&row).ok());
        let next = match (now, forward) {
            (None, true) => 0,
            (None, false) => last,
            (Some(at), true) if page => (at + self.page(rows.len())).min(last),
            (Some(at), false) if page => at.saturating_sub(self.page(rows.len())),
            (Some(at), true) if at < last => at + 1,
            (Some(at), false) if at > 0 => at - 1,
            (Some(at), _) if event.repeat => at,
            (Some(_), true) => 0,
            (Some(_), false) => last,
        };
        let row = places[next];
        self.moved
            .set(enabled(&rows[row]).map(|choice| choice.id.clone()));
        self.show(&rows, row);
        true
    }

    /// Returns how many of the `count` rows show at once, less the one that
    /// stays in view across a page.
    fn page(&self, count: usize) -> usize {
        let scroll = self.scroll.borrow();
        let shown = scroll.as_ref().map_or(0.0, |scroll| {
            let (view, all) = (&scroll.viewport(), scroll.extent());
            view * count as f32 / all.max(1.0)
        });
        (shown as usize).saturating_sub(1).max(1)
    }

    /// Has `field` speak `empty` when nothing matches while `open` holds.
    pub(crate) fn announce<W: Widget>(
        &self,
        field: Element<W>,
        open: impl Fn() -> bool + 'static,
        empty: Rc<dyn Fn() -> String>,
    ) -> Element<W> {
        struct NothingMatches;
        let announcer = Announcer::new();
        let (rows, speak) = (Rc::clone(&self.rows), announcer.clone());
        field.announcer(&announcer).bind(
            NothingMatches,
            move || {
                if open() && rows.with(|rows| matches!(*rows.0, [Row::Empty])) {
                    speak.announce(empty(), Politeness::Polite);
                }
            },
            |_, ()| Dirty::Clean,
        )
    }

    /// Builds the list, whose rows count as `estimate` high until they are
    /// laid out. `matched` returns the letters of a title to set off,
    /// `picked` whether a choice is the one picked before, for a list that has
    /// one, `pick` runs for the choice the person presses, and `empty` returns
    /// the note that nothing matches.
    pub(crate) fn list(
        &self,
        estimate: f32,
        matched: impl Fn(&str) -> Vec<Range<usize>> + 'static,
        picked: Option<Picked>,
        pick: impl Fn(&Choice) + 'static,
        empty: Rc<dyn Fn() -> String>,
    ) -> Element<ScrollView> {
        let scroll = ListScroll::assuming(crate::height_for_text(VIEW));
        *self.scroll.borrow_mut() = Some(scroll.clone());
        let matched: Rc<Matched> = Rc::new(matched);
        let pick: Rc<dyn Fn(&Choice)> = Rc::new(pick);
        let (rows, counted, state) = (Rc::clone(&self.rows), Rc::clone(&self.rows), self.clone());
        self.restart();
        keyed(
            move || rows.with(|rows| Rc::clone(&rows.0)),
            Row::clone,
            crate::height_for_text(estimate),
            move |row| match row {
                Row::Heading(_, text) => label(text.to_string())
                    .max_lines(Some(1))
                    .style_name("option-group")
                    .into_any(),
                Row::Empty => {
                    let empty = Rc::clone(&empty);
                    label(move || empty()).style_name("option-empty").into_any()
                }
                Row::Choice(choice) => state
                    .option(choice, &matched, picked.clone(), &pick)
                    .into_any(),
            },
            false,
            Some(scroll),
            Some(self.reveal.clone()),
        )
        .style_name("listbox")
        .class("filtered")
        .role(Role::ListBox)
        .accessible_set_size(move || {
            counted.with(|rows| {
                let choices = rows.0.iter();
                choices.filter(|row| matches!(row, Row::Choice(_))).count()
            })
        })
        .keeps_focus()
        .on_pointer_down(|_| {})
    }

    /// Builds the row of `choice`.
    fn option(
        &self,
        choice: &Rc<Choice>,
        matched: &Rc<Matched>,
        picked: Option<Picked>,
        pick: &Rc<dyn Fn(&Choice)>,
    ) -> Element<Panel> {
        let is_active = {
            let (active, choice) = (Rc::clone(&self.active), Rc::clone(choice));
            move || active.with(|active| active.as_ref().is_some_and(|now| now.id == choice.id))
        };
        let place = {
            let (rows, choice) = (Rc::clone(&self.rows), Rc::clone(choice));
            move || {
                rows.with(|rows| {
                    let choices = rows.0.iter().filter_map(|row| match row {
                        Row::Choice(choice) => Some(choice),
                        _ => None,
                    });
                    choices
                        .take_while(|other| !Rc::ptr_eq(other, &choice) && other.id != choice.id)
                        .count()
                })
            }
        };
        let title = Rc::clone(&choice.title);
        let (typing, reached) = (self.typing.clone(), is_active.clone());
        let (moved, over, hovers) = (self.moved.clone(), is_active.clone(), Rc::clone(choice));
        let (pick, pressed) = (Rc::clone(pick), Rc::clone(choice));
        let mut option = row()
            .style_name("option")
            .class_if("active", is_active)
            .role(Role::ListBoxOption)
            .accessible_label(title.to_string())
            .accessible_position(place)
            .accessible_active(move || typing.get() && reached())
            .disabled(choice.disabled)
            .keeps_focus()
            .on_pointer_move(move |_| {
                if !over() {
                    moved.set(Some(hovers.id.clone()));
                }
            })
            .on_press(move || pick(&pressed));
        if let Some(icon) = &choice.icon {
            option = option.child(panel().style_name("option-icon").child(icon()));
        }
        option = option.child(title_of(title, Rc::clone(matched)));
        if !choice.detail.is_empty() {
            option = option
                .accessible_description(choice.detail.to_string())
                .child(
                    label(choice.detail.to_string())
                        .max_lines(Some(1))
                        .style_name("option-detail"),
                );
        }
        if !choice.shortcut.is_empty() {
            option = option.child(
                shortcut(choice.shortcut.to_string())
                    .max_lines(Some(1))
                    .style_name("option-shortcut"),
            );
        }
        if let Some(picked) = picked {
            let choice = Rc::clone(choice);
            option = option
                .accessible_selected(move || picked(&choice))
                .child(mark(Shape::Check));
        }
        option
    }
}

/// Builds the label of a key combination, which reads from left to right in
/// every writing direction.
#[track_caller]
pub(crate) fn shortcut(keys: String) -> Element<Label> {
    label(keys).writing_direction(WritingDirection::LeftToRight)
}

/// Returns the letters of a title to set off, as a tracked read.
type Matched = dyn Fn(&str) -> Vec<Range<usize>>;

/// Builds the title of a row with the letters that `matched` returns set off.
fn title_of(title: Rc<str>, matched: Rc<Matched>) -> Element<Panel> {
    struct Letters;
    let marks = Element::new(Matches {
        title: Rc::clone(&title),
        ranges: Vec::new(),
        style: TextStyle::default(),
        align: TextAlign::default(),
        direction: WritingDirection::default(),
        rects: RefCell::default(),
    })
    .style_name("option-match")
    .absolute()
    .inset(Edges::all(px(0.0)))
    .bind(
        Letters,
        {
            let title = Rc::clone(&title);
            move || matched(&title)
        },
        |marks, ranges| {
            if marks.ranges == ranges {
                return Dirty::Clean;
            }
            marks.ranges = ranges;
            marks.rects.take();
            Dirty::Paint
        },
    );
    panel()
        .style_name("option-title")
        .child(marks)
        .child(label(title.to_string()).max_lines(Some(1)).grow(1.0))
}

/// Paints a box behind each stretch of matched letters of a title, with the
/// background, the border and the corners of its style.
struct Matches {
    title: Rc<str>,
    ranges: Vec<Range<usize>>,
    style: TextStyle,
    align: TextAlign,
    direction: WritingDirection,
    /// The boxes in the content box of this width.
    rects: RefCell<Option<(f32, Vec<Rect>)>>,
}

impl Widget for Matches {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        self.style = TextStyle::from(text);
        self.align = text.align;
        self.rects.take();
        Dirty::Paint
    }

    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        self.direction = direction;
        self.rects.take();
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        if self.ranges.is_empty() {
            return;
        }
        let paint = &cx.style.paint;
        let color = |color: &Option<_>| {
            color
                .as_ref()
                .map(|color: &smudge_core::theme::ColorValue| color.resolve(cx.theme))
        };
        let (fill, border) = (color(&paint.background), color(&paint.border_color));
        let (radius, widths) = (cx.corner_radii(), cx.border_widths());
        let width = cx.content.width();
        let mut kept = self.rects.borrow_mut();
        if kept.as_ref().is_none_or(|(at, _)| *at != width) {
            let (style, ranges) = (&self.style, &self.ranges);
            let rects = line_ranges(
                &self.title,
                style,
                width,
                self.align,
                self.direction,
                ranges,
            );
            *kept = Some((width, rects));
        }
        let rects = kept.iter().flat_map(|(_, rects)| rects);
        for rect in rects.map(|rect| rect.translated(cx.content.origin())) {
            out.extend(fill.map(|color| PaintOp::FillRect {
                rect,
                radius,
                brush: color.into(),
            }));
            let draws = [widths.top, widths.right, widths.bottom, widths.left]
                .iter()
                .any(|side| *side > 0.0);
            out.extend(border.filter(|_| draws).map(|color| PaintOp::StrokeSides {
                rect,
                radius,
                widths,
                brush: color.into(),
            }));
        }
    }
}

/// How well a choice matches, in the order of the list.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    score: std::cmp::Reverse<u32>,
    is_older: bool,
    length: usize,
    at: usize,
}

/// Returns the default look of the fields and lists that filter choices, which
/// only apps with one load.
pub(crate) fn stylesheet() -> Stylesheet {
    thread_local! {
        static CHOICES: Stylesheet =
            Stylesheet::parse_default("smudge-widgets/choices.css", include_str!("choices.css"));
    }
    CHOICES.with(Clone::clone)
}

/// Returns the places of the choices that match `query`, the best first. For
/// each of the `count` choices, `texts` returns its title and whether it was
/// used lately, and writes what else it is found by to a buffer.
///
/// Among equal matches one used lately comes first, then the shorter title,
/// then the one before in the app's list. What is found by its other words
/// counts less than by its title.
pub(crate) fn rank<'a>(
    query: &str,
    count: usize,
    texts: impl Fn(usize, &mut String) -> (&'a str, bool),
) -> Vec<usize> {
    let mut matcher = Matcher::new(query);
    if matcher.is_empty() {
        return (0..count).collect();
    }
    let mut more = String::new();
    let mut found: Vec<Rank> = Vec::new();
    for at in 0..count {
        more.clear();
        let (title, recent) = texts(at, &mut more);
        let score = matcher.score(title).or_else(|| {
            let score = (!more.is_empty()).then(|| matcher.score(&more))??;
            Some(score * 3 / 4)
        });
        if let Some(score) = score {
            found.push(Rank {
                score: std::cmp::Reverse(score),
                is_older: !recent,
                length: title.len(),
                at,
            });
        }
    }
    found.sort_unstable();
    found.into_iter().map(|rank| rank.at).collect()
}
