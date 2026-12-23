//! Selecting by touch in a selection scope: the word under a long press, the
//! handles below the ends of the selection, and an end that follows a finger
//! through the blocks.

use smudge_core::input::{TextTouch, TouchSelection};
use smudge_core::tree::WidgetId;
use smudge_core::widget::Widget;
use smudge_core::window;

use super::*;
use crate::handles::{Hung, Pull, Rests, knob, nearer, set};
use crate::input::{Beside, Held, Lead, beside_in, find_word, word_end_in};

/// Both ends of a selection.
type Ends<K> = [Endpoint<K>; 2];

/// What a finger drags.
#[derive(Clone, Copy, PartialEq)]
enum Dragged {
    /// The selection a long press made, by whole words.
    Words,
    /// The last end of the selection, or the first.
    End(bool),
}

/// What a scope keeps to be selected by touch.
pub(super) struct Fingers<K> {
    /// Whether a finger made or changed the selection, which then has handles.
    made: Cell<bool>,
    /// Whether the person wants the menu.
    menu: Cell<bool>,
    dragged: Cell<Option<Dragged>>,
    /// The word that a long press selected.
    word: RefCell<Option<Ends<K>>>,
    /// From the finger to the text it drags, once that is known.
    lift: Cell<Option<Point>>,
    lead: Cell<Lead>,
    /// The selection to go back to when the finger rolls a little as it lifts.
    pub(super) rests: Rests<Ends<K>>,
    /// The blocks that have the first and the last end, by their ids.
    hung: RefCell<[Option<(u64, BlockHandles)>; 2]>,
    /// Whether the window has the focus, once a finger selected something.
    active: Cell<bool>,
    watch: OnceCell<RenderEffect>,
    /// Counts the changes of the selection and of the blocks in it.
    revision: Cell<u64>,
}

impl<K> Fingers<K> {
    /// Creates the state of a scope that no finger touched.
    pub(super) fn new() -> Fingers<K> {
        Fingers {
            made: Cell::new(false),
            menu: Cell::new(false),
            dragged: Cell::new(None),
            word: RefCell::new(None),
            lift: Cell::new(None),
            lead: Cell::new(Lead::default()),
            rests: Rests::new(),
            hung: RefCell::new([None, None]),
            active: Cell::new(false),
            watch: OnceCell::new(),
            revision: Cell::new(0),
        }
    }

    /// Leaves the selection to a mouse or the keyboard.
    pub(super) fn leave(&self) {
        self.made.set(false);
        self.menu.set(false);
        self.dragged.set(None);
    }

    /// Counts a change of the selection or of the blocks in it.
    pub(super) fn turn(&self) {
        self.revision.set(self.revision.get() + 1);
    }

    fn drag(&self, dragged: Dragged, lift: Option<Point>) {
        self.dragged.set(Some(dragged));
        self.menu.set(false);
        self.lift.set(lift);
        self.lead.set(Lead::default());
        self.rests.start();
        self.made.set(true);
    }
}

/// What a block of a scope shows for a finger.
#[derive(Clone)]
pub(super) struct BlockHandles {
    /// The node of the block.
    node: Rc<Cell<Option<WidgetId>>>,
    /// Whether the block has had an end that shows a handle.
    wanted: RwSignal<bool>,
    /// The handles of the first and the last end, once one has shown.
    hung: Rc<OnceCell<[Hung; 2]>>,
}

impl BlockHandles {
    /// Creates the state of a block without an end.
    pub(super) fn new() -> BlockHandles {
        BlockHandles {
            node: Rc::default(),
            wanted: RwSignal::new(false),
            hung: Rc::default(),
        }
    }
}

/// The place where a block tells that its text lies elsewhere.
pub(crate) trait HandlesHost {
    /// Hangs the handles of the block `id` under its text as it lies now, if it
    /// has any.
    fn block_placed(&self, id: u64);
}

impl<K: Clone + Eq + Hash + 'static> HandlesHost for Scope<K> {
    fn block_placed(&self, id: u64) {
        let has = |hung: &Option<(u64, BlockHandles)>| hung.as_ref().is_some_and(|at| at.0 == id);
        let holds = self.fingers.hung.borrow().iter().any(has);
        if holds {
            self.place_handles();
        }
    }
}

/// Adds the handles of the block to `text`, which show while the block has an
/// end of a selection that a finger made.
pub(super) fn hang<K: Clone + Eq + Hash + 'static, W: Widget>(
    text: Element<W>,
    scope: &Rc<Scope<K>>,
    handles: BlockHandles,
) -> Element<W> {
    let scope = Rc::clone(scope);
    let BlockHandles { node, wanted, hung } = handles;
    text.keeps_id(node).late_overlays(
        move || wanted.get(),
        move |mut text| {
            for (at, Hung { open, place }) in hung.get_or_init(Hung::pair).iter().enumerate() {
                let (rect, place) = (place.clone(), place.clone());
                let (scope, hung) = (Rc::clone(&scope), Rc::clone(&hung));
                text = text.touch_handle(
                    open.clone(),
                    move || rect.get().0,
                    move || {
                        let (scope, hung) = (Rc::clone(&scope), Rc::clone(&hung));
                        knob(place.clone(), |knob| {
                            knob.on_pointer_down(move |position| {
                                let held = hung.get().map_or(at, |hung| nearer(hung, at, position));
                                scope.grab(held == 1);
                            })
                        })
                    },
                );
            }
            scope.place_handles();
            text
        },
    )
}

impl<K: Clone + Eq + Hash + 'static> Scope<K> {
    /// Hangs the handles under the blocks that have the ends of a selection
    /// that a finger made, and takes them from the ones that had them.
    pub(super) fn place_handles(&self) {
        let fingers = &self.fingers;
        let ends = Some(())
            .filter(|()| fingers.made.get() && fingers.active.get())
            .and_then(|()| self.ends_in(&self.order.borrow()));
        let ends = ends.map_or([None, None], |(start, end)| [Some(start), Some(end)]);
        let blocks = self.blocks.borrow();
        for (at, end) in ends.iter().enumerate() {
            let last = at == 1;
            let block = end
                .as_ref()
                .and_then(|end| Some((end, blocks.get(&end.key)?.first()?)));
            let now = block.map(|(_, block)| (block.id, block.handles.clone()));
            let id = now.as_ref().map(|(id, _)| *id);
            let before = std::mem::replace(&mut fingers.hung.borrow_mut()[at], now);
            if let Some((_, handles)) = before.filter(|(before, _)| Some(*before) != id)
                && let Some(hung) = handles.hung.get()
            {
                hung[at].put(last, None);
            }
            let Some((end, block)) = block else {
                continue;
            };
            set(&block.handles.wanted, true);
            if let Some(hung) = block.handles.hung.get() {
                let place = block.reveal.place(&block.nav, end.offset, last);
                hung[at].put(
                    last,
                    place.map(|place| {
                        let mut rtl = false;
                        block
                            .nav
                            .laid(&mut |text| rtl = text.reads_left(end.offset, last));
                        (place, rtl)
                    }),
                );
            }
        }
    }

    /// Returns both ends in text order once each lies in its text.
    fn clamped_ends(&self) -> Option<Ends<K>> {
        self.clamp_ends();
        let order = Rc::clone(&self.order.borrow());
        self.ends_in(&order).map(|(start, end)| [start, end])
    }

    /// Selects what a finger chose and leaves the handles there.
    fn select_by_finger(&self, [anchor, focus]: Ends<K>) {
        self.moved();
        *self.anchor.borrow_mut() = Some(anchor);
        *self.focus.borrow_mut() = Some(focus);
        *self.stepped.borrow_mut() = None;
        self.update();
    }

    /// Lets the next drag move the last end, or the first one.
    fn grab(&self, last: bool) {
        let Some([start, end]) = self.clamped_ends() else {
            return;
        };
        self.fingers.drag(Dragged::End(last), None);
        self.select_by_finger(if last { [start, end] } else { [end, start] });
    }

    /// Follows the finger to `at` of the block of `key`, while one drags the
    /// selection, and returns whether it does.
    pub(super) fn follow_finger(&self, key: &K, at: Point) -> bool {
        let fingers = &self.fingers;
        let Some(dragged) = fingers.dragged.get() else {
            return false;
        };
        self.clamp_ends();
        let ends = (self.anchor.borrow().clone(), self.focus.borrow().clone());
        let (Some(anchor), Some(focus)) = ends else {
            return true;
        };
        let to = match dragged {
            Dragged::Words => self.by_words(key, at),
            Dragged::End(last) => self
                .by_end(key, at, last, [&anchor, &focus])
                .filter(|end| (&end.key, end.offset) != (&anchor.key, anchor.offset))
                .map(|end| [anchor.clone(), end]),
        };
        let before = [anchor, focus];
        let differs = |to: &Ends<K>| {
            let place = |end: &Endpoint<K>| (end.key.clone(), end.offset);
            to.each_ref().map(place) != before.each_ref().map(place)
        };
        if let Some(to) = to.filter(differs) {
            fingers.rests.change(before);
            self.select_by_finger(to);
        }
        true
    }

    /// Returns the word nearest to `at` in the block of `key`, and whether
    /// `at` lies on the text.
    fn word_near(&self, key: &K, at: Point) -> Option<(Range<usize>, bool)> {
        let content = (self.text_of)(key);
        let mut near = None;
        self.nav_of(key)?.laid(&mut |text| {
            let mut word = 0..0;
            let found = find_word(at.x, at.y, |x, y| {
                word = text.word_at(x, y);
                let mut rects = Vec::new();
                text.rects_in(word.clone(), EVERYWHERE, &mut |rect| rects.push(rect));
                let blank = content
                    .get(word.clone())
                    .is_none_or(|word| word.trim().is_empty());
                (rects, blank)
            });
            near = Some((word, found));
        });
        near
    }

    /// Returns the selection from the word of the long press to the word at
    /// `at` in the block of `key`.
    fn by_words(&self, key: &K, at: Point) -> Option<Ends<K>> {
        let word = self.fingers.word.borrow().clone()?;
        let order = Rc::clone(&self.order.borrow());
        let (under, _) = self.word_near(key, at)?;
        let [from, to] = [(under.start, false), (under.end, true)]
            .map(|(offset, last)| end_at(key.clone(), offset, last));
        let place = |end: &Endpoint<K>| Some((order.position(&end.key)?, end.offset));
        let [first, last] = word;
        let start = if place(&from)? < place(&first)? {
            return Some([last, from]);
        } else {
            first
        };
        Some([
            start,
            if place(&to)? > place(&last)? {
                to
            } else {
                last
            },
        ])
    }

    /// Returns where the `last` end or the first one goes for a finger at `at`
    /// in the block of `key`. It never goes past the other end, and coming from
    /// another block it enters this one at the edge that is nearer to there.
    fn by_end(
        &self,
        key: &K,
        at: Point,
        last: bool,
        [other, held]: [&Endpoint<K>; 2],
    ) -> Option<Endpoint<K>> {
        let order = Rc::clone(&self.order.borrow());
        let [to, there, from] = [key, &other.key, &held.key].map(|key| order.position(key));
        let (to, there, from) = (to?, there?, from?);
        let outwards = |a: usize, b: usize| if last { a > b } else { a < b };
        let mut end = None;
        if outwards(there, to) {
            self.nav_of(&other.key)?.laid(&mut |text| {
                end = text
                    .cluster_beside(other.offset, last)
                    .map(|beside| beside.far);
            });
            return Some(end_at(other.key.clone(), end?, last));
        }
        let nav = self.nav_of(key)?;
        let held = Held {
            at: if to == from {
                held.offset
            } else if (to > from) == last {
                if last { 0 } else { nav.len()? }
            } else if last {
                nav.len()?
            } else {
                0
            },
            last,
            enters: to != from,
            other: (to == there).then_some(other.offset),
        };
        let mut lead = self.fingers.lead.get();
        nav.laid(&mut |text| end = text.follow(held, at.x, at.y, &mut lead));
        self.fingers.lead.set(lead);
        Some(end_at(key.clone(), end?, last))
    }

    /// Ends the drag of a finger when a block with an end of the selection is
    /// not in the order any more.
    pub(super) fn end_lost_drag(&self, order: &Order<K>) {
        let gone = |end: &Endpoint<K>| order.position(&end.key).is_none();
        let lost = [&self.anchor, &self.focus]
            .iter()
            .any(|end| end.borrow().as_ref().is_some_and(gone));
        if lost {
            self.fingers.dragged.set(None);
        }
    }
}

fn end_at<K>(key: K, offset: usize, last: bool) -> Endpoint<K> {
    Endpoint {
        key,
        offset,
        affinity: if last {
            TextAffinity::Upstream
        } else {
            TextAffinity::Downstream
        },
    }
}

/// The selection of a scope as a finger changes it.
pub(super) struct ByTouch<K>(pub(super) Rc<Scope<K>>);

impl<K: Clone + Eq + Hash + 'static> ByTouch<K> {
    /// Follows the focus of the window, without which no handle shows.
    fn watch(&self) {
        let fingers = &self.0.fingers;
        fingers.watch.get_or_init(|| {
            let scope = Rc::downgrade(&self.0);
            RenderEffect::new(move || {
                let active = window::focused();
                if let Some(scope) = scope.upgrade() {
                    scope.fingers.active.set(active);
                    scope.place_handles();
                }
            })
        });
    }
}

impl<K: Clone + Eq + Hash + 'static> TouchSelection for ByTouch<K> {
    fn touch(&self) -> TextTouch {
        let fingers = &self.0.fingers;
        if fingers.dragged.get().is_some() {
            TextTouch::Drags
        } else if fingers.menu.get() && fingers.active.get() {
            TextTouch::Menu
        } else {
            TextTouch::Idle
        }
    }

    fn long_press(&self) -> bool {
        let scope = &self.0;
        let Some(hit) = scope.over.take() else {
            return false;
        };
        let (key, at) = (hit.at.key, hit.point);
        let Some((word, true)) = scope.word_near(&key, at) else {
            return false;
        };
        let ends = [(word.start, false), (word.end, true)]
            .map(|(offset, last)| end_at(key.clone(), offset, last));
        *scope.fingers.word.borrow_mut() = Some(ends.clone());
        scope.fingers.drag(Dragged::Words, Some(Point::default()));
        self.watch();
        scope.select_by_finger(ends);
        true
    }

    fn let_go(&self, lifted: bool) {
        let fingers = &self.0.fingers;
        fingers.dragged.set(None);
        if let Some(ends) = fingers.rests.back().filter(|_| lifted) {
            self.0.select_by_finger(ends);
        }
        fingers.menu.set(lifted);
    }

    fn held(&self) -> Option<(WidgetId, Rect)> {
        let scope = &self.0;
        let focus = scope.focus.borrow().clone()?;
        let blocks = scope.blocks.borrow();
        let block = blocks.get(&focus.key)?.first()?;
        let order = Rc::clone(&scope.order.borrow());
        let last = scope
            .ends_in(&order)
            .is_none_or(|(_, end)| (&end.key, end.offset) == (&focus.key, focus.offset));
        let mut line = None;
        block
            .nav
            .laid(&mut |text| line = Some(text.caret_at(focus.offset, last)));
        block.handles.node.get().zip(line)
    }

    fn aim(&self, finger: Point, went: Point, line: Option<Rect>) -> (Point, bool) {
        let fingers = &self.0.fingers;
        fingers.rests.moved(went);
        let Some(line) = line else {
            let lift = fingers.lift.get().unwrap_or_default();
            let target = Point {
                x: finger.x + lift.x,
                y: finger.y + lift.y,
            };
            return (target, false);
        };
        let middle = (line.y0 + line.y1) * 0.5;
        let lift = fingers.lift.get().unwrap_or(Point {
            x: line.x0 - (finger.x - went.x),
            y: middle - (finger.y - went.y),
        });
        let pull = Pull {
            at: finger,
            down: went.y,
            line: (line.y0, line.y1),
            rows: true,
            handle: matches!(fingers.dragged.get(), Some(Dragged::End(_))),
        };
        let lift = pull.lift(lift);
        fingers.lift.set(Some(lift));
        let y = finger.y + lift.y;
        let stays = pull.stays(y);
        let target = Point {
            x: finger.x + lift.x,
            y: if stays { middle } else { y },
        };
        (target, stays)
    }

    fn end(&self, all: bool) {
        let scope = &self.0;
        let selected = scope.anchor.borrow().is_some() || scope.focus.borrow().is_some();
        if selected && (all || scope.fingers.made.get()) {
            scope.clear();
        }
    }

    fn select_all(&self) {
        self.0.select_all();
        self.0.fingers.made.set(true);
        self.0.fingers.menu.set(true);
        self.watch();
        self.0.place_handles();
    }

    fn is_whole(&self) -> bool {
        let scope = &self.0;
        let order = Rc::clone(&scope.order.borrow());
        let Some((start, end)) = scope.ends_in(&order) else {
            return false;
        };
        order.position(&start.key) == Some(0)
            && start.offset == 0
            && order.last().is_some_and(|last| last == end.key)
            && end.offset >= scope.text_len(&end.key)
    }

    fn close_menu(&self) {
        self.0.fingers.menu.set(false);
    }

    fn revision(&self) -> u64 {
        self.0.fingers.revision.get()
    }

    fn selected(&self, rows: &dyn Fn(WidgetId) -> Option<(f32, f32)>) -> Vec<(WidgetId, Rect)> {
        let scope = &self.0;
        let order = Rc::clone(&scope.order.borrow());
        let Some((start, end)) = scope.ends_in(&order) else {
            return Vec::new();
        };
        let blocks = scope.blocks.borrow();
        let parts = blocks.iter().filter_map(|(key, blocks)| {
            let block = blocks.first()?;
            let node = block.handles.node.get()?;
            let rows = rows(node)?;
            let range = block_range(&order, &start, &end, key)?;
            let range = range.start..range.end.min(block.nav.len()?);
            let mut part: Option<Rect> = None;
            block.nav.laid(&mut |text| {
                text.rects_in(range.clone(), rows, &mut |rect| {
                    part = Some(part.map_or(rect, |part| part.union(rect)));
                });
            });
            Some(node).zip(part)
        });
        parts.collect()
    }
}

/// Every line of a text.
const EVERYWHERE: (f32, f32) = (f32::NEG_INFINITY, f32::INFINITY);

fn rects_in<B: Brush>(
    layout: &parley::Layout<B>,
    range: Range<usize>,
    rows: (f32, f32),
    emit: &mut dyn FnMut(Rect),
) {
    selection_rects(layout, range, layout.is_rtl(), |rect, _| {
        if rect.y1 >= rows.0 && rect.y0 <= rows.1 {
            emit(rect);
        }
    });
}

fn rtl_in<B: Brush>(layout: &parley::Layout<B>, x: f32, y: f32) -> bool {
    Cluster::from_point(layout, x, y).is_some_and(|(cluster, _)| cluster.is_rtl())
}

impl Laid for &TextLayout {
    fn byte_at(&mut self, x: f32, y: f32) -> usize {
        label_hit((), self, Point { x, y }).at.offset
    }

    fn caret_at(&mut self, byte: usize, last: bool) -> Rect {
        caret_in(
            &self.layout,
            byte,
            last,
            None::<fn(usize) -> f32>,
            self.last_cut(),
        )
    }

    fn cluster_beside(&mut self, byte: usize, after: bool) -> Option<Beside> {
        beside_in(&self.layout, byte, after)
    }

    fn word_at(&mut self, x: f32, y: f32) -> Range<usize> {
        label_hit((), self, Point { x, y }).word
    }

    fn word_end(&mut self, byte: usize, last: bool) -> usize {
        word_end_in(&self.layout, byte, len_in(&self.layout), last)
    }

    fn rtl_at(&mut self, x: f32, y: f32) -> bool {
        rtl_in(&self.layout, x, y)
    }

    fn rects_in(&mut self, range: Range<usize>, rows: (f32, f32), emit: &mut dyn FnMut(Rect)) {
        let (shown, rtl) = (Some(self.size().height), self.layout.is_rtl());
        shown_rects(&self.layout, range, shown, rtl, self.last_cut(), |rect| {
            if rect.y1 >= rows.0 && rect.y0 <= rows.1 {
                emit(rect);
            }
        });
    }
}

/// Every offset is one of the source. An image is one character of it.
impl Laid for &RichLayout {
    fn byte_at(&mut self, x: f32, y: f32) -> usize {
        rich_hit((), self, Point { x, y }).at.offset
    }

    fn caret_at(&mut self, byte: usize, last: bool) -> Rect {
        caret_in(
            &self.layout,
            self.shaped_offset(byte),
            last,
            None::<fn(usize) -> f32>,
            None,
        )
    }

    fn cluster_beside(&mut self, byte: usize, after: bool) -> Option<Beside> {
        let mut shaped = self.shaped_offset(byte);
        loop {
            let mut beside = beside_in(&self.layout, shaped, after)?;
            let next = beside.far;
            beside.far = self.source_offset(next);
            if beside.far != byte {
                return Some(beside);
            }
            if next == shaped {
                return None;
            }
            shaped = next;
        }
    }

    fn word_at(&mut self, x: f32, y: f32) -> Range<usize> {
        rich_hit((), self, Point { x, y }).word
    }

    fn word_end(&mut self, byte: usize, last: bool) -> usize {
        let len = self.layout.text_len();
        self.source_offset(word_end_in(
            &self.layout,
            self.shaped_offset(byte),
            len,
            last,
        ))
    }

    fn rtl_at(&mut self, x: f32, y: f32) -> bool {
        rtl_in(&self.layout, x, y)
    }

    fn rects_in(&mut self, range: Range<usize>, rows: (f32, f32), emit: &mut dyn FnMut(Rect)) {
        let range = self.shaped_offset(range.start)..self.shaped_offset(range.end);
        rects_in(&self.layout, range, rows, emit);
    }
}
