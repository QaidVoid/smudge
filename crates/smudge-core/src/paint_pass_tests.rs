use std::rc::Rc;

use crate::damage::DamageAccumulator;
use crate::geometry::{Color, Corners, PixelRect, Rect, Size};
use crate::paint::{DisplayItem, DisplayList, External, ExternalId, PaintOp};
use crate::style::{Align, Direction, Length, Overflow, Style};
use crate::tree::WidgetTree;
use crate::widget::{PaintCx, Panel, Widget};

/// A widget that paints a fixed 30 by 10 mark at its origin whatever its size,
/// the way text paints from the top left of its node.
struct Mark;

impl Widget for Mark {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(PaintOp::FillRect {
            rect: Rect::new(cx.rect.x0, cx.rect.y0, cx.rect.x0 + 30.0, cx.rect.y0 + 10.0),
            radius: Corners::ZERO,
            brush: Color::BLACK.into(),
        });
    }
}

struct ExternalMark(Rc<External>);

impl ExternalMark {
    fn new(generation: u64) -> Self {
        Self(Rc::new(External::new(7, generation, None, None)))
    }
}

impl Widget for ExternalMark {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(PaintOp::External {
            rect: cx.rect,
            radius: Corners::ZERO,
            id: cx.register_external(Rc::clone(&self.0)),
        });
    }

    fn paint_inside(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        self.paint(cx, out);
    }
}

fn external_ids(tree: &mut WidgetTree) -> Vec<ExternalId> {
    let mut list = DisplayList::new();
    tree.build_display_list(&mut list);
    list.items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::External { id, .. }) => Some(*id),
            _ => None,
        })
        .collect()
}

/// The viewport every test lays its tree out for.
const VIEWPORT: Size = Size {
    width: 200.0,
    height: 100.0,
};

/// A style with a fixed size and nothing else.
fn fixed(width: f32, height: f32) -> Style {
    let mut style = Style::default();
    style.layout.width = Length::px(width);
    style.layout.height = Length::px(height);
    style
}

/// A style with a fixed size and a background, which paints one rectangle.
fn boxed(width: f32, height: f32) -> Style {
    let mut style = fixed(width, height);
    style.paint.background = Some(Color::BLACK.into());
    style
}

/// A style that packs its children against the start of both axes, so their
/// positions do not depend on how the engine distributes leftover space.
fn packing() -> Style {
    let mut style = Style::default();
    style.layout.align_items = Some(Align::Start);
    style
}

/// Paints the tree as a frame does at `scale`, returning how many nodes
/// painted and the physical damage, and leaves the accumulator empty for the
/// next frame.
fn paint_frame_at(
    tree: &mut WidgetTree,
    damage: &mut DamageAccumulator,
    scale: f32,
) -> (u32, Vec<PixelRect>) {
    let (painted, _) = tree.paint(damage);
    let rects = damage
        .finish(
            scale,
            (VIEWPORT.width * scale) as u32,
            (VIEWPORT.height * scale) as u32,
        )
        .to_vec();
    damage.clear();
    (painted, rects)
}

/// Paints the tree as a frame does at a scale of one.
fn paint_frame(tree: &mut WidgetTree, damage: &mut DamageAccumulator) -> (u32, Vec<PixelRect>) {
    paint_frame_at(tree, damage, 1.0)
}

/// Returns `true` when one of the damaged rectangles covers `rect` entirely.
fn covers(damage: &[PixelRect], rect: PixelRect) -> bool {
    damage.iter().any(|out| out.contains_rect(rect))
}

#[test]
fn changing_a_box_color_damages_exactly_its_rect() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let mut style = boxed(50.0, 20.0);
    style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(30.0).into();
    style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .top = Length::px(10.0).into();
    let card = tree.insert(Some(root), Box::new(Panel), style);

    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    let (_, first) = paint_frame(&mut tree, &mut damage);
    let rect = PixelRect {
        x: 30,
        y: 10,
        width: 50,
        height: 20,
    };
    assert_eq!(first, vec![rect], "the box paints its own rectangle");

    tree.apply_paint(card, |paint| paint.background = Some(Color::WHITE.into()));
    let (painted, second) = paint_frame(&mut tree, &mut damage);

    assert_eq!(painted, 1, "only the changed box repaints");
    assert_eq!(
        second,
        vec![rect],
        "the box repaints exactly where it painted before"
    );
}

#[test]
fn external_content_that_paints_again_repaints_its_rect() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let view = Box::new(ExternalMark::new(1));
    let view = tree.insert(Some(root), view, fixed(50.0, 20.0));
    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);

    tree.mark(view, crate::tree::Dirty::Paint);
    let (_, repainted) = paint_frame(&mut tree, &mut damage);

    let rect = PixelRect {
        x: 0,
        y: 0,
        width: 50,
        height: 20,
    };
    assert_eq!(repainted, vec![rect]);
}

#[test]
fn moving_a_box_damages_its_old_and_new_rects() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let first = tree.insert(Some(root), Box::new(Panel), boxed(180.0, 20.0));
    tree.insert(Some(root), Box::new(Panel), boxed(20.0, 20.0));

    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);

    tree.apply_layout(first, |layout| layout.width = Length::px(20.0));
    assert!(tree.layout(VIEWPORT), "the narrower box runs layout again");
    let (painted, moved) = paint_frame(&mut tree, &mut damage);

    assert_eq!(painted, 2, "the resized box and the shifted box repaint");
    let old = PixelRect {
        x: 180,
        y: 0,
        width: 20,
        height: 20,
    };
    let new = PixelRect {
        x: 20,
        y: 0,
        width: 20,
        height: 20,
    };
    assert!(
        covers(&moved, old),
        "the area the shifted box left behind is damaged, got {moved:?}"
    );
    assert!(
        covers(&moved, new),
        "the area the shifted box moved to is damaged, got {moved:?}"
    );
}

#[test]
fn a_child_that_overflows_a_clipping_parent_is_damaged_only_inside_the_clip() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let mut style = fixed(80.0, 40.0);
    style.layout.overflow = Overflow::Clip;
    style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(20.0).into();
    style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .top = Length::px(10.0).into();
    let frame = tree.insert(Some(root), Box::new(Panel), style);
    tree.insert(Some(frame), Box::new(Panel), boxed(200.0, 200.0));

    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    let (_, first) = paint_frame(&mut tree, &mut damage);

    assert_eq!(
        first,
        vec![PixelRect {
            x: 20,
            y: 10,
            width: 80,
            height: 40,
        }],
        "the overflowing child damages only the part inside the parent's clip"
    );
}

#[test]
fn removing_a_node_damages_its_last_painted_bounds() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let card = tree.insert(Some(root), Box::new(Panel), boxed(50.0, 20.0));

    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);

    tree.remove(card);
    let (_, removed) = paint_frame(&mut tree, &mut damage);

    assert_eq!(
        removed,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 50,
            height: 20,
        }],
        "the pixels the removed node painted are damaged"
    );
}

#[test]
fn a_frame_with_no_dirty_nodes_paints_nothing() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    tree.insert(Some(root), Box::new(Panel), boxed(50.0, 20.0));

    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    let (painted, first) = paint_frame(&mut tree, &mut damage);
    assert_eq!(painted, 2, "the first frame paints the root and the box");
    assert!(!first.is_empty(), "the first frame damages what it painted");

    let (painted, second) = paint_frame(&mut tree, &mut damage);

    assert_eq!(painted, 0, "a clean tree paints no node");
    assert!(
        second.is_empty(),
        "a clean tree damages nothing, got {second:?}"
    );
}

#[test]
fn hiding_a_node_damages_only_where_it_painted() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let mut style = fixed(50.0, 20.0);
    style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(100.0).into();
    style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .top = Length::px(50.0).into();
    let mark = tree.insert(Some(root), Box::new(Mark), style);

    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);

    tree.apply_layout(mark, |layout| layout.hidden = true);
    tree.layout(VIEWPORT);
    let (_, hidden) = paint_frame(&mut tree, &mut damage);

    assert_eq!(
        hidden,
        vec![PixelRect {
            x: 100,
            y: 50,
            width: 30,
            height: 10,
        }],
        "the hidden node clears its old pixels and paints nowhere else"
    );
}

#[test]
fn repaint_replaces_only_the_registrations_of_the_widget_that_paints() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let first = tree.insert(
        Some(root),
        Box::new(ExternalMark::new(1)),
        fixed(20.0, 20.0),
    );
    tree.insert(
        Some(root),
        Box::new(ExternalMark::new(2)),
        fixed(20.0, 20.0),
    );
    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);

    let original = external_ids(&mut tree);
    let [outer, inner, other_outer, other_inner] = original.as_slice() else {
        panic!("each widget paints an external operation inside and outside its border");
    };
    assert_ne!(outer, inner, "even the same content gets two IDs");
    assert_ne!(other_outer, other_inner);
    for (&id, generation) in original.iter().zip([1, 1, 2, 2]) {
        let content = tree
            .externals()
            .get(id)
            .expect("the replay finds the content");
        assert_eq!(content.id, 7);
        assert_eq!(content.generation, generation);
    }

    tree.apply_paint(first, |paint| paint.opacity = 0.5);
    paint_frame(&mut tree, &mut damage);
    let updated = external_ids(&mut tree);
    assert_eq!(updated.len(), 4);
    assert_eq!(&updated[2..], &original[2..]);
    for (&old, &new) in original[..2].iter().zip(&updated[..2]) {
        assert!(tree.externals().get(old).is_none());
        assert_eq!(
            tree.externals().get(new).map(|content| content.generation),
            Some(1)
        );
    }
    for &id in &updated[2..] {
        assert_eq!(
            tree.externals().get(id).map(|content| content.generation),
            Some(2)
        );
    }
}

#[test]
fn hiding_or_removing_a_widget_releases_its_external_registrations() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let child = tree.insert(
        Some(root),
        Box::new(ExternalMark::new(1)),
        fixed(20.0, 20.0),
    );
    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    let original = external_ids(&mut tree);
    assert_eq!(original.len(), 2);

    tree.apply_layout(child, |layout| layout.hidden = true);
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    assert!(external_ids(&mut tree).is_empty());
    for id in original {
        assert!(tree.externals().get(id).is_none());
    }

    tree.apply_layout(child, |layout| layout.hidden = false);
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    let visible = external_ids(&mut tree);
    assert_eq!(visible.len(), 2);
    tree.remove(child);
    for id in visible {
        assert!(tree.externals().get(id).is_none());
    }
}

#[test]
fn detaching_a_kept_widget_preserves_its_cached_registrations() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let child = tree.insert(
        Some(root),
        Box::new(ExternalMark::new(1)),
        fixed(20.0, 20.0),
    );
    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    let original = external_ids(&mut tree);
    assert_eq!(original.len(), 2);

    tree.park_kept_child(child);
    assert!(external_ids(&mut tree).is_empty());
    for &id in &original {
        assert!(tree.externals().get(id).is_some());
    }

    tree.move_subtree(child, root, 0);
    tree.finish_kept_moves();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    assert_eq!(external_ids(&mut tree), original);
    for id in original {
        assert!(tree.externals().get(id).is_some());
    }
}

#[test]
fn a_node_cut_off_by_a_clip_damages_the_pixels_the_clip_edge_passes_through() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let mut frame_style = fixed(8.0, 2.0);
    frame_style.layout.overflow = Overflow::Clip;
    frame_style.layout.direction = Direction::Column;
    let frame = tree.insert(Some(root), Box::new(Panel), frame_style);
    let mut filler_style = fixed(8.0, 2.0);
    filler_style.layout.shrink = 0.0;
    tree.insert(Some(frame), Box::new(Panel), filler_style);
    let mut below_style = boxed(8.0, 2.0);
    below_style.layout.shrink = 0.0;
    let below = tree.insert(Some(frame), Box::new(Panel), below_style);

    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame_at(&mut tree, &mut damage, 1.25);

    tree.apply_paint(below, |paint| paint.background = Some(Color::WHITE.into()));
    let (_, repainted) = paint_frame_at(&mut tree, &mut damage, 1.25);

    assert_eq!(
        repainted,
        vec![PixelRect {
            x: 0,
            y: 2,
            width: 10,
            height: 1,
        }],
        "a node the clip cuts off still damages the pixel row the clip edge passes through"
    );
}

struct ParentColorMark;

impl Widget for ParentColorMark {
    fn uses_parent_text_color(&self) -> bool {
        true
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            brush: (cx
                .parent_text_color
                .map_or(Color::BLACK, |color| color.resolve(cx.theme)))
            .into(),
        });
    }
}

fn marker_colors(tree: &mut WidgetTree) -> Vec<Color> {
    let mut list = DisplayList::new();
    tree.build_display_list(&mut list);
    list.items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                brush: crate::brush::Brush::Solid(color),
                ..
            }) => Some(*color),
            _ => None,
        })
        .collect()
}

#[test]
fn a_retained_color_dependent_widget_repaints_when_its_parent_changes() {
    use crate::style::Position;

    let red = Color::rgb(200, 30, 40);
    let blue = Color::rgb(30, 80, 200);
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let container = |color: Color| {
        let mut style = fixed(70.0, 30.0);
        style.layout.position = Position::Absolute;
        style.text.color = Some(color.into());
        style
    };
    let first = tree.insert(Some(root), Box::new(Panel), container(red));
    let second = tree.insert(Some(root), Box::new(Panel), container(blue));
    let child = tree.insert(Some(first), Box::new(ParentColorMark), fixed(20.0, 20.0));
    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    let rect = tree.rect(child);
    assert_eq!(marker_colors(&mut tree), [red]);

    tree.move_subtree(child, second, 0);
    tree.finish_kept_moves();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    assert_eq!(tree.rect(child), rect, "geometry stays exactly the same");
    assert_eq!(
        marker_colors(&mut tree),
        [blue],
        "the retained node paints with its new parent's color"
    );
}

#[test]
fn an_overlay_root_does_not_read_its_hosts_text_color() {
    use crate::geometry::Point;
    use crate::reactive::RwSignal;
    use crate::tree::overlay::{Layer, Opening, Placement};

    let red = Color::rgb(200, 30, 40);
    let mut tree = WidgetTree::new();
    let mut host_style = packing();
    host_style.text.color = Some(red.into());
    let host = tree.insert(None, Box::new(Panel), host_style);
    let open = tree.owner(host).unwrap().with(|| RwSignal::new(true));
    tree.insert_overlay(
        host,
        None,
        Box::new(ParentColorMark),
        fixed(20.0, 20.0),
        Opening {
            placement: Placement::Window(Point::default()),
            open,
            passes_pointer: false,
            marks: false,
            layer: Layer::Popup,
        },
    );
    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    assert_eq!(
        marker_colors(&mut tree),
        [Color::BLACK],
        "an overlay starts a separate paint tree"
    );
}

#[test]
fn clipped_nodes_do_not_resolve_parent_colors_before_they_paint() {
    use crate::animation::Spring;
    use crate::theme::ColorToken;

    let custom = ColorToken("baseline-hidden-parent-text");
    let red = Color::rgb(180, 30, 55);
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Panel), packing());
    let mut hidden = fixed(45.0, 35.0);
    hidden.layout.hidden = true;
    hidden.text.color = Some(custom.into());
    let parent = tree.insert(Some(root), Box::new(Panel), hidden);
    tree.set_transition(parent, Spring::SMOOTH);
    tree.insert(Some(parent), Box::new(ParentColorMark), fixed(20.0, 20.0));
    let mut damage = DamageAccumulator::new();
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    assert!(
        marker_colors(&mut tree).is_empty(),
        "the hidden subtree never paints"
    );

    let slot = tree.reserve_app_stylesheet();
    tree.replace_app_stylesheet(
        slot,
        crate::stylesheet::Stylesheet::new().tokens(|t| {
            t.color(custom, red);
        }),
    );
    tree.apply_layout(parent, |layout| layout.hidden = false);
    tree.layout(VIEWPORT);
    paint_frame(&mut tree, &mut damage);
    assert_eq!(marker_colors(&mut tree), [red]);
}
