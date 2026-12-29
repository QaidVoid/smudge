use std::cell::Cell;
use std::rc::Rc;

use smudge_core::element::{Element, KeepAlive, Layer, Placement, Slot, for_each};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Handled, Key, KeyEvent};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Memo, RenderEffect, RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Edges, Length, Overflow, px};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::widget_text::WidgetText;
use smudge_core::window::{Cursor, ResizeEdge};
use smudge_text::sign;

use super::layout::{MIN_FLOAT_HEIGHT, MIN_FLOAT_WIDTH};
use super::widget::{State, fill};
use super::{keyboard, strip};
use crate::signal;

/// How far the edges of a floating panel reach inward at least, in logical
/// pixels, so a panel without padding can still be resized.
const EDGE: f32 = 5.0;
const STEP: f32 = 8.0;

pub(super) fn mount(state: Rc<State>, store: KeepAlive) -> Element<Slot> {
    let list = Rc::clone(&state);
    let keys = Memo::new(move || {
        list.layout.with(|layout| {
            layout
                .floating()
                .iter()
                .map(|group| group.panel().to_owned())
                .collect::<Vec<_>>()
        })
    });
    for_each(
        move || keys.get(),
        Clone::clone,
        move |key| {
            let placement_state = Rc::clone(&state);
            let placement_key = key.clone();
            let state = Rc::clone(&state);
            let store = store.clone();
            panel().overlay_in(
                Layer::Floating,
                signal(true),
                move || {
                    Placement::Window(
                        placement_state
                            .floating_rect(&placement_key)
                            .unwrap_or_default()
                            .origin(),
                    )
                },
                move || shell(Rc::clone(&state), &store, key.clone()),
            )
        },
    )
    .absolute()
    .width(px(0.0))
    .height(px(0.0))
}

struct Mode {
    original: Rect,
    pending: Option<Rect>,
    resize: bool,
}

pub(super) struct Window {
    state: Rc<State>,
    key: String,
    frame: Rc<Cell<Rect>>,
    mode: Cell<Option<Mode>>,
}

impl Window {
    pub(super) fn begin(&self, resize: bool) {
        let Some(original) = self.state.floating_rect(&self.key) else {
            return;
        };
        self.mode.set(Some(Mode {
            original,
            pending: None,
            resize,
        }));
        self.state.focus_for(&self.key).tab.request_focus(None);
        let help = if resize {
            WidgetText::DOCK_RESIZE_HELP
        } else {
            WidgetText::DOCK_MOVE_HELP
        };
        let panel = self.state.title(&self.key);
        self.state.announce(help.with(&[("panel", &panel)]));
    }

    pub(super) fn end(&self) {
        self.mode.set(None);
    }

    pub(super) fn key(&self, event: &KeyEvent) -> Handled {
        if !event.pressed {
            return Handled::No;
        }
        let Some(mut mode) = self.mode.take() else {
            return Handled::No;
        };
        let (x, y) = match event.key {
            Key::Enter if !event.repeat => return Handled::Yes,
            Key::Escape => {
                self.state.set_floating_rect(&self.key, mode.original);
                return Handled::Yes;
            }
            Key::ArrowLeft => (-STEP, 0.0),
            Key::ArrowRight => (STEP, 0.0),
            Key::ArrowUp => (0.0, -STEP),
            Key::ArrowDown => (0.0, STEP),
            _ => {
                self.mode.set(Some(mode));
                return Handled::No;
            }
        };
        let edge = mode.resize.then_some(ResizeEdge::SouthEast);
        let rect = mode.pending.unwrap_or_else(|| self.frame.get());
        let requested = change_rect(rect, edge, Point { x, y });
        if self.state.set_floating_rect(&self.key, requested) {
            mode.pending = Some(requested);
        }
        self.mode.set(Some(mode));
        Handled::Yes
    }

    pub(super) fn grip(self: &Rc<Self>) -> Element<impl Widget> {
        self.handle(None).style_name("dock-grip").child(sign("⋮"))
    }

    fn handle(self: &Rc<Self>, edge: Option<ResizeEdge>) -> Element<Frame> {
        let rect = Rc::new(Cell::new(Rect::default()));
        let at = Rc::clone(&rect);
        let position = move |local: Point| {
            let origin = at.get().origin();
            Point {
                x: local.x + origin.x,
                y: local.y + origin.y,
            }
        };
        let drag = Rc::new(Cell::new(None::<(Rect, Point)>));
        let start = Rc::clone(&drag);
        let end = Rc::clone(&drag);
        let cancelled = Rc::clone(&drag);
        let window = Rc::clone(self);
        let moving = Rc::clone(self);
        let origin = position.clone();
        Element::new(Frame(rect))
            .keeps_focus()
            .on_pointer_down(move |local| {
                window.end();
                start.set(Some((window.frame.get(), origin(local))));
            })
            .on_pointer_move(move |local| {
                if let Some((rect, start)) = drag.get() {
                    let now = position(local);
                    let delta = Point {
                        x: now.x - start.x,
                        y: now.y - start.y,
                    };
                    moving
                        .state
                        .set_floating_rect(&moving.key, change_rect(rect, edge, delta));
                }
            })
            .on_pointer_up(move |_| end.set(None))
            .on_pointer_cancel(move || cancelled.set(None))
    }
}

struct Frame(Rc<Cell<Rect>>);

impl Widget for Frame {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        self.0.set(cx.rect);
        Panel.paint(cx, out);
    }
}

/// The box of a floating panel.
struct Shell {
    frame: Frame,
    edges: Rc<FrameEdges>,
}

impl Widget for Shell {
    fn laid_out(&mut self, _rect: Rect, content: Rect) {
        self.edges.content.set(content);
        self.edges.measure();
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        self.frame.paint(cx, out);
    }
}

/// Measures the padding of a floating panel, which its edges take the presses
/// of.
struct FrameEdges {
    /// The box of the frame's content.
    content: Cell<Rect>,
    /// The top left corner inside the frame's border.
    start: Cell<Point>,
    /// The bottom right corner inside the frame's border.
    end: Cell<Point>,
    /// How far each edge reaches inward.
    reach: RwSignal<Edges<f32>>,
}

impl FrameEdges {
    fn new() -> Self {
        Self {
            content: Cell::default(),
            start: Cell::default(),
            end: Cell::default(),
            reach: signal(Edges::all(EDGE)),
        }
    }

    fn measure(&self) {
        let (content, start, end) = (self.content.get(), self.start.get(), self.end.get());
        let reach = Edges {
            top: (content.y0 - start.y).max(EDGE),
            right: (end.x - content.x1).max(EDGE),
            bottom: (end.y - content.y1).max(EDGE),
            left: (content.x0 - start.x).max(EDGE),
        };
        if self.reach.read(|current| *current != reach) {
            self.reach.set(reach);
        }
    }
}

fn shell(state: Rc<State>, store: &KeepAlive, key: String) -> Element<Shell> {
    let window = Rc::new(Window {
        state: Rc::clone(&state),
        key: key.clone(),
        frame: Rc::new(Cell::new(Rect::default())),
        mode: Cell::new(None),
    });
    let applied = Rc::clone(&window);
    RenderEffect::new(move || {
        applied.state.floating_rect(&applied.key);
        if let Some(mut mode) = applied.mode.take() {
            mode.pending = None;
            applied.mode.set(Some(mode));
        }
    });
    let keys = {
        let key = key.clone();
        Memo::new(move || vec![key.clone()])
    };
    let width = Rc::clone(&window);
    let height = Rc::clone(&window);
    let title = Rc::clone(&window);
    let focus = Rc::clone(&window);
    let edges = Rc::new(FrameEdges::new());
    let mut frame = Element::new(Shell {
        frame: Frame(Rc::clone(&window.frame)),
        edges: Rc::clone(&edges),
    })
    .column()
    .width(move || {
        px(width
            .state
            .floating_rect(&width.key)
            .unwrap_or_default()
            .width())
    })
    .height(move || {
        px(height
            .state
            .floating_rect(&height.key)
            .unwrap_or_default()
            .height())
    })
    .overflow(Overflow::Clip)
    .style_name("dock-floating")
    .role(Role::Group)
    .accessible_label(move || title.state.title(&title.key))
    .on_unhandled_key(move |event| keyboard::group_key(&focus.state, None, Some(&focus.key), event))
    .child(strip::strip(None, state, keys, Some(Rc::clone(&window))))
    .child(fill(store.slot(key)));
    for edge in [
        ResizeEdge::North,
        ResizeEdge::South,
        ResizeEdge::West,
        ResizeEdge::East,
        ResizeEdge::NorthWest,
        ResizeEdge::NorthEast,
        ResizeEdge::SouthWest,
        ResizeEdge::SouthEast,
    ] {
        let (across, down) = (edges.reach.clone(), edges.reach.clone());
        let inset = edges.reach.clone();
        let corner = Rc::clone(&edges);
        let handle = window
            .handle(Some(edge))
            .absolute()
            .cursor(Cursor::Resize(edge))
            .inset(move || handle_inset(edge, inset.get()))
            .width(move || match sides(edge).0 {
                Side::Start => px(across.get().left),
                Side::End => px(across.get().right),
                Side::Between => Length::Auto,
            })
            .height(move || match sides(edge).1 {
                Side::Start => px(down.get().top),
                Side::End => px(down.get().bottom),
                Side::Between => Length::Auto,
            })
            .on_layout(move |rect| {
                match edge {
                    ResizeEdge::NorthWest => corner.start.set(rect.origin()),
                    ResizeEdge::SouthEast => corner.end.set(Point {
                        x: rect.x1,
                        y: rect.y1,
                    }),
                    _ => return,
                }
                corner.measure();
            });
        frame = frame.child(handle);
    }
    frame
}

/// Where a resize handle sits along one axis of its floating panel.
enum Side {
    /// At the left or the top.
    Start,
    /// At the right or the bottom.
    End,
    /// From one corner to the other.
    Between,
}

/// Returns where the handle of `edge` sits across and down the panel.
fn sides(edge: ResizeEdge) -> (Side, Side) {
    use ResizeEdge::*;
    let across = match edge {
        West | NorthWest | SouthWest => Side::Start,
        East | NorthEast | SouthEast => Side::End,
        North | South => Side::Between,
    };
    let down = match edge {
        North | NorthWest | NorthEast => Side::Start,
        South | SouthWest | SouthEast => Side::End,
        West | East => Side::Between,
    };
    (across, down)
}

/// Places the handle of `edge`, with the sides between the corners.
fn handle_inset(edge: ResizeEdge, reach: Edges<f32>) -> Edges<Length> {
    let (across, down) = sides(edge);
    let (left, right) = match across {
        Side::Start => (px(0.0), Length::Auto),
        Side::End => (Length::Auto, px(0.0)),
        Side::Between => (px(reach.left), px(reach.right)),
    };
    let (top, bottom) = match down {
        Side::Start => (px(0.0), Length::Auto),
        Side::End => (Length::Auto, px(0.0)),
        Side::Between => (px(reach.top), px(reach.bottom)),
    };
    Edges {
        top,
        right,
        bottom,
        left,
    }
}

fn change_rect(mut rect: Rect, edge: Option<ResizeEdge>, delta: Point) -> Rect {
    use ResizeEdge::*;
    let Some(edge) = edge else {
        return rect.translated(delta);
    };
    if matches!(edge, West | NorthWest | SouthWest) {
        rect.x0 = (rect.x0 + delta.x).min(rect.x1 - MIN_FLOAT_WIDTH);
    }
    if matches!(edge, East | NorthEast | SouthEast) {
        rect.x1 = (rect.x1 + delta.x).max(rect.x0 + MIN_FLOAT_WIDTH);
    }
    if matches!(edge, North | NorthEast | NorthWest) {
        rect.y0 = (rect.y0 + delta.y).min(rect.y1 - MIN_FLOAT_HEIGHT);
    }
    if matches!(edge, South | SouthEast | SouthWest) {
        rect.y1 = (rect.y1 + delta.y).max(rect.y0 + MIN_FLOAT_HEIGHT);
    }
    rect
}
