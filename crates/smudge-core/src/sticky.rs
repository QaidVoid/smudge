//! Children that stick to an edge of the scroll view around them.
//!
//! The walk that writes the rectangles of the tree moves such a child, so what
//! paints, what takes the pointer and what a screen reader hears of all lie at
//! the same place. The move is an offset like that of a scroll, which keeps
//! the operations of the child, and no layout sees it.

use crate::geometry::{Point, Rect};
use crate::paint::Shift;
use crate::style::{Edge, Edges, Overflow, Position, WritingDirection};

use super::{Node, WidgetId, WidgetTree};

/// Where a child of a scroll view stays.
const ENDLESS: Rect = Rect {
    x0: f32::NEG_INFINITY,
    y0: f32::NEG_INFINITY,
    x1: f32::INFINITY,
    y1: f32::INFINITY,
};

/// Moves a child that sticks, as [`stick`] does.
type Stick = fn(&mut WidgetTree, WidgetId, Point, Shift) -> Shift;

/// Returns the part of a scroll view beside what sticks there, as [`beside`]
/// does.
pub(super) type Beside = fn(&WidgetTree, WidgetId, WidgetId, Rect, Rect) -> Rect;

/// How a node sticks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sticky {
    edge: Edge,
    /// How far the node is moved to stay in view.
    by: Point,
    /// Whether the node is in a scroll view, without which it does not stick.
    lifted: bool,
    /// The code that moves the node. The tree reaches it only through here, so
    /// an app in which nothing sticks does not contain it.
    stick: Stick,
}

impl Sticky {
    pub(crate) fn new(edge: Edge) -> Sticky {
        Sticky {
            edge,
            by: Point::default(),
            lifted: false,
            stick,
        }
    }

    /// Returns how far a node at `rect` moves to stay in `view` without
    /// leaving `area`, the box of its parent.
    fn reach(&self, rect: Rect, view: Rect, area: Rect, direction: WritingDirection) -> Point {
        let forth = |at: f32, end: f32, from: f32, limit: f32| {
            (from - at).max(0.0).min((limit - end).max(0.0))
        };
        let down = || forth(rect.y0, rect.y1, view.y0, area.y1);
        let up = || -forth(-rect.y1, -rect.y0, -view.y1, -area.y0);
        let right = || forth(rect.x0, rect.x1, view.x0, area.x1);
        let left = || -forth(-rect.x1, -rect.x0, -view.x1, -area.x0);
        let forward = direction == WritingDirection::LeftToRight;
        let (x, y) = match self.edge {
            Edge::Top => (0.0, down()),
            Edge::Bottom => (0.0, up()),
            Edge::Start if forward => (right(), 0.0),
            Edge::End if !forward => (right(), 0.0),
            Edge::Start | Edge::End => (left(), 0.0),
        };
        Point { x, y }
    }
}

impl Node {
    fn sticky(&self) -> Option<&Sticky> {
        self.handlers.watchers.as_ref()?.sticky.as_ref()
    }

    /// Returns how far the node is moved to stay in its scroll view.
    pub(super) fn stuck_by(&self) -> Point {
        self.sticky().map_or(Point::default(), |sticky| sticky.by)
    }

    /// Whether the node paints above its siblings because it can stick.
    pub(super) fn is_lifted(&self) -> bool {
        self.sticky().is_some_and(|sticky| sticky.lifted)
    }
}

/// The children of a node in the order that they paint in. When some stick, the
/// others have their turns in a first round and those in a second one.
pub(super) struct PaintOrder<'a> {
    tree: &'a WidgetTree,
    node: &'a Node,
    turns: std::ops::Range<usize>,
}

impl PaintOrder<'_> {
    /// Returns the next child from the end, or from the start.
    ///
    /// Several walks go through the children, and one copy of this serves them
    /// all on the web, where the size of the code counts.
    #[cfg_attr(target_family = "wasm", inline(never))]
    fn turn(&mut self, from_end: bool) -> Option<WidgetId> {
        let children = &self.node.children[..];
        loop {
            let turn = if from_end {
                self.turns.next_back()?
            } else {
                self.turns.next()?
            };
            let (above, at) = match turn.checked_sub(children.len()) {
                Some(at) => (true, at),
                None => (false, turn),
            };
            let child = *children.get(at)?;
            if !self.node.lifts || self.tree.nodes[child].is_lifted() == above {
                return Some(child);
            }
        }
    }
}

impl Iterator for PaintOrder<'_> {
    type Item = WidgetId;

    fn next(&mut self) -> Option<WidgetId> {
        self.turn(false)
    }
}

impl DoubleEndedIterator for PaintOrder<'_> {
    fn next_back(&mut self) -> Option<WidgetId> {
        self.turn(true)
    }
}

impl WidgetTree {
    /// Returns the children of `node` in the order that they paint in, which is
    /// also the order that the pointer finds them in from the last one. Those
    /// that can stick to the scroll view come after the others.
    pub(super) fn paint_order<'a>(&'a self, node: &'a Node) -> PaintOrder<'a> {
        let rounds = 1 + usize::from(node.lifts);
        PaintOrder {
            tree: self,
            node,
            turns: 0..node.children.len() * rounds,
        }
    }

    /// Returns the shift of `child` with what keeps it in its scroll view, for a
    /// child that sticks, and otherwise `shift`. `origin` and `shift` are those
    /// that its parent gives it.
    #[cfg_attr(target_family = "wasm", inline(never))]
    pub(super) fn stick(&mut self, child: WidgetId, origin: Point, shift: Shift) -> Shift {
        match self.nodes[child].sticky().map(|sticky| sticky.stick) {
            Some(stick) => stick(self, child, origin, shift),
            None => shift,
        }
    }

    /// Returns the inside of the nearest scroll view around `id`, in window
    /// coordinates.
    fn scroll_view_around(&self, id: WidgetId) -> Option<Rect> {
        let mut at = id;
        while !self.is_overlay_root(at) {
            at = self.nodes[at].parent?;
            let node = &self.nodes[at];
            if node.resolved.layout.overflow == Overflow::Scroll {
                return Some(node.paint_shift.rect(self.inside_border(at)));
            }
        }
        None
    }
}

/// Moves `child` along in its scroll view, with its subtree in the walk that
/// follows. It stays in the content box of its parent, but what a view scrolls
/// has no such limit.
fn stick(tree: &mut WidgetTree, child: WidgetId, origin: Point, mut shift: Shift) -> Shift {
    tree.beside_sticky = Some(beside);
    let node = &tree.nodes[child];
    let flows = node.resolved.layout.position == Position::Relative;
    let view = tree.scroll_view_around(child).filter(|_| flows);
    let parent = node.parent;
    let around = parent.map(|parent| &tree.nodes[parent]);
    let bound = around.filter(|node| node.resolved.layout.overflow != Overflow::Scroll);
    let area = bound.map_or(ENDLESS, |node| node.content);
    let node = &mut tree.nodes[child];
    let direction = node.resolved_direction;
    let (location, size) = (node.layout.location, node.layout.size);
    let watchers = node.handlers.watchers.as_mut();
    let sticky = watchers.and_then(|watchers| watchers.sticky.as_mut());
    let sticky = sticky.expect("the node was just seen to be sticky");
    let by = view.map_or(Point::default(), |view| {
        let (x, y) = (origin.x + location.x, origin.y + location.y);
        let rect = shift.rect(Rect::new(x, y, x + size.width, y + size.height));
        sticky.reach(rect, view, area, direction)
    });
    let lifted = view.is_some();
    let restacked = std::mem::replace(&mut sticky.lifted, lifted) != lifted;
    let moved = std::mem::replace(&mut sticky.by, by) != by;
    if let Some(parent) = parent {
        tree.nodes[parent].lifts |= lifted;
        if moved {
            tree.sticks = true;
            tree.forget_extent(parent);
            tree.redrawn(parent);
        }
    }
    if restacked {
        tree.queue_subtree_damage(child);
        tree.redrawn(child);
    }
    shift.push_offset(by);
    shift
}

/// Returns the part of `view`, in the scroll view `id`, that lies beside what
/// sticks there once `target` comes into view, or all of it when nothing is
/// left. The target is `from` or lies in it.
fn beside(tree: &WidgetTree, id: WidgetId, from: WidgetId, target: Rect, view: Rect) -> Rect {
    let mut covered = Edges::all(0.0);
    let mut inside = from;
    while inside != id {
        let Some(parent) = tree.pointer_parent(inside) else {
            break;
        };
        let node = &tree.nodes[parent];
        if parent != id && node.resolved.layout.overflow == Overflow::Scroll {
            covered = Edges::all(0.0);
        } else {
            cover(tree, node, inside, target, &mut covered);
        }
        inside = parent;
    }
    let whole = tree.nodes[id].paint_shift.rect(tree.inside_border(id));
    let mut free = view;
    if covered.left > 0.0 {
        free.x0 = free.x0.max(whole.x0 + covered.left);
    }
    if covered.top > 0.0 {
        free.y0 = free.y0.max(whole.y0 + covered.top);
    }
    if covered.right > 0.0 {
        free.x1 = free.x1.min(whole.x1 - covered.right);
    }
    if covered.bottom > 0.0 {
        free.y1 = free.y1.min(whole.y1 - covered.bottom);
    }
    if free.is_empty() { view } else { free }
}

/// Adds to `covered` how much of each edge the sticky children of `node` cover
/// once `target`, which lies in the child `inside`, comes into view.
fn cover(tree: &WidgetTree, node: &Node, inside: WidgetId, target: Rect, covered: &mut Edges<f32>) {
    for &child in node.children.iter().filter(|child| **child != inside) {
        let node = &tree.nodes[child];
        let Some(sticky) = node.sticky().filter(|sticky| sticky.lifted) else {
            continue;
        };
        let forward = node.resolved_direction == WritingDirection::LeftToRight;
        let own = node.rect.translated(Point {
            x: -sticky.by.x,
            y: -sticky.by.y,
        });
        let (width, height) = (own.width(), own.height());
        let (edge, size, near) = match sticky.edge {
            Edge::Top => (&mut covered.top, height, own.y0 < target.y0),
            Edge::Bottom => (&mut covered.bottom, height, own.y1 > target.y1),
            Edge::Start if forward => (&mut covered.left, width, own.x0 < target.x0),
            Edge::End if !forward => (&mut covered.left, width, own.x0 < target.x0),
            Edge::Start | Edge::End => (&mut covered.right, width, own.x1 > target.x1),
        };
        if near {
            *edge = edge.max(size);
        }
    }
}
