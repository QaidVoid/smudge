use std::cell::{Cell, RefCell};
use std::rc::Rc;

use proptest::prelude::*;

use crate::damage::DamageAccumulator;
use crate::geometry::{Color, Corners, PixelRect, Point, Rect, Size};
use crate::paint::PaintOp;
use crate::reactive::{RwSignal, Set};
use crate::style::{
    Align, Direction, Display, Edges, Justify, Length, Overflow, Position, Style, Track,
    WritingDirection,
};
use crate::tree::{Dirty, WidgetId, WidgetTree};
use crate::widget::{AvailableSpace, MeasureInput, PaintCx, Panel, Widget};

/// A widget with no measurement and no paint.
struct Empty;

impl Widget for Empty {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// A widget that always measures the same size.
struct Fixed(f32, f32);

impl Widget for Fixed {
    fn measure(&mut self, _input: MeasureInput) -> Option<Size> {
        Some(Size {
            width: self.0,
            height: self.1,
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// A widget that records the width it is offered and measures 10 by 10.
struct WidthRecorder(Rc<RefCell<Vec<AvailableSpace>>>);

impl Widget for WidthRecorder {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        self.0.borrow_mut().push(input.available_width);
        Some(Size {
            width: 10.0,
            height: 10.0,
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// A widget that records every measure input and measures 10 by 10.
struct InputRecorder(Rc<RefCell<Vec<MeasureInput>>>);

impl Widget for InputRecorder {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        self.0.borrow_mut().push(input);
        Some(Size {
            width: 10.0,
            height: 10.0,
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// A style with a fixed size and nothing else.
fn fixed(width: f32, height: f32) -> Style {
    let mut style = Style::default();
    style.layout.width = Length::px(width);
    style.layout.height = Length::px(height);
    style
}

/// Writes one `(depth, rect)` line per node, parents before children.
fn dump(tree: &WidgetTree, id: WidgetId, depth: usize, out: &mut String) {
    let rect = tree.rect(id).expect("the node is live");
    out.push_str(&format!(
        "{depth}: ({}, {}) {}x{}\n",
        rect.x0,
        rect.y0,
        rect.width(),
        rect.height()
    ));
    for &child in tree.children(id).expect("the node is live") {
        dump(tree, child, depth + 1, out);
    }
}

#[test]
fn a_paint_only_change_skips_layout() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(200.0, 100.0));
    let child = tree.insert(Some(root), Box::new(Empty), fixed(50.0, 20.0));

    assert!(
        tree.layout(Size {
            width: 200.0,
            height: 100.0,
        }),
        "the first pass runs the layout engine"
    );
    tree.clear_dirty();
    let runs = tree.layout_runs();

    tree.apply_paint(child, |paint| paint.background = Some(Color::BLACK.into()));

    assert!(
        !tree.layout(Size {
            width: 200.0,
            height: 100.0,
        }),
        "a paint change does not run the layout engine"
    );
    assert_eq!(tree.layout_runs(), runs, "the engine did not run again");
}

#[test]
fn widening_the_first_child_moves_and_marks_its_sibling() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(300.0, 100.0));
    let first = tree.insert(Some(root), Box::new(Empty), fixed(50.0, 20.0));
    let second = tree.insert(Some(root), Box::new(Empty), fixed(50.0, 20.0));

    tree.layout(Size {
        width: 300.0,
        height: 100.0,
    });
    tree.clear_dirty();
    assert_eq!(tree.rect(second).expect("the node is live").x0, 50.0);

    tree.apply_layout(first, |layout| layout.width = Length::px(120.0));
    assert!(tree.layout(Size {
        width: 300.0,
        height: 100.0,
    }));

    assert_eq!(
        tree.rect(second).expect("the node is live").x0,
        120.0,
        "the sibling starts after the wider child"
    );
    assert_eq!(
        tree.dirty(second),
        Some(Dirty::Paint),
        "the moved sibling must repaint"
    );
    tree.debug_assert_consistent();
}

#[test]
fn a_leaf_gets_its_measured_size() {
    let mut tree = WidgetTree::new();
    let mut root_style = fixed(200.0, 100.0);
    root_style.layout.align_items = Some(Align::Start);
    let root = tree.insert(None, Box::new(Empty), root_style);
    let leaf = tree.insert(Some(root), Box::new(Fixed(30.0, 12.0)), Style::default());

    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });

    assert_eq!(
        tree.rect(leaf),
        Some(Rect::new(0.0, 0.0, 30.0, 12.0)),
        "the leaf takes the size its widget measured"
    );
}

#[test]
fn nested_rects_match_the_snapshot() {
    let mut tree = WidgetTree::new();
    let mut root_style = Style::default();
    root_style.layout.direction = Direction::Column;
    root_style.layout.padding = Edges::all(Length::px(10.0).into()).into();
    let root = tree.insert(None, Box::new(Empty), root_style);

    let mut row_style = Style::default();
    row_style.layout.padding = Edges::all(Length::px(5.0).into()).into();
    let row = tree.insert(Some(root), Box::new(Empty), row_style);
    tree.insert(Some(row), Box::new(Fixed(30.0, 10.0)), Style::default());
    tree.insert(Some(row), Box::new(Fixed(20.0, 10.0)), Style::default());

    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });

    let mut out = String::new();
    dump(&tree, root, 0, &mut out);
    insta::assert_snapshot!("nested_rects", out);
}

#[test]
fn a_child_of_a_clipping_parent_is_clipped_to_the_parent() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(200.0, 100.0));
    let mut parent_style = fixed(80.0, 40.0);
    parent_style.layout.overflow = Overflow::Clip;
    let parent = tree.insert(Some(root), Box::new(Empty), parent_style);
    let child = tree.insert(Some(parent), Box::new(Empty), fixed(200.0, 200.0));

    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });

    let parent_rect = tree.rect(parent).expect("the node is live");
    let parent_clip = tree.clip(parent).expect("the node is live");
    assert_eq!(
        parent_clip,
        Rect::new(0.0, 0.0, 200.0, 100.0),
        "the root clip is the viewport"
    );
    assert_eq!(
        tree.clip(child),
        Some(parent_rect.intersect(parent_clip)),
        "the child is clipped to the parent rectangle inside the parent clip"
    );
}

/// A grid whose columns are named in pixels puts each child where its
/// column starts.
#[cfg(feature = "grid")]
#[test]
fn a_grid_places_its_children_where_their_columns_start() {
    let mut tree = WidgetTree::new();
    let mut grid_style = fixed(150.0, 20.0);
    grid_style.layout.display = Display::Grid;
    grid_style.layout.grid_columns = vec![Track::Px(100.0), Track::Px(50.0)];
    let root = tree.insert(None, Box::new(Empty), grid_style);
    let first = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 20.0));
    let second = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 20.0));

    tree.layout(Size {
        width: 150.0,
        height: 20.0,
    });

    assert_eq!(
        tree.rect(first),
        Some(Rect::new(0.0, 0.0, 40.0, 20.0)),
        "the first child sits in the first column"
    );
    assert_eq!(
        tree.rect(second),
        Some(Rect::new(100.0, 0.0, 140.0, 20.0)),
        "the second child sits where the second column starts"
    );
    tree.debug_assert_consistent();
}

/// Fractional columns share the space the fixed columns leave, and stretch
/// the children inside them.
#[cfg(feature = "grid")]
#[test]
fn fractional_columns_share_the_leftover_space() {
    let mut tree = WidgetTree::new();
    let mut grid_style = fixed(200.0, 20.0);
    grid_style.layout.display = Display::Grid;
    grid_style.layout.grid_columns = vec![Track::Fr(1.0), Track::Fr(3.0)];
    let root = tree.insert(None, Box::new(Empty), grid_style);
    let first = tree.insert(Some(root), Box::new(Empty), Style::default());
    let second = tree.insert(Some(root), Box::new(Empty), Style::default());

    tree.layout(Size {
        width: 200.0,
        height: 20.0,
    });

    assert_eq!(
        tree.rect(first),
        Some(Rect::new(0.0, 0.0, 50.0, 20.0)),
        "one share of the leftover space is 50 pixels, and the child
         stretches to it"
    );
    assert_eq!(
        tree.rect(second),
        Some(Rect::new(50.0, 0.0, 200.0, 20.0)),
        "three shares are 150 pixels wide"
    );
    tree.debug_assert_consistent();
}

/// A column that is not named in pixels is at least as wide as what it
/// holds and takes the space the named columns leave.
#[cfg(feature = "grid")]
#[test]
fn auto_columns_size_to_their_children() {
    let mut tree = WidgetTree::new();
    let mut grid_style = fixed(90.0, 10.0);
    grid_style.layout.display = Display::Grid;
    grid_style.layout.grid_columns = vec![Track::Auto, Track::Px(40.0)];
    let root = tree.insert(None, Box::new(Empty), grid_style);
    let first = tree.insert(Some(root), Box::new(Fixed(30.0, 10.0)), Style::default());
    let second = tree.insert(Some(root), Box::new(Fixed(60.0, 10.0)), Style::default());

    tree.layout(Size {
        width: 90.0,
        height: 10.0,
    });

    assert_eq!(
        tree.rect(first),
        Some(Rect::new(0.0, 0.0, 50.0, 10.0)),
        "the automatic column takes the 50 pixels the fixed column leaves,
         though the child measures 30"
    );
    assert_eq!(
        tree.rect(second),
        Some(Rect::new(50.0, 0.0, 90.0, 10.0)),
        "the fixed column starts after the automatic one, and the child
         stretches to it, not to what it measures"
    );
    tree.debug_assert_consistent();
}

/// The node's gap separates the tracks in both axes.
#[cfg(feature = "grid")]
#[test]
fn the_gap_applies_between_tracks() {
    let mut tree = WidgetTree::new();
    let mut grid_style = fixed(220.0, 20.0);
    grid_style.layout.display = Display::Grid;
    grid_style.layout.grid_columns = vec![Track::Px(100.0), Track::Px(100.0)];
    grid_style.layout.gap = (Size {
        width: 20.0,
        height: 8.0,
    })
    .into();
    let root = tree.insert(None, Box::new(Empty), grid_style);
    let first = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 20.0));
    let second = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 20.0));

    tree.layout(Size {
        width: 220.0,
        height: 20.0,
    });

    assert_eq!(
        tree.rect(first),
        Some(Rect::new(0.0, 0.0, 40.0, 20.0)),
        "the gap changes no first child"
    );
    assert_eq!(
        tree.rect(second),
        Some(Rect::new(120.0, 0.0, 160.0, 20.0)),
        "the second column starts a gap after the first ends"
    );
    tree.debug_assert_consistent();
}

/// A child that spans columns takes one cell per column and wraps onto a
/// row of its own.
#[cfg(feature = "grid")]
#[test]
fn a_child_spanning_columns_wraps_onto_its_own_row() {
    let mut tree = WidgetTree::new();
    let mut grid_style = fixed(100.0, 30.0);
    grid_style.layout.display = Display::Grid;
    grid_style.layout.grid_columns = vec![Track::Px(50.0), Track::Px(50.0)];
    let root = tree.insert(None, Box::new(Empty), grid_style);
    let first = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 10.0));
    let second = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 10.0));
    let mut wide_style = fixed(40.0, 10.0);
    wide_style.layout.column_span = 2;
    let wide = tree.insert(Some(root), Box::new(Empty), wide_style);

    tree.layout(Size {
        width: 100.0,
        height: 30.0,
    });

    assert_eq!(
        tree.rect(first),
        Some(Rect::new(0.0, 0.0, 40.0, 10.0)),
        "the first child takes the first cell"
    );
    assert_eq!(
        tree.rect(second),
        Some(Rect::new(50.0, 0.0, 90.0, 10.0)),
        "the second child takes the second cell"
    );
    assert_eq!(
        tree.rect(wide),
        Some(Rect::new(0.0, 15.0, 40.0, 25.0)),
        "the spanning child starts on the next row, whose automatic track
         stretches with the rest to fill the grid"
    );
    tree.debug_assert_consistent();
}

/// A child that spans rows leaves the children after it to fill the cells
/// beside it.
#[cfg(feature = "grid")]
#[test]
fn a_child_spanning_rows_leaves_the_cells_beside_it_free() {
    let mut tree = WidgetTree::new();
    let mut grid_style = fixed(80.0, 20.0);
    grid_style.layout.display = Display::Grid;
    grid_style.layout.grid_columns = vec![Track::Px(40.0), Track::Px(40.0)];
    let root = tree.insert(None, Box::new(Empty), grid_style);
    let mut tall_style = fixed(40.0, 10.0);
    tall_style.layout.row_span = 2;
    let tall = tree.insert(Some(root), Box::new(Empty), tall_style);
    let second = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 10.0));
    let third = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 10.0));

    tree.layout(Size {
        width: 80.0,
        height: 20.0,
    });

    assert_eq!(
        tree.rect(tall),
        Some(Rect::new(0.0, 0.0, 40.0, 10.0)),
        "the spanning child starts in the first cell"
    );
    assert_eq!(
        tree.rect(second),
        Some(Rect::new(40.0, 0.0, 80.0, 10.0)),
        "the second child takes the cell beside it"
    );
    assert_eq!(
        tree.rect(third),
        Some(Rect::new(40.0, 10.0, 80.0, 20.0)),
        "the third child takes the cell under the second"
    );
    tree.debug_assert_consistent();
}

/// A change to a template lays the grid and its children out again.
#[cfg(feature = "grid")]
#[test]
fn a_changed_template_lays_the_grid_out_again() {
    let mut tree = WidgetTree::new();
    let mut grid_style = fixed(200.0, 20.0);
    grid_style.layout.display = Display::Grid;
    grid_style.layout.grid_columns = vec![Track::Px(100.0), Track::Px(100.0)];
    let root = tree.insert(None, Box::new(Empty), grid_style);
    let first = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 20.0));
    let second = tree.insert(Some(root), Box::new(Empty), fixed(40.0, 20.0));

    tree.layout(Size {
        width: 200.0,
        height: 20.0,
    });
    tree.clear_dirty();

    tree.apply_layout(root, |layout| {
        layout.grid_columns = vec![Track::Px(50.0), Track::Px(150.0)]
    });
    assert!(
        tree.layout(Size {
            width: 200.0,
            height: 20.0,
        }),
        "a template change runs the layout engine"
    );

    assert_eq!(
        tree.rect(first),
        Some(Rect::new(0.0, 0.0, 40.0, 20.0)),
        "the first column stays where it was"
    );
    assert_eq!(
        tree.rect(second),
        Some(Rect::new(50.0, 0.0, 90.0, 20.0)),
        "the second column moved with the template"
    );
    assert_eq!(
        tree.dirty(second),
        Some(Dirty::Paint),
        "the moved child must repaint"
    );
    tree.debug_assert_consistent();
}

/// A form of label and field pairs lines every field up in its column.
#[cfg(feature = "grid")]
#[test]
fn a_two_column_form_lines_its_fields_up() {
    let mut tree = WidgetTree::new();
    let mut form_style = fixed(200.0, 60.0);
    form_style.layout.display = Display::Grid;
    form_style.layout.grid_columns = vec![Track::Px(70.0), Track::Px(110.0)];
    form_style.layout.gap = (Size {
        width: 0.0,
        height: 8.0,
    })
    .into();
    form_style.layout.padding = Edges::all(Length::px(10.0).into()).into();
    let root = tree.insert(None, Box::new(Empty), form_style);
    let name_label = tree.insert(Some(root), Box::new(Fixed(60.0, 16.0)), Style::default());
    let name_field = tree.insert(Some(root), Box::new(Fixed(100.0, 16.0)), Style::default());
    let mail_label = tree.insert(Some(root), Box::new(Fixed(60.0, 16.0)), Style::default());
    let mail_field = tree.insert(Some(root), Box::new(Fixed(100.0, 16.0)), Style::default());

    tree.layout(Size {
        width: 200.0,
        height: 60.0,
    });

    assert_eq!(
        tree.rect(name_label),
        Some(Rect::new(10.0, 10.0, 80.0, 26.0)),
        "the label stretches to the width of its column"
    );
    assert_eq!(
        tree.rect(name_field),
        Some(Rect::new(80.0, 10.0, 190.0, 26.0))
    );
    assert_eq!(
        tree.rect(mail_label),
        Some(Rect::new(10.0, 34.0, 80.0, 50.0))
    );
    assert_eq!(
        tree.rect(mail_field),
        Some(Rect::new(80.0, 34.0, 190.0, 50.0)),
        "every field starts where its column starts"
    );

    let mut out = String::new();
    dump(&tree, root, 0, &mut out);
    insta::assert_snapshot!("two_column_form", out);
}

#[cfg(feature = "grid")]
/// One grid column track: a pixel size or a share of the leftover space.
fn track() -> impl proptest::strategy::Strategy<Value = Track> {
    prop_oneof![
        (0.0..90.0f32).prop_map(Track::Px),
        (1u8..=2).prop_map(|share| Track::Fr(f32::from(share))),
    ]
}

#[cfg(feature = "grid")]
proptest! {
    /// Whatever the tracks and the space offered, every child of a grid
    /// lands inside the grid's content box.
    #[test]
    fn every_child_of_a_grid_lands_inside_its_content_box(
        columns in proptest::collection::vec(track(), 1..=4),
        children in 1..=6_usize,
    ) {
        let mut tree = WidgetTree::new();
        let mut grid_style = fixed(400.0, 200.0);
        grid_style.layout.display = Display::Grid;
        grid_style.layout.grid_columns = columns;
        grid_style.layout.padding = Edges::all(Length::px(10.0).into()).into();
        let root = tree.insert(None, Box::new(Empty), grid_style);
        let ids: Vec<_> = (0..children)
            .map(|_| tree.insert(Some(root), Box::new(Empty), Style::default()))
            .collect();

        tree.layout(Size {
            width: 400.0,
            height: 200.0,
        });

        let content = Rect::new(10.0, 10.0, 390.0, 190.0);
        for id in ids {
            let rect = tree.rect(id).expect("the node is live");
            prop_assert!(
                rect.x0 >= content.x0
                    && rect.y0 >= content.y0
                    && rect.x0 + rect.width() <= content.x0 + content.width()
                    && rect.y0 + rect.height() <= content.y0 + content.height(),
                "the child at {:?} leaves the content box {:?}",
                rect,
                content
            );
        }
    }
}

#[test]
fn a_child_is_clipped_by_every_clipping_ancestor() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(200.0, 100.0));

    let mut outer_style = fixed(100.0, 100.0);
    outer_style.layout.overflow = Overflow::Clip;
    let outer = tree.insert(Some(root), Box::new(Empty), outer_style);

    let mut inner_style = fixed(100.0, 100.0);
    inner_style.layout.overflow = Overflow::Clip;
    inner_style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(60.0).into();
    let inner = tree.insert(Some(outer), Box::new(Empty), inner_style);

    let leaf = tree.insert(Some(inner), Box::new(Empty), fixed(400.0, 400.0));

    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });

    let inner_rect = tree.rect(inner).expect("the node is live");
    let inner_clip = tree.clip(inner).expect("the node is live");
    assert_eq!(
        tree.clip(leaf),
        Some(inner_rect.intersect(inner_clip)),
        "the leaf is clipped by the outer rectangle and the inner one"
    );
}

#[test]
fn a_clipping_parent_clips_its_children_inside_its_border() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(200.0, 100.0));
    let mut parent_style = fixed(80.0, 40.0);
    parent_style.layout.overflow = Overflow::Clip;
    parent_style.layout.border_width = Edges {
        top: 1.0,
        right: 2.0,
        bottom: 3.0,
        left: 4.0,
    }
    .into();
    let parent = tree.insert(Some(root), Box::new(Empty), parent_style);
    let child = tree.insert(Some(parent), Box::new(Empty), fixed(200.0, 200.0));

    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });

    assert_eq!(
        tree.clip(child),
        Some(Rect::new(4.0, 1.0, 78.0, 37.0)),
        "an overflowing child never covers the parent's border"
    );
}

/// A tree whose scrolled node sits 30 pixels right and 10 pixels down from
/// the root, with a flowing child and an absolutely positioned one, laid out
/// once. Returns the tree, the root, the scrolled node and its two children.
fn scrolled_tree() -> (WidgetTree, WidgetId, WidgetId, WidgetId, WidgetId) {
    let mut tree = WidgetTree::new();
    let mut root_style = fixed(200.0, 100.0);
    root_style.layout.direction = Direction::Column;
    let root = tree.insert(None, Box::new(Empty), root_style);
    tree.insert(Some(root), Box::new(Empty), fixed(10.0, 10.0));
    let mut scrolled_style = fixed(80.0, 40.0);
    scrolled_style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(30.0).into();
    scrolled_style.layout.overflow = Overflow::Clip;
    let scrolled = tree.insert(Some(root), Box::new(Empty), scrolled_style);
    let flowing = tree.insert(Some(scrolled), Box::new(Empty), fixed(80.0, 100.0));
    let mut absolute_style = fixed(4.0, 10.0);
    absolute_style.layout.position = Position::Absolute;
    absolute_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .top = Length::px(0.0);
    absolute_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .right = Length::px(0.0);
    let absolute = tree.insert(Some(scrolled), Box::new(Empty), absolute_style);
    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });
    tree.clear_dirty();
    (tree, root, scrolled, flowing, absolute)
}

#[test]
fn overlay_scroll_range_tracks_flowing_content_once_per_live_layout() {
    use crate::reactive::{provide_context, use_context};
    use crate::tree::overlay::{Layer, Opening, Placement};

    struct ReportRange(Option<usize>);
    impl Widget for ReportRange {
        fn scroll_range_child_limit(&self) -> Option<usize> {
            self.0
        }

        fn scroll_end_laid_out(&self, end: Point) -> Option<Point> {
            use_context::<Rc<RefCell<Vec<Point>>>>()
                .expect("the range callback runs in the live overlay owner")
                .borrow_mut()
                .push(end);
            None
        }

        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    }

    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let open = tree.owner(root).unwrap().with(|| RwSignal::new(true));
    let view = tree.insert_overlay(
        root,
        None,
        Box::new(ReportRange(Some(usize::MAX))),
        fixed(80.0, 40.0),
        Opening {
            placement: Placement::TopLeft,
            open,
            passes_pointer: false,
            marks: false,
            layer: Layer::Popup,
        },
    );
    let ends = Rc::new(RefCell::new(Vec::<Point>::new()));
    let owner = tree.owner(view).unwrap().clone();
    owner.with(|| provide_context(ends.clone()));
    tree.nodes[view].handlers.on_reveal = Some(Box::new(|_| {}));
    let child = tree.insert(Some(view), Box::new(ReportRange(None)), fixed(80.0, 100.0));
    tree.nodes[child].handlers.on_reveal = Some(Box::new(|_| {}));

    tree.layout(SCROLL_VIEWPORT);
    assert_eq!(*ends.borrow(), [Point { x: 0.0, y: 60.0 }]);

    tree.set_scroll_offset(view, Point { x: 0.0, y: 10.0 });
    tree.set_overlay_placement(view, Placement::BottomLeft);
    assert_eq!(ends.borrow().len(), 1);

    tree.apply_layout(child, |layout| layout.height = Length::px(140.0));
    tree.layout(SCROLL_VIEWPORT);
    assert_eq!(
        *ends.borrow(),
        [Point { x: 0.0, y: 60.0 }, Point { x: 0.0, y: 100.0 }]
    );
    tree.mark(view, Dirty::Paint);
    assert!(!tree.layout(SCROLL_VIEWPORT));
    assert_eq!(ends.borrow().len(), 2);

    owner.cleanup();
    tree.mark(root, Dirty::Layout);
    assert!(tree.layout(SCROLL_VIEWPORT));
    assert_eq!(ends.borrow().len(), 2);
}

#[test]
fn scroll_hooks_read_the_context_of_the_widgets_owner() {
    use crate::reactive::{provide_context, use_context};

    #[derive(Clone, Default)]
    struct Seen(Rc<Cell<bool>>, Rc<Cell<f32>>);
    struct Sideways;
    impl Widget for Sideways {
        fn scroll_axes(&self) -> (bool, bool) {
            let seen = use_context::<Seen>();
            if let Some(Seen(asked, _)) = &seen {
                asked.set(true);
            }
            (seen.is_none(), true)
        }

        fn follow_pinned(&self, offset: f32) {
            if let Some(Seen(_, pinned)) = use_context::<Seen>() {
                pinned.set(offset);
            }
        }

        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    }

    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let view = tree.insert(Some(root), Box::new(Sideways), fixed(80.0, 40.0));
    tree.insert(Some(view), Box::new(Empty), fixed(200.0, 100.0));
    let seen = Seen::default();
    let owner = tree.owner(view).unwrap().clone();
    let pin = owner.with(|| {
        provide_context(seen.clone());
        RwSignal::new(true)
    });
    tree.set_follow(view, pin);
    tree.layout(SCROLL_VIEWPORT);

    assert!(seen.0.get());
    assert_eq!(seen.1.get(), 60.0);
    assert_eq!(
        tree.scroll_end_offset(view),
        Some(Point { x: 0.0, y: 60.0 })
    );
}

#[test]
fn a_scroll_offset_moves_flowing_children_without_running_layout() {
    let (mut tree, _, scrolled, flowing, absolute) = scrolled_tree();
    let runs = tree.layout_runs();

    tree.set_scroll_offset(scrolled, Point { x: 0.0, y: 25.0 });

    assert_eq!(
        tree.rect(scrolled),
        Some(Rect::new(30.0, 10.0, 110.0, 50.0)),
        "the scrolled node itself stays where the layout put it"
    );
    assert_eq!(
        tree.rect(flowing),
        Some(Rect::new(30.0, -15.0, 110.0, 85.0)),
        "the flowing child moved up by the offset"
    );
    assert_eq!(
        tree.rect(absolute),
        Some(Rect::new(106.0, 10.0, 110.0, 20.0)),
        "the absolutely positioned child stays where its insets put it"
    );
    assert_eq!(
        tree.clip(flowing),
        Some(Rect::new(30.0, 10.0, 110.0, 50.0)),
        "the moved child is still clipped to the scrolled node"
    );
    assert_eq!(tree.layout_runs(), runs, "the engine did not run");
}

#[test]
fn a_scroll_offset_set_under_a_hidden_ancestor_lands_when_it_shows() {
    let (mut tree, root, scrolled, flowing, _) = scrolled_tree();
    let viewport = Size {
        width: 200.0,
        height: 100.0,
    };
    tree.apply_layout(root, |layout| layout.hidden = true);
    tree.layout(viewport);

    tree.set_scroll_offset(scrolled, Point { x: 0.0, y: 25.0 });

    assert_eq!(
        tree.rect(flowing),
        Some(Rect::default()),
        "a hidden subtree keeps the rectangles the layout pass gave it"
    );

    tree.apply_layout(root, |layout| layout.hidden = false);
    tree.layout(viewport);

    assert_eq!(
        tree.rect(flowing),
        Some(Rect::new(30.0, -15.0, 110.0, 85.0)),
        "the offset set while hidden applies once the node shows"
    );
}

#[test]
fn a_hidden_node_and_its_subtree_get_empty_rects() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(200.0, 100.0));
    let mut hidden_style = fixed(50.0, 20.0);
    hidden_style.layout.hidden = true;
    let hidden = tree.insert(Some(root), Box::new(Empty), hidden_style);
    let child = tree.insert(Some(hidden), Box::new(Empty), fixed(50.0, 20.0));

    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });

    assert!(
        tree.rect(hidden).expect("the node is live").is_empty(),
        "a hidden node has no rectangle"
    );
    assert!(
        tree.rect(child).expect("the node is live").is_empty(),
        "its subtree has no rectangle either"
    );
}

#[test]
fn a_viewport_change_runs_layout_and_sizes_the_root() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());

    assert!(tree.layout(Size {
        width: 200.0,
        height: 100.0,
    }));
    tree.clear_dirty();
    let runs = tree.layout_runs();

    assert!(
        !tree.layout(Size {
            width: 200.0,
            height: 100.0,
        }),
        "an unchanged viewport on a clean tree does nothing"
    );

    assert!(
        tree.layout(Size {
            width: 320.0,
            height: 240.0,
        }),
        "a viewport change runs the engine"
    );
    assert_eq!(tree.layout_runs(), runs + 1);
    assert_eq!(
        tree.rect(root),
        Some(Rect::new(0.0, 0.0, 320.0, 240.0)),
        "the root is sized to the viewport"
    );
    tree.debug_assert_consistent();
}

#[test]
fn the_first_layout_overrides_either_important_root_dimension_in_one_pass() {
    use crate::stylesheet::Stylesheet;

    let viewport = Size {
        width: 120.0,
        height: 90.0,
    };
    for property in ["width", "height"] {
        let mut tree = WidgetTree::new();
        let root = tree.insert(
            None,
            Box::new(Empty),
            fixed(viewport.width, viewport.height),
        );
        let slot = tree.reserve_app_stylesheet();
        let sheet = |color: &str| {
            Stylesheet::parse(
                "root.css",
                &format!(":root {{ {property}: 20px !important; background: {color}; }}"),
            )
        };
        tree.replace_app_stylesheet(slot, sheet("red"));
        assert!(tree.layout(viewport));
        assert_eq!(tree.rect(root), Some(Rect::new(0.0, 0.0, 120.0, 90.0)));
        tree.clear_dirty();
        assert!(!tree.layout(viewport));
        tree.replace_app_stylesheet(slot, sheet("blue"));
        assert_eq!(tree.dirty(root), Some(Dirty::Paint));
        assert!(!tree.layout(viewport));
        assert_eq!(tree.layout_runs(), 1);
    }
}

#[test]
fn a_leaf_is_measured_inside_its_own_size_and_padding() {
    let offered = Rc::new(RefCell::new(Vec::new()));
    let mut tree = WidgetTree::new();
    let mut root_style = fixed(200.0, 100.0);
    root_style.layout.align_items = Some(Align::Start);
    let root = tree.insert(None, Box::new(Empty), root_style);
    let mut leaf_style = Style::default();
    leaf_style.layout.width = Length::px(100.0);
    leaf_style.layout.padding = Edges::all(Length::px(10.0).into()).into();
    let leaf = tree.insert(
        Some(root),
        Box::new(WidthRecorder(Rc::clone(&offered))),
        leaf_style,
    );

    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });

    // The flex algorithm also probes the min-content size, which ignores the
    // node's own width by design, so only the definite offers are checked.
    let offered = offered.borrow();
    let definite: Vec<&AvailableSpace> = offered
        .iter()
        .filter(|width| matches!(width, AvailableSpace::Definite(_)))
        .collect();
    assert!(
        !definite.is_empty(),
        "the leaf was measured with a definite width"
    );
    assert!(
        definite
            .iter()
            .all(|width| **width == AvailableSpace::Definite(80.0)),
        "the widget is offered its content box, its own width less its padding, not {offered:?}"
    );
    assert_eq!(
        tree.rect(leaf),
        Some(Rect::new(0.0, 0.0, 100.0, 30.0)),
        "the padding is added back around the measured content"
    );
}

#[test]
fn a_leaf_with_a_fixed_width_gets_known_width_and_one_without_gets_the_offer() {
    let fixed_inputs = Rc::new(RefCell::new(Vec::new()));
    let free_inputs = Rc::new(RefCell::new(Vec::new()));
    let mut tree = WidgetTree::new();
    let mut root_style = Style::default();
    root_style.layout.direction = Direction::Column;
    root_style.layout.align_items = Some(Align::Start);
    let root = tree.insert(None, Box::new(Empty), root_style);
    let mut fixed_style = Style::default();
    fixed_style.layout.width = Length::px(100.0);
    tree.insert(
        Some(root),
        Box::new(InputRecorder(Rc::clone(&fixed_inputs))),
        fixed_style,
    );
    tree.insert(
        Some(root),
        Box::new(InputRecorder(Rc::clone(&free_inputs))),
        Style::default(),
    );

    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });

    let fixed = fixed_inputs.borrow();
    assert!(!fixed.is_empty(), "the fixed leaf was measured");
    assert!(
        fixed.iter().any(|input| input.known_width == Some(100.0)),
        "a fixed width reaches the widget as known_width, not {fixed:?}"
    );
    assert!(
        fixed
            .iter()
            .all(|input| input.known_width.is_none_or(|width| width == 100.0)),
        "the known width is the node's own width, not {fixed:?}"
    );

    let free = free_inputs.borrow();
    assert!(!free.is_empty(), "the free leaf was measured");
    assert!(
        free.iter().all(|input| input.known_width.is_none()),
        "an unfixed width leaves known_width empty, not {free:?}"
    );
    assert!(
        free.iter()
            .any(|input| input.available_width == AvailableSpace::Definite(200.0)),
        "the widget is offered the root's content box, not {free:?}"
    );
}

/// A widget that records every paint context it sees and paints its whole
/// rectangle.
struct Recorder(Rc<RefCell<Vec<(Rect, Rect)>>>);

impl Widget for Recorder {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        self.0.borrow_mut().push((cx.rect, cx.content));
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            brush: Color::BLACK.into(),
        });
    }
}

/// The viewport the scroll tests lay their trees out for.
const SCROLL_VIEWPORT: Size = Size {
    width: 200.0,
    height: 100.0,
};

/// A clipping view at (30, 10), 80 by 40, with a 100 tall flowing child and
/// a 10 by 4 child out of the flow, both painting.
fn painted_scrolled_tree() -> (WidgetTree, WidgetId, WidgetId, WidgetId, WidgetId) {
    let mut tree = WidgetTree::new();
    let mut root_style = fixed(200.0, 100.0);
    root_style.layout.direction = Direction::Column;
    let root = tree.insert(None, Box::new(Empty), root_style);
    tree.insert(Some(root), Box::new(Empty), fixed(10.0, 10.0));
    let mut scrolled_style = fixed(80.0, 40.0);
    scrolled_style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(30.0).into();
    scrolled_style.layout.overflow = Overflow::Clip;
    let scrolled = tree.insert(Some(root), Box::new(Empty), scrolled_style);
    let flowing = tree.insert(
        Some(scrolled),
        Box::new(Recorder(Rc::new(RefCell::new(Vec::new())))),
        fixed(80.0, 100.0),
    );
    let mut absolute_style = fixed(4.0, 10.0);
    absolute_style.layout.position = Position::Absolute;
    absolute_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .top = Length::px(0.0);
    absolute_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .right = Length::px(0.0);
    absolute_style.paint.background = Some(Color::BLACK.into());
    let absolute = tree.insert(Some(scrolled), Box::new(Panel), absolute_style);
    tree.layout(SCROLL_VIEWPORT);
    (tree, root, scrolled, flowing, absolute)
}

/// Paints one frame and leaves the tree clean, the way a frame ends.
fn paint_one_frame(tree: &mut WidgetTree, damage: &mut DamageAccumulator) {
    tree.paint(damage);
    tree.clear_dirty();
    damage.clear();
}

#[test]
fn a_scroll_repaints_no_moved_node_and_damages_both_inks() {
    let mut damage = DamageAccumulator::new();
    let (mut tree, _, scrolled, flowing, _) = painted_scrolled_tree();
    paint_one_frame(&mut tree, &mut damage);

    tree.set_scroll_offset(scrolled, Point { x: 0.0, y: 25.0 });

    assert_eq!(
        tree.dirty(flowing),
        Some(Dirty::Clean),
        "a scroll keeps the moved child's operations, so it marks nothing for paint"
    );

    let (painted, _) = tree.paint(&mut damage);
    let rects = damage.finish(1.0, 200, 100).to_vec();

    assert_eq!(painted, 0, "the scroll frame repaints no node");
    assert_eq!(
        rects,
        vec![PixelRect {
            x: 30,
            y: 10,
            width: 80,
            height: 40,
        }],
        "the damage covers the view, where the ink left and arrived"
    );
}

#[test]
fn the_paint_pass_gives_widgets_paint_coordinates() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut tree = WidgetTree::new();
    let mut root_style = fixed(200.0, 100.0);
    root_style.layout.direction = Direction::Column;
    let root = tree.insert(None, Box::new(Empty), root_style);
    tree.insert(Some(root), Box::new(Empty), fixed(10.0, 10.0));
    let mut scrolled_style = fixed(80.0, 40.0);
    scrolled_style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(30.0).into();
    scrolled_style.layout.overflow = Overflow::Clip;
    let scrolled = tree.insert(Some(root), Box::new(Empty), scrolled_style);
    let flowing = tree.insert(
        Some(scrolled),
        Box::new(Recorder(Rc::clone(&seen))),
        fixed(80.0, 100.0),
    );

    let mut damage = DamageAccumulator::new();
    tree.layout(SCROLL_VIEWPORT);
    tree.paint(&mut damage);
    tree.clear_dirty();
    damage.clear();

    assert_eq!(
        seen.borrow().last(),
        Some(&(
            Rect::new(30.0, 10.0, 110.0, 110.0),
            Rect::new(30.0, 10.0, 110.0, 110.0),
        )),
        "outside a scrolled view the paint context is the window rectangle"
    );

    tree.set_scroll_offset(scrolled, Point { x: 0.0, y: 25.0 });
    tree.apply_paint(flowing, |paint| {
        paint.background = Some(Color::BLACK.into())
    });
    tree.paint(&mut damage);

    assert_eq!(
        seen.borrow().last(),
        Some(&(
            Rect::new(30.0, 10.0, 110.0, 110.0),
            Rect::new(30.0, 10.0, 110.0, 110.0),
        )),
        "a repaint after a scroll sees the same paint rectangle"
    );
}

#[test]
fn a_scroll_without_painted_content_damages_nothing() {
    let (mut tree, _, scrolled, _, _) = scrolled_tree();
    let mut damage = DamageAccumulator::new();
    paint_one_frame(&mut tree, &mut damage);

    tree.set_scroll_offset(scrolled, Point { x: 0.0, y: 25.0 });

    let (painted, _) = tree.paint(&mut damage);
    let rects = damage.finish(1.0, 200, 100).to_vec();

    assert_eq!(painted, 0);
    assert!(rects.is_empty(), "nothing painted, so nothing is damaged");
}

#[test]
fn a_scroll_that_moves_a_nested_clip_repaints_nothing_inside_it() {
    let mut damage = DamageAccumulator::new();
    let (mut tree, _, scrolled, flowing, _) = painted_scrolled_tree();
    tree.apply_layout(flowing, |layout| {
        layout.overflow = Overflow::Clip;
        layout.height = Length::px(20.0);
    });
    let inner = tree.insert(
        Some(flowing),
        Box::new(Recorder(Rc::new(RefCell::new(Vec::new())))),
        fixed(60.0, 20.0),
    );
    tree.layout(SCROLL_VIEWPORT);
    paint_one_frame(&mut tree, &mut damage);

    // The card spans 10 to 30 and the view 10 to 50, so a scroll by 5 cuts
    // the card's clip to 10 to 25.
    tree.set_scroll_offset(scrolled, Point { x: 0.0, y: 5.0 });

    assert_eq!(
        tree.dirty(inner),
        Some(Dirty::Clean),
        "the clip moved with the card, which the operations do not hold"
    );
    assert_eq!(
        tree.paint(&mut damage).0,
        0,
        "the scroll frame repaints no node"
    );
}

/// A widget whose measured height is read from a cell, so a test can grow
/// the content the way a binding does, by marking the node for layout.
struct Growable(Rc<Cell<f32>>);

impl Widget for Growable {
    fn measure(&mut self, _input: MeasureInput) -> Option<Size> {
        Some(Size {
            width: 200.0,
            height: self.0.get(),
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// A clipping view 200 wide and 100 tall with a content child whose height
/// the returned cell controls, and whose follow signal is `following`.
///
/// The view is laid out for [`SCROLL_VIEWPORT`] before it returns, so a test
/// starts from a settled frame and drives the next change itself.
fn following_tree(
    height: f32,
    following: RwSignal<bool>,
) -> (WidgetTree, WidgetId, WidgetId, Rc<Cell<f32>>) {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(200.0, 100.0));
    let mut view_style = fixed(200.0, 100.0);
    view_style.layout.overflow = Overflow::Clip;
    view_style.layout.direction = Direction::Column;
    let view = tree.insert(Some(root), Box::new(Empty), view_style);
    let height = Rc::new(Cell::new(height));
    let content = tree.insert(
        Some(view),
        Box::new(Growable(Rc::clone(&height))),
        Style::default(),
    );
    tree.set_follow(view, following);
    tree.layout(SCROLL_VIEWPORT);
    (tree, view, content, height)
}

/// Grows the content of [`following_tree`] to `to` and lays the tree out
/// once, the way a frame applies the binding that a signal write queued.
fn grow_and_layout(tree: &mut WidgetTree, content: WidgetId, height: &Cell<f32>, to: f32) -> bool {
    height.set(to);
    tree.mark(content, Dirty::Layout);
    tree.layout(SCROLL_VIEWPORT)
}

#[test]
fn a_follow_pin_reaches_the_end_the_pass_laid_out() {
    let (mut tree, _, content, height) = following_tree(183.0, RwSignal::new(true));
    assert_eq!(
        tree.rect(content),
        Some(Rect::new(0.0, -83.0, 200.0, 100.0)),
        "the first frame pins the view at the end of the content"
    );
    tree.clear_dirty();
    let runs = tree.layout_runs();

    assert!(
        grow_and_layout(&mut tree, content, &height, 243.0),
        "growing the content runs a pass"
    );

    assert_eq!(
        tree.rect(content),
        Some(Rect::new(0.0, -143.0, 200.0, 100.0)),
        "the pin uses the heights the pass just laid out, not the painted \
         ones, which are one frame old"
    );
    assert_eq!(
        tree.layout_runs(),
        runs + 1,
        "the pin settles without another pass"
    );
}

#[test]
fn a_following_view_with_short_content_stays_at_offset_zero() {
    let (tree, _, content, _) = following_tree(50.0, RwSignal::new(true));
    assert_eq!(
        tree.rect(content),
        Some(Rect::new(0.0, 0.0, 200.0, 50.0)),
        "content shorter than the view has no end to pin to"
    );
}

#[test]
fn a_follow_signal_that_reads_false_leaves_the_offset_alone() {
    let following = RwSignal::new(false);
    let (mut tree, _, content, height) = following_tree(183.0, following.clone());
    tree.clear_dirty();

    assert!(
        grow_and_layout(&mut tree, content, &height, 243.0),
        "growing the content runs a pass"
    );

    assert_eq!(
        tree.rect(content),
        Some(Rect::new(0.0, 0.0, 200.0, 243.0)),
        "a signal that reads false leaves the offset where it is"
    );

    following.set(true);
    assert!(
        grow_and_layout(&mut tree, content, &height, 303.0),
        "growing the content runs a pass"
    );

    assert_eq!(
        tree.rect(content),
        Some(Rect::new(0.0, -203.0, 200.0, 100.0)),
        "a write of true pins the view on the next pass"
    );
}

#[test]
fn a_hidden_following_view_is_skipped_until_it_shows() {
    let (mut tree, view, content, _) = following_tree(183.0, RwSignal::new(true));
    tree.clear_dirty();

    tree.apply_layout(view, |layout| layout.hidden = true);
    tree.layout(SCROLL_VIEWPORT);

    assert_eq!(
        tree.rect(content),
        Some(Rect::default()),
        "a hidden view has no rectangles to measure"
    );

    tree.apply_layout(view, |layout| layout.hidden = false);
    tree.layout(SCROLL_VIEWPORT);

    assert_eq!(
        tree.rect(content),
        Some(Rect::new(0.0, -83.0, 200.0, 100.0)),
        "the pin lands in the pass that shows the view"
    );
}

#[test]
fn a_follow_pin_ignores_children_out_of_the_flow() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(200.0, 100.0));
    let mut view_style = fixed(200.0, 100.0);
    view_style.layout.overflow = Overflow::Clip;
    view_style.layout.direction = Direction::Column;
    let view = tree.insert(Some(root), Box::new(Empty), view_style);
    let content = tree.insert(Some(view), Box::new(Fixed(200.0, 50.0)), Style::default());
    let mut badge_style = fixed(20.0, 20.0);
    badge_style.layout.position = Position::Absolute;
    badge_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .top = Length::px(100.0);
    badge_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(0.0);
    badge_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .right = Length::px(0.0);
    badge_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .bottom = Length::Auto;
    tree.insert(Some(view), Box::new(Empty), badge_style);
    tree.set_follow(view, RwSignal::new(true));

    tree.layout(SCROLL_VIEWPORT);

    assert_eq!(
        tree.rect(content),
        Some(Rect::new(0.0, 0.0, 200.0, 50.0)),
        "a badge that hangs below the fold does not extend the extent the \
         pin measures, because a scroll offset does not move it"
    );
}

#[test]
fn a_following_view_mounted_after_another_was_removed_still_pins() {
    let (mut tree, view, _, _) = following_tree(183.0, RwSignal::new(true));
    let root = tree.root.expect("the tree has a root");
    tree.remove(view);
    tree.layout(SCROLL_VIEWPORT);

    let mut view_style = fixed(200.0, 100.0);
    view_style.layout.overflow = Overflow::Clip;
    view_style.layout.direction = Direction::Column;
    let view = tree.insert(Some(root), Box::new(Empty), view_style);
    let content = tree.insert(
        Some(view),
        Box::new(Growable(Rc::new(Cell::new(250.0)))),
        Style::default(),
    );
    tree.set_follow(view, RwSignal::new(true));
    tree.layout(SCROLL_VIEWPORT);
    assert_eq!(
        tree.rect(content),
        Some(Rect::new(0.0, -150.0, 200.0, 100.0)),
        "the new view pins although the removed one left a stale entry"
    );
    tree.debug_assert_consistent();
}

/// A column of three growable children 20 tall, under a root, with the
/// middle child pinned 50 below the column's top. Laid out once.
fn pinned_column() -> (WidgetTree, WidgetId, [WidgetId; 3], [Rc<Cell<f32>>; 3]) {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), fixed(200.0, 100.0));
    let mut column_style = Style::default();
    column_style.layout.direction = Direction::Column;
    let column = tree.insert(Some(root), Box::new(Empty), column_style);
    let heights = [(); 3].map(|_| Rc::new(Cell::new(20.0)));
    let children = [0, 1, 2].map(|at| {
        tree.insert(
            Some(column),
            Box::new(Growable(Rc::clone(&heights[at]))),
            Style::default(),
        )
    });
    tree.set_pin(column, Some((1, 50.0)));
    tree.layout(SCROLL_VIEWPORT);
    (tree, column, children, heights)
}

#[test]
fn a_pinned_child_keeps_its_place_while_a_child_before_it_grows() {
    let (mut tree, _, children, heights) = pinned_column();
    assert_eq!(
        tree.rect(children[0]),
        Some(Rect::new(0.0, 30.0, 200.0, 50.0))
    );
    assert_eq!(
        tree.rect(children[1]),
        Some(Rect::new(0.0, 50.0, 200.0, 70.0))
    );

    heights[0].set(45.0);
    tree.mark(children[0], Dirty::Layout);
    tree.layout(SCROLL_VIEWPORT);
    assert_eq!(
        tree.rect(children[1]),
        Some(Rect::new(0.0, 50.0, 200.0, 70.0)),
        "the pinned child stays where the pin puts it"
    );
    assert_eq!(
        tree.rect(children[0]),
        Some(Rect::new(0.0, 5.0, 200.0, 50.0)),
        "the grown child stacks upward from it, edge to edge"
    );
    assert_eq!(
        tree.rect(children[2]),
        Some(Rect::new(0.0, 70.0, 200.0, 90.0))
    );
    tree.debug_assert_consistent();
}

#[test]
fn a_pinned_child_that_grows_pushes_the_children_after_it() {
    let (mut tree, _, children, heights) = pinned_column();
    heights[1].set(32.0);
    tree.mark(children[1], Dirty::Layout);
    tree.layout(SCROLL_VIEWPORT);
    assert_eq!(
        tree.rect(children[1]),
        Some(Rect::new(0.0, 50.0, 200.0, 82.0))
    );
    assert_eq!(
        tree.rect(children[2]),
        Some(Rect::new(0.0, 82.0, 200.0, 102.0)),
        "the next child starts where the grown one ends"
    );
    tree.debug_assert_consistent();
}

#[test]
fn a_new_pin_moves_the_children_without_a_layout_pass() {
    let (mut tree, column, children, _) = pinned_column();
    let runs = tree.layout_runs();
    tree.set_pin(column, Some((2, 10.0)));
    assert_eq!(
        tree.rect(children[2]),
        Some(Rect::new(0.0, 10.0, 200.0, 30.0))
    );
    assert_eq!(
        tree.rect(children[0]),
        Some(Rect::new(0.0, -30.0, 200.0, -10.0))
    );
    assert!(
        !tree.layout(SCROLL_VIEWPORT),
        "nothing asks for a layout pass"
    );
    assert_eq!(tree.layout_runs(), runs);

    tree.set_pin(column, Some((7, 0.0)));
    assert_eq!(
        tree.rect(children[2]),
        Some(Rect::new(0.0, 10.0, 200.0, 30.0)),
        "an index past the last child leaves the children where they are"
    );
    tree.debug_assert_consistent();
}

#[test]
fn a_hidden_pinned_child_leaves_the_children_where_they_are() {
    let (mut tree, _, children, _) = pinned_column();
    tree.apply_layout(children[1], |layout| layout.hidden = true);
    tree.layout(SCROLL_VIEWPORT);
    assert_eq!(
        tree.rect(children[0]),
        Some(Rect::new(0.0, 30.0, 200.0, 50.0)),
        "a hidden pinned child has no place to keep, so the offset stays"
    );
    assert_eq!(
        tree.rect(children[2]),
        Some(Rect::new(0.0, 50.0, 200.0, 70.0))
    );
    tree.debug_assert_consistent();
}

/// A length from the values that break arithmetic, such as a NaN, an
/// infinity or the largest float, and ordinary ones.
fn any_length() -> BoxedStrategy<Length> {
    let value = prop_oneof![
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        Just(f32::MAX),
        Just(f32::MIN),
        -100.0f32..400.0,
    ];
    prop_oneof![
        value.clone().prop_map(Length::Px),
        value.prop_map(Length::Percent),
        Just(Length::Auto),
    ]
    .boxed()
}

/// A float from the same values, for the properties that take a plain
/// number.
fn any_number() -> BoxedStrategy<f32> {
    prop_oneof![
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        Just(f32::MAX),
        Just(f32::MIN),
        -10.0f32..40.0,
    ]
    .boxed()
}

/// A style whose every length and number may be one that breaks arithmetic.
fn any_style() -> impl Strategy<Value = Style> {
    (
        (any_length(), any_length(), any_length(), any_length()),
        (any_length(), any_length(), any_length(), any_length()),
        (any_length(), any_length(), any_number()),
        (any_number(), any_number(), any_number(), any_number()),
        (any::<bool>(), any::<bool>(), any::<bool>()),
    )
        .prop_map(
            |(
                (width, height, min_width, max_height),
                (basis, padding, margin, inset),
                (min_height, max_width, row_gap),
                (grow, shrink, column_gap, border),
                (column, wrap, absolute),
            )| {
                let mut style = Style::default();
                let layout = &mut style.layout;
                layout.width = width;
                layout.height = height;
                layout.min_width = min_width;
                layout.min_height = min_height;
                layout.max_width = max_width;
                layout.max_height = max_height;
                layout.basis = basis;
                layout.padding = Edges::all(padding.into()).into();
                layout.margin = Edges::all(margin.into()).into();
                layout.inset = Edges::all(inset).into();
                layout.grow = grow;
                layout.shrink = shrink;
                layout.gap = (Size {
                    width: column_gap,
                    height: row_gap,
                })
                .into();
                layout.border_width = Edges::all(border).into();
                layout.wrap = wrap;
                if column {
                    layout.direction = Direction::Column;
                }
                if absolute {
                    layout.position = Position::Absolute;
                }
                style
            },
        )
}

proptest! {
    #[test]
    fn layout_places_every_node_at_a_finite_rectangle(
        root in any_style(),
        children in proptest::collection::vec(any_style(), 1..4),
    ) {
        let mut tree = WidgetTree::new();
        let parent = tree.insert(None, Box::new(Empty), root);
        let ids: Vec<WidgetId> = children
            .into_iter()
            .map(|style| tree.insert(Some(parent), Box::new(Fixed(10.0, 10.0)), style))
            .collect();
        tree.layout(Size {
            width: 800.0,
            height: 600.0,
        });
        for id in std::iter::once(parent).chain(ids) {
            let rect = tree.rect(id).expect("the node is live");
            prop_assert!(
                [rect.x0, rect.y0, rect.x1, rect.y1].iter().all(|edge| edge.is_finite()),
                "{rect:?}"
            );
        }
    }
}

/// Whether every edge of `rect` is finite.
fn is_finite(rect: Rect) -> bool {
    [rect.x0, rect.y0, rect.x1, rect.y1]
        .iter()
        .all(|edge| edge.is_finite())
}

#[test]
fn a_margin_that_is_not_a_number_lays_out_as_no_margin() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let mut style = fixed(10.0, 10.0);
    style.layout.margin = Edges::all(Length::px(f32::NAN).into()).into();
    let child = tree.insert(Some(root), Box::new(Empty), style);
    tree.layout(Size {
        width: 800.0,
        height: 600.0,
    });
    assert_eq!(tree.rect(child), Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
}

#[test]
fn nested_huge_percentages_lay_out_at_finite_rectangles() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let mut parent = root;
    let mut nodes = vec![root];
    for _ in 0..8 {
        let mut style = Style::default();
        style.layout.width = Length::pct(1.0e9);
        style.layout.height = Length::pct(1.0e9);
        style.layout.shrink = 0.0;
        parent = tree.insert(Some(parent), Box::new(Empty), style);
        nodes.push(parent);
    }
    tree.layout(Size {
        width: 800.0,
        height: 600.0,
    });
    for node in nodes {
        let rect = tree.rect(node).expect("the node is live");
        assert!(is_finite(rect), "{rect:?}");
    }
}

#[test]
fn a_widget_that_measures_an_unbounded_size_lays_out_finite() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let wide = tree.insert(
        Some(root),
        Box::new(Fixed(f32::INFINITY, f32::NAN)),
        Style::default(),
    );
    let after = tree.insert(Some(root), Box::new(Fixed(10.0, 10.0)), Style::default());
    tree.layout(Size {
        width: 800.0,
        height: 600.0,
    });
    for node in [root, wide, after] {
        let rect = tree.rect(node).expect("the node is live");
        assert!(is_finite(rect), "{rect:?}");
    }
    let (wide, after) = (
        tree.rect(wide).expect("the node is live"),
        tree.rect(after).expect("the node is live"),
    );
    assert_eq!(after.x0, wide.x1, "the sibling still flows after it");
}

#[test]
fn a_following_view_with_an_unbounded_child_keeps_it_finite() {
    let mut tree = WidgetTree::new();
    let mut style = fixed(100.0, 100.0);
    style.layout.direction = Direction::Column;
    style.layout.overflow = Overflow::Scroll;
    let view = tree.insert(None, Box::new(Empty), style);
    let mut tall = Style::default();
    tall.layout.shrink = 0.0;
    let child = tree.insert(Some(view), Box::new(Fixed(10.0, f32::INFINITY)), tall);
    tree.set_follow(view, RwSignal::new(true));
    tree.layout(Size {
        width: 200.0,
        height: 200.0,
    });
    let rect = tree.rect(child).expect("the node is live");
    assert!(is_finite(rect), "{rect:?}");
}

#[test]
fn rtl_wraps_rows_from_the_right_with_the_same_gaps() {
    let mut tree = WidgetTree::new();
    let viewport = Size {
        width: 100.0,
        height: 24.0,
    };
    let mut style = fixed(100.0, 24.0);
    style.layout.wrap = true;
    style.layout.justify_content = Some(Justify::Start);
    style.layout.gap = (Size {
        width: 6.0,
        height: 4.0,
    })
    .into();
    let root = tree.insert(None, Box::new(Empty), style);
    let ids = [36.0, 30.0, 42.0]
        .map(|width| tree.insert(Some(root), Box::new(Empty), fixed(width, 10.0)));

    assert!(tree.layout(viewport));
    tree.clear_dirty();
    let before = tree.layout_runs();
    tree.set_writing_direction(WritingDirection::RightToLeft);
    assert!(tree.layout(viewport));
    assert_eq!(tree.layout_runs(), before + 1);
    assert!(!tree.layout(viewport));
    assert_eq!(
        ids.map(|id| tree.rect(id).unwrap()),
        [
            Rect::new(64.0, 0.0, 100.0, 10.0),
            Rect::new(28.0, 0.0, 58.0, 10.0),
            Rect::new(58.0, 14.0, 100.0, 24.0),
        ]
    );

    tree.apply_layout(root, |layout| layout.justify_content = Some(Justify::End));
    tree.layout(viewport);
    assert_eq!(ids.map(|id| tree.rect(id).unwrap().x0), [36.0, 0.0, 0.0]);
}

#[test]
fn rtl_column_alignment_mirrors_without_swapping_physical_edges() {
    let mut tree = WidgetTree::new();
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    let mut style = fixed(100.0, 80.0);
    style.layout.direction = Direction::Column;
    style.layout.align_items = Some(Align::Start);
    style
        .layout
        .padding
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(8.0).into();
    style
        .layout
        .padding
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .right = Length::px(13.0).into();
    style
        .layout
        .border_width
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = 3.0;
    style
        .layout
        .border_width
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .right = 5.0;
    let root = tree.insert(None, Box::new(Empty), style);
    let mut style = fixed(20.0, 10.0);
    style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(7.0).into();
    style
        .layout
        .margin
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .right = Length::px(2.0).into();
    let flow = tree.insert(Some(root), Box::new(Empty), style);
    let mut style = fixed(14.0, 10.0);
    style.layout.position = Position::Absolute;
    style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(9.0);
    style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .top = Length::px(24.0);
    let absolute = tree.insert(Some(root), Box::new(Empty), style);

    tree.layout(viewport);
    assert_eq!(tree.rect(flow).unwrap().x0, 18.0);
    let anchor = tree.rect(absolute).unwrap();
    assert_eq!(anchor.x0, 12.0);
    tree.set_writing_direction(WritingDirection::RightToLeft);
    tree.layout(viewport);
    assert_eq!(tree.rect(flow).unwrap().x1, 80.0);
    assert_eq!(tree.rect(absolute).unwrap(), anchor);

    tree.apply_layout(absolute, |layout| {
        layout
            .inset
            .make_physical(crate::style::WritingDirection::LeftToRight)
            .right = Length::px(11.0)
    });
    tree.layout(viewport);
    assert_eq!(tree.rect(absolute).unwrap().x1, 84.0);
    tree.set_writing_direction(WritingDirection::LeftToRight);
    tree.layout(viewport);
    assert_eq!(tree.rect(absolute).unwrap(), anchor);

    tree.set_writing_direction(WritingDirection::RightToLeft);
    tree.apply_layout(root, |layout| layout.align_items = Some(Align::End));
    tree.layout(viewport);
    assert_eq!(tree.rect(flow).unwrap().x0, 18.0);
}

#[test]
fn moving_a_subtree_changes_its_direction_and_that_of_its_overlays() {
    use crate::tree::overlay::{Layer, Opening, Placement};

    let mut tree = WidgetTree::new();
    let viewport = Size {
        width: 300.0,
        height: 120.0,
    };
    let root = tree.insert(None, Box::new(Empty), fixed(300.0, 120.0));
    let left = tree.insert(Some(root), Box::new(Empty), fixed(120.0, 60.0));
    let right = tree.insert(Some(root), Box::new(Empty), fixed(120.0, 60.0));
    tree.set_node_writing_direction(right, WritingDirection::RightToLeft);
    let moved = tree.insert(Some(left), Box::new(Empty), fixed(80.0, 20.0));
    let child = tree.insert(Some(moved), Box::new(Empty), fixed(12.0, 10.0));
    let owner = tree.owner(moved).unwrap();
    let open = owner.with(|| RwSignal::new(true));
    let popup = tree.insert_overlay(
        moved,
        None,
        Box::new(Empty),
        fixed(70.0, 20.0),
        Opening {
            placement: Placement::Window(Point { x: 5.0, y: 70.0 }),
            open: open.clone(),
            passes_pointer: false,
            marks: false,
            layer: Layer::Popup,
        },
    );
    let main_item = tree.insert(Some(popup), Box::new(Empty), fixed(10.0, 10.0));
    let nested = tree.insert_overlay(
        main_item,
        None,
        Box::new(Empty),
        fixed(50.0, 20.0),
        Opening {
            placement: Placement::Window(Point { x: 85.0, y: 70.0 }),
            open,
            passes_pointer: false,
            marks: false,
            layer: Layer::Floating,
        },
    );
    let nested_item = tree.insert(Some(nested), Box::new(Empty), fixed(8.0, 10.0));
    let offsets = |tree: &WidgetTree| {
        [(moved, child), (popup, main_item), (nested, nested_item)]
            .map(|(parent, child)| tree.rect(child).unwrap().x0 - tree.rect(parent).unwrap().x0)
    };

    tree.layout(viewport);
    assert_eq!(offsets(&tree), [0.0, 0.0, 0.0]);
    tree.move_subtree(moved, right, 0);
    tree.layout(viewport);
    assert_eq!(offsets(&tree), [68.0, 60.0, 42.0]);

    tree.set_writing_direction(WritingDirection::RightToLeft);
    tree.set_node_writing_direction(right, WritingDirection::LeftToRight);
    tree.layout(viewport);
    assert_eq!(offsets(&tree), [0.0, 0.0, 0.0]);
}

proptest! {
    #[test]
    fn mirroring_nested_rows_reflects_children_inside_each_content_box(
        groups in proptest::collection::vec(proptest::collection::vec(5u16..32, 1..4), 1..5),
        gap in 0u16..9,
        pad in 0u16..9,
        justify in prop_oneof![Just(Justify::Start), Just(Justify::End), Just(Justify::Center)],
    ) {
        let mut tree = WidgetTree::new();
        let viewport = Size { width: 1100.0, height: 100.0 };
        let padding = f32::from(pad);
        let row = |width, height| {
            let mut style = fixed(width, height);
            style.layout.gap.width = Length::px(2.0 * f32::from(gap)).into();
            style.layout.padding = Edges::xy(Length::px(padding).into(), Length::px(0.0).into()).into();
            style.layout.justify_content = Some(justify);
            style
        };
        let root = tree.insert(None, Box::new(Empty), row(viewport.width, viewport.height));
        let mut pairs = Vec::new();
        for group in groups {
            let parent = tree.insert(Some(root), Box::new(Empty), row(248.0, 40.0));
            pairs.push((root, parent));
            for width in group {
                let child = tree.insert(Some(parent), Box::new(Empty), fixed(2.0 * f32::from(width), 10.0));
                pairs.push((parent, child));
            }
        }
        let local_rect = |tree: &WidgetTree, parent, child| {
            let bounds = tree.rect(parent).unwrap();
            let child = tree.rect(child).unwrap();
            (child.translated(Point { x: -bounds.x0 - padding, y: -bounds.y0 }), bounds.width() - 2.0 * padding)
        };
        tree.layout(viewport);
        let original: Vec<_> = pairs.iter().map(|&(p, c)| local_rect(&tree, p, c)).collect();
        tree.set_writing_direction(WritingDirection::RightToLeft);
        tree.layout(viewport);
        for ((parent, child), (ltr, width)) in pairs.into_iter().zip(original) {
            let (rtl, _) = local_rect(&tree, parent, child);
            let reflected = Rect::new(width - ltr.x1, ltr.y0, width - ltr.x0, ltr.y1);
            prop_assert_eq!(rtl, reflected);
        }
    }
}

/// A widget that wraps a line of `width` at the width it is offered,
/// measures one more 10-pixel row per wrap and counts its measure calls.
struct Line {
    width: f32,
    scale: Rc<Cell<f32>>,
    calls: Rc<Cell<usize>>,
}

impl Widget for Line {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        self.calls.set(self.calls.get() + 1);
        self.scale.set(input.scale);
        let offered = match (input.known_width, input.available_width) {
            (Some(width), _) | (None, AvailableSpace::Definite(width)) => width,
            (None, AvailableSpace::MinContent) => self.width / 4.0,
            (None, AvailableSpace::MaxContent) => self.width,
        };
        let width = self.width.min(offered.max(1.0));
        Some(Size {
            width,
            height: 10.0 * (self.width / width).ceil(),
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// Mounts a column of `lines` measured leaves inside a scrolling column, a
/// full-width panel and a row, the way a document shows a code block, and
/// returns the tree, the column and the shared call counter.
fn nested_lines(lines: usize) -> (WidgetTree, WidgetId, Rc<Cell<f32>>, Rc<Cell<usize>>) {
    let mut tree = WidgetTree::new();
    let mut root_style = fixed(1280.0, 800.0);
    root_style.layout.direction = Direction::Column;
    root_style.layout.overflow = Overflow::Scroll;
    let root = tree.insert(None, Box::new(Empty), root_style);
    let mut panel_style = Style::default();
    panel_style.layout.width = Length::pct(100.0);
    let panel = tree.insert(Some(root), Box::new(Empty), panel_style);
    let row = tree.insert(Some(panel), Box::new(Empty), Style::default());
    let mut column_style = Style::default();
    column_style.layout.direction = Direction::Column;
    column_style.layout.align_items = Some(Align::Start);
    let column = tree.insert(Some(row), Box::new(Empty), column_style);
    let scale = Rc::new(Cell::new(0.0));
    let calls = Rc::new(Cell::new(0));
    for _ in 0..lines {
        append_line(&mut tree, column, &scale, &calls);
    }
    (tree, column, scale, calls)
}

/// Appends one 160-pixel line to `column`, sharing the counters.
fn append_line(
    tree: &mut WidgetTree,
    column: WidgetId,
    scale: &Rc<Cell<f32>>,
    calls: &Rc<Cell<usize>>,
) {
    let line = Line {
        width: 160.0,
        scale: Rc::clone(scale),
        calls: Rc::clone(calls),
    };
    tree.insert(Some(column), Box::new(line), Style::default());
}

#[test]
fn appending_a_line_to_a_long_column_measures_only_the_new_line() {
    let viewport = Size {
        width: 1280.0,
        height: 800.0,
    };
    let (mut tree, column, scale, calls) = nested_lines(2_000);
    tree.layout(viewport);
    for _ in 0..3 {
        calls.set(0);
        append_line(&mut tree, column, &scale, &calls);
        tree.layout(viewport);
        assert!(calls.get() <= 32, "{} measure calls", calls.get());
    }
}

#[test]
fn a_scale_change_measures_every_leaf_again_at_the_new_scale() {
    let viewport = Size {
        width: 1280.0,
        height: 800.0,
    };
    let (mut tree, _, scale, calls) = nested_lines(3);
    tree.layout(viewport);
    calls.set(0);
    tree.set_scale(2.0);
    tree.layout(viewport);
    assert!(calls.get() >= 3);
    assert_eq!(scale.get(), 2.0);
}

#[test]
fn a_leaf_marked_for_layout_measures_again() {
    let viewport = Size {
        width: 1280.0,
        height: 800.0,
    };
    let (mut tree, column, _, calls) = nested_lines(3);
    tree.layout(viewport);
    let first = tree.children(column).expect("the column is live")[0];
    calls.set(0);
    tree.mark(first, Dirty::Layout);
    tree.layout(viewport);
    assert!(calls.get() >= 1);
}

#[test]
fn a_block_aligned_to_the_start_keeps_each_child_at_its_content_width() {
    let mut tree = WidgetTree::new();
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    let mut style = fixed(100.0, 80.0);
    style.layout.display = Display::Block;
    let root = tree.insert(None, Box::new(Empty), style);
    let short = tree.insert(Some(root), Box::new(Fixed(20.0, 10.0)), Style::default());
    let long = tree.insert(Some(root), Box::new(Fixed(60.0, 10.0)), Style::default());

    tree.layout(viewport);
    assert_eq!(tree.rect(short).unwrap().width(), 100.0);

    tree.apply_layout(root, |layout| layout.align_items = Some(Align::Start));
    tree.layout(viewport);
    assert_eq!(tree.rect(short).unwrap(), Rect::new(0.0, 0.0, 20.0, 10.0));
    assert_eq!(tree.rect(long).unwrap(), Rect::new(0.0, 10.0, 60.0, 20.0));

    tree.apply_layout(root, |layout| layout.align_items = Some(Align::End));
    tree.layout(viewport);
    assert_eq!(tree.rect(short).unwrap(), Rect::new(80.0, 0.0, 100.0, 10.0));
}

#[test]
fn a_block_child_aligned_to_stretch_spans_a_start_aligned_block() {
    let mut tree = WidgetTree::new();
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    let mut style = fixed(100.0, 80.0);
    style.layout.display = Display::Block;
    style.layout.align_items = Some(Align::Start);
    let root = tree.insert(None, Box::new(Empty), style);
    let mut style = Style::default();
    style.layout.align_self = Some(Align::Stretch);
    let child = tree.insert(Some(root), Box::new(Fixed(20.0, 10.0)), style);

    tree.layout(viewport);
    assert_eq!(tree.rect(child).unwrap(), Rect::new(0.0, 0.0, 100.0, 10.0));

    tree.apply_layout(root, |layout| layout.display = Display::Flex);
    tree.apply_layout(child, |layout| layout.align_self = Some(Align::End));
    tree.layout(viewport);
    tree.apply_layout(root, |layout| layout.display = Display::Block);
    tree.layout(viewport);
    assert_eq!(tree.rect(child).unwrap(), Rect::new(80.0, 0.0, 100.0, 10.0));
}

#[cfg(feature = "grid")]
#[test]
fn a_grid_child_aligned_by_align_self_keeps_its_horizontal_place() {
    let mut tree = WidgetTree::new();
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    let mut style = fixed(100.0, 80.0);
    style.layout.display = Display::Grid;
    style.layout.grid_columns = vec![Track::Px(50.0)];
    let root = tree.insert(None, Box::new(Empty), style);
    let mut style = Style::default();
    style.layout.align_self = Some(Align::End);
    let child = tree.insert(Some(root), Box::new(Fixed(20.0, 10.0)), style);

    tree.layout(viewport);
    let rect = tree.rect(child).unwrap();
    assert_eq!((rect.x0, rect.x1), (0.0, 50.0));
}

/// A widget that wraps 600 pixels of text at the width it is offered, ten
/// pixels a line, and records the width it was last offered, as a
/// label keeps the lines it paints from its last measure.
struct Wrapper(Rc<Cell<Option<f32>>>);

impl Widget for Wrapper {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let offered = input.known_width.unwrap_or(match input.available_width {
            AvailableSpace::Definite(width) => width,
            AvailableSpace::MinContent => 60.0,
            AvailableSpace::MaxContent => 600.0,
        });
        self.0.set(Some(offered));
        let width = offered.clamp(60.0, 600.0);
        Some(Size {
            width,
            height: (600.0 / width).ceil() * 10.0,
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

#[test]
fn a_wrapping_leaf_is_left_broken_at_the_width_it_is_laid_out_at() {
    let mut tree = WidgetTree::new();
    let mut column = Style::default();
    column.layout.direction = Direction::Column;
    let root = tree.insert(None, Box::new(Empty), column.clone());
    let row = tree.insert(Some(root), Box::new(Empty), Style::default());
    let mut text_column = column.clone();
    text_column.layout.grow = 1.0;
    text_column.layout.basis = Length::px(0.0);
    text_column.layout.min_width = Length::px(0.0);
    let text = tree.insert(Some(row), Box::new(Empty), text_column);
    let broken = Rc::new(Cell::new(None));
    let leaf = tree.insert(
        Some(text),
        Box::new(Wrapper(Rc::clone(&broken))),
        Style::default(),
    );
    tree.insert(Some(row), Box::new(Empty), fixed(150.0, 30.0));

    for width in [700.0, 500.0, 900.0, 500.0] {
        tree.layout(Size {
            width,
            height: 800.0,
        });
        let laid_out = tree.rect(leaf).expect("the leaf is laid out").width();
        assert_eq!(
            broken.get(),
            Some(laid_out),
            "at a {width} wide window the leaf was last measured at the width it is laid out at"
        );
    }
}

#[test]
fn logical_padding_margin_border_and_child_local_inset_follow_direction() {
    use crate::style::EdgeValues;
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    let mut tree = WidgetTree::new();
    let mut style = fixed(100.0, 80.0);
    style.layout.direction = Direction::Column;
    style.layout.align_items = Some(Align::Start);
    style.layout.padding = EdgeValues::Logical {
        top: 0.0,
        bottom: 0.0,
        start: 8.0,
        end: 12.0,
    }
    .map(|side| Length::px(side).into());
    style.layout.border_width = EdgeValues::Logical {
        top: 0.0,
        bottom: 0.0,
        start: 3.0,
        end: 1.0,
    };
    let root = tree.insert(None, Box::new(Empty), style);
    let mut flow = fixed(20.0, 10.0);
    flow.layout.margin = EdgeValues::Logical {
        top: 0.0,
        bottom: 0.0,
        start: 7.0,
        end: 2.0,
    }
    .map(|side| Length::px(side).into());
    let flow = tree.insert(Some(root), Box::new(Empty), flow);
    let mut absolute = fixed(14.0, 10.0);
    absolute.layout.position = Position::Absolute;
    absolute.layout.inset = EdgeValues::Logical {
        top: Length::px(24.0),
        bottom: Length::Auto,
        start: Length::px(9.0),
        end: Length::Auto,
    };
    let absolute = tree.insert(Some(root), Box::new(Empty), absolute);

    tree.layout(viewport);
    assert_eq!(tree.rect(flow).expect("flow rectangle").x0, 18.0);
    assert_eq!(tree.rect(absolute).expect("absolute rectangle").x0, 12.0);
    tree.set_node_writing_direction(absolute, WritingDirection::RightToLeft);
    tree.layout(viewport);
    assert_eq!(tree.rect(absolute).expect("RTL child in LTR host").x1, 90.0);
    tree.set_writing_direction(WritingDirection::RightToLeft);
    tree.layout(viewport);
    assert_eq!(tree.rect(flow).expect("mirrored flow").x1, 82.0);
    assert_eq!(tree.rect(absolute).expect("RTL child in RTL host").x1, 88.0);
}

/// A text of a width the test sets, which wraps at the width it is offered.
struct Wrapping(Rc<Cell<f32>>);

impl Widget for Wrapping {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let whole = self.0.get();
        let offered = match (input.known_width, input.available_width) {
            (Some(width), _) | (None, AvailableSpace::Definite(width)) => width,
            (None, AvailableSpace::MinContent) => whole / 4.0,
            (None, AvailableSpace::MaxContent) => whole,
        };
        let width = whole.min(offered.max(1.0));
        Some(Size {
            width,
            height: 10.3 * (whole / width).ceil(),
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// Two trees with the same nodes and changes, where only the first may lay
/// out a box of a fixed size on its own.
struct Twins {
    trees: [WidgetTree; 2],
    nodes: Vec<WidgetId>,
    texts: Vec<(WidgetId, Rc<Cell<f32>>)>,
}

impl Twins {
    fn new(style: &Style) -> Twins {
        let mut twins = Twins {
            trees: [WidgetTree::new(), WidgetTree::new()],
            nodes: Vec::new(),
            texts: Vec::new(),
        };
        twins.insert(None, style);
        twins
    }

    fn add(&mut self, parent: Option<WidgetId>, style: &Style, text: Option<f32>) -> WidgetId {
        let width = Rc::new(Cell::new(text.unwrap_or_default()));
        let ids = self.trees.each_mut().map(|tree| {
            let widget: Box<dyn Widget> = match text {
                Some(_) => Box::new(Wrapping(width.clone())),
                None => Box::new(Empty),
            };
            tree.insert(parent, widget, style.clone())
        });
        assert_eq!(ids[0], ids[1]);
        self.nodes.push(ids[0]);
        if text.is_some() {
            self.texts.push((ids[0], width));
        }
        ids[0]
    }

    fn insert(&mut self, parent: Option<WidgetId>, style: &Style) -> WidgetId {
        self.add(parent, style, None)
    }

    fn text(&mut self, parent: WidgetId, width: f32) -> WidgetId {
        self.add(Some(parent), &Style::default(), Some(width))
    }

    fn set_text(&mut self, at: usize, width: f32) {
        let (id, text) = &self.texts[at];
        text.set(width);
        for tree in &mut self.trees {
            tree.mark(*id, Dirty::Layout);
        }
    }

    /// Lays both trees out and returns the rectangles, which must be the same.
    /// Only a node without children may paint in one of them alone, which happens
    /// when the engine asked it for other widths before.
    fn layout(&mut self, viewport: Size) -> Vec<Rect> {
        let [boxes, whole] = &mut self.trees;
        if whole.layout_is_dirty() {
            whole.layout_dirty = true;
        }
        assert_eq!(boxes.layout(viewport), whole.layout(viewport));
        let mut rects = Vec::new();
        for &id in &self.nodes {
            let shown = |tree: &WidgetTree| {
                tree.nodes.get(id).map(|node| {
                    let end = tree.scroll_end_offset(id);
                    let painted = (!node.rect.is_empty()).then_some((
                        node.paint_rect,
                        node.paint_content,
                        node.paint_shift,
                    ));
                    (node.rect, node.content, node.clip, painted, end)
                })
            };
            assert_eq!(shown(boxes), shown(whole), "{id:?}");
            let paints = |tree: &WidgetTree| {
                let node = tree.nodes.get(id);
                node.is_some_and(|node| node.dirty != Dirty::Clean)
            };
            let is_leaf = whole.children(id).is_none_or(<[_]>::is_empty);
            assert!(
                is_leaf || paints(boxes) == paints(whole),
                "{id:?} paints as it does after a whole layout"
            );
            rects.extend(boxes.rect(id));
        }
        for tree in &mut self.trees {
            tree.clear_dirty();
        }
        rects
    }
}

const TWIN_VIEWPORT: Size = Size {
    width: 300.0,
    height: 200.0,
};

/// A style whose box is of a fixed size about half the time.
fn boxy_style() -> impl Strategy<Value = Style> {
    let side = || {
        prop_oneof![
            4 => (20.0f32..180.0).prop_map(Length::px),
            1 => Just(Length::Auto),
            1 => (10.0f32..120.0).prop_map(Length::pct),
        ]
    };
    let spacing = || {
        prop_oneof![
            3 => Just(Length::px(0.0)),
            3 => (0.0f32..9.0).prop_map(Length::px),
            1 => (9.0f32..40.0).prop_map(Length::px),
            1 => (0.0f32..20.0).prop_map(Length::pct),
        ]
    };
    let limit = || {
        prop_oneof![
            6 => Just(Length::Auto),
            1 => (10.0f32..150.0).prop_map(Length::px),
            1 => (10.0f32..100.0).prop_map(Length::pct),
        ]
    };
    (
        (side(), side(), limit(), limit(), limit(), limit()),
        (spacing(), spacing(), 0.0f32..6.0, limit()),
        (
            prop_oneof![3 => Just(0.0f32), 1 => Just(1.0)],
            prop_oneof![1 => Just(0.0f32), 3 => Just(0.0), 2 => Just(1.0)],
        ),
        (
            any::<bool>(),
            any::<bool>(),
            0..12_u8,
            prop_oneof![
                Just(Overflow::Visible),
                Just(Overflow::Clip),
                Just(Overflow::Scroll)
            ],
            prop::option::of(prop_oneof![
                Just(Align::Start),
                Just(Align::End),
                Just(Align::Center),
                Just(Align::Stretch)
            ]),
        ),
    )
        .prop_map(
            |(
                (width, height, min_width, min_height, max_width, max_height),
                (padding, margin, gap, basis),
                (grow, shrink),
                (column, wrap, kind, overflow, align),
            )| {
                let mut style = Style::default();
                let layout = &mut style.layout;
                (layout.width, layout.height) = (width, height);
                (layout.min_width, layout.min_height) = (min_width, min_height);
                (layout.max_width, layout.max_height) = (max_width, max_height);
                layout.padding = Edges::all(padding.into()).into();
                layout.margin = Edges::all(margin.into()).into();
                layout.gap = (Size {
                    width: gap,
                    height: gap,
                })
                .into();
                (layout.basis, layout.grow, layout.shrink) = (basis, grow, shrink);
                layout.wrap = wrap;
                layout.overflow = overflow;
                layout.align_items = align;
                if column {
                    layout.direction = Direction::Column;
                }
                match kind {
                    0 => layout.position = Position::Absolute,
                    1 | 2 => layout.display = Display::Block,
                    #[cfg(feature = "grid")]
                    3 | 4 => {
                        layout.display = Display::Grid;
                        layout.grid_columns = vec![Track::Px(40.0), Track::Fr(1.0)];
                    }
                    5 => layout.hidden = true,
                    _ => {}
                }
                style
            },
        )
}

#[derive(Clone, Debug)]
enum TwinChange {
    Text(usize, f32),
    Add(usize, Box<Style>),
    Remove(usize),
    Padding(usize, f32),
    Width(usize, f32),
    Scroll(usize, f32),
    Pin(usize, bool),
    Resize(f32),
    Frame,
}

fn twin_change() -> impl Strategy<Value = TwinChange> {
    let at = || 0..64_usize;
    prop_oneof![
        8 => (at(), 1.0f32..260.0).prop_map(|(at, width)| TwinChange::Text(at, width)),
        1 => (at(), boxy_style()).prop_map(|(at, style)| TwinChange::Add(at, Box::new(style))),
        1 => at().prop_map(TwinChange::Remove),
        1 => (at(), 0.0f32..12.0).prop_map(|(at, side)| TwinChange::Padding(at, side)),
        1 => (at(), 10.0f32..200.0).prop_map(|(at, width)| TwinChange::Width(at, width)),
        2 => (at(), 0.0f32..30.0).prop_map(|(at, y)| TwinChange::Scroll(at, y)),
        1 => (at(), any::<bool>()).prop_map(|(at, pins)| TwinChange::Pin(at, pins)),
        1 => (100.0f32..400.0).prop_map(TwinChange::Resize),
        8 => Just(TwinChange::Frame),
    ]
}

proptest! {
    #[test]
    fn a_box_laid_out_on_its_own_ends_where_the_whole_layout_puts_it(
        nodes in proptest::collection::vec((0..64_usize, boxy_style(), 0..3_usize), 1..14),
        changes in proptest::collection::vec(twin_change(), 1..24),
    ) {
        let mut twins = Twins::new(&Style::default());
        for (parent, style, texts) in nodes {
            let parent = twins.nodes[parent % twins.nodes.len()];
            if twins.texts.iter().any(|(text, _)| *text == parent) {
                continue;
            }
            let id = twins.insert(Some(parent), &style);
            for text in 0..texts {
                twins.text(id, 37.7 + 61.3 * text as f32);
            }
        }
        let mut viewport = TWIN_VIEWPORT;
        twins.layout(viewport);
        for change in changes {
            let count = twins.nodes.len();
            match change {
                TwinChange::Text(at, width) if !twins.texts.is_empty() => {
                    twins.set_text(at % twins.texts.len(), width);
                }
                TwinChange::Add(at, style) => {
                    let parent = twins.nodes[at % count];
                    twins.insert(Some(parent), &style);
                }
                TwinChange::Remove(at) if at % count != 0 => {
                    let id = twins.nodes[at % count];
                    for tree in &mut twins.trees {
                        tree.remove(id);
                    }
                    let live = &twins.trees[0].nodes;
                    twins.nodes.retain(|id| live.contains_key(*id));
                    twins.texts.retain(|(id, _)| live.contains_key(*id));
                }
                TwinChange::Padding(at, side) => {
                    let id = twins.nodes[at % count];
                    for tree in &mut twins.trees {
                        tree.nodes[id].base.layout.padding =
                            Edges::all(Length::px(side).into()).into();
                        tree.re_resolve(id);
                    }
                }
                TwinChange::Width(at, width) if at % count != 0 => {
                    let id = twins.nodes[at % count];
                    for tree in &mut twins.trees {
                        tree.nodes[id].base.layout.width = Length::px(width);
                        tree.re_resolve(id);
                    }
                }
                TwinChange::Scroll(at, y) => {
                    let id = twins.nodes[at % count];
                    for tree in &mut twins.trees {
                        tree.set_scroll_offset(id, Point { x: 0.0, y });
                    }
                }
                TwinChange::Pin(at, pins) => {
                    let id = twins.nodes[at % count];
                    for tree in &mut twins.trees {
                        tree.set_pin(id, pins.then_some((0, 0.0)));
                    }
                }
                TwinChange::Resize(width) => viewport.width = width,
                TwinChange::Frame => {
                    twins.layout(viewport);
                }
                _ => {}
            }
        }
        twins.layout(viewport);
    }
}

#[test]
fn a_change_inside_a_box_of_a_fixed_size_lays_out_that_box_alone() {
    let mut twins = Twins::new(&Style::default());
    let mut panel = fixed(80.0, 60.0);
    panel.layout.shrink = 0.0;
    panel.layout.direction = Direction::Column;
    let panel = twins.insert(Some(twins.nodes[0]), &panel);
    twins.text(panel, 60.0);
    twins.text(panel, 30.0);
    let before = twins.layout(TWIN_VIEWPORT);

    twins.set_text(0, 150.0);
    assert!(!twins.trees[0].layout_dirty);
    assert!(twins.trees[0].layout_is_dirty());
    let after = twins.layout(TWIN_VIEWPORT);
    assert_eq!(after[1], before[1]);
    assert_ne!(after[2], before[2]);
    assert!(after[3].y0 > before[3].y0, "the second text moves down");
}

#[cfg(feature = "grid")]
#[test]
fn a_cell_with_one_fixed_side_still_moves_the_cells_after_it() {
    for transposed in [false, true] {
        let mut grid = Style::default();
        grid.layout.display = Display::Grid;
        grid.layout.align_items = Some(Align::Start);
        grid.layout.justify_content = Some(Justify::Start);
        let mut cell = Style::default();
        cell.layout.shrink = 0.0;
        if transposed {
            grid.layout.display = Display::Flex;
            cell.layout.height = Length::px(40.0);
        } else {
            grid.layout.grid_columns = vec![Track::Px(80.0)];
            cell.layout.width = Length::px(80.0);
        }
        let mut twins = Twins::new(&Style::default());
        let grid = twins.insert(Some(twins.nodes[0]), &grid);
        let first = twins.insert(Some(grid), &cell);
        twins.text(first, 60.0);
        let second = twins.insert(Some(grid), &cell);
        twins.text(second, 60.0);
        let before = twins.layout(TWIN_VIEWPORT);

        twins.set_text(0, 150.0);
        let after = twins.layout(TWIN_VIEWPORT);
        assert_ne!(after[4], before[4], "the second cell moves");
    }
}

/// The style of a column of a fixed size.
fn fixed_box(width: f32, height: f32) -> Style {
    let mut style = fixed(width, height);
    style.layout.shrink = 0.0;
    style.layout.direction = Direction::Column;
    style
}

#[test]
fn a_box_in_a_box_starts_where_the_outer_one_moved_it() {
    let mut twins = Twins::new(&Style::default());
    let outer = twins.insert(Some(twins.nodes[0]), &fixed_box(80.0, 90.0));
    twins.text(outer, 60.0);
    let inner = twins.insert(Some(outer), &fixed_box(60.0, 40.0));
    twins.text(inner, 40.0);
    let before = twins.layout(TWIN_VIEWPORT);
    twins.set_text(1, 90.0);
    twins.layout(TWIN_VIEWPORT);
    twins.set_text(0, 150.0);
    let moved = twins.layout(TWIN_VIEWPORT);
    assert!(moved[3].y0 > before[3].y0, "the inner box moves");
    twins.set_text(1, 40.0);
    twins.layout(TWIN_VIEWPORT);
}

#[test]
fn a_change_of_hidden_content_leaves_the_box_around_it_in_its_place() {
    let mut twins = Twins::new(&Style::default());
    let mut row = fixed_box(200.0, 90.0);
    row.layout.direction = Direction::Row;
    let row = twins.insert(Some(twins.nodes[0]), &row);
    twins.text(row, 60.0);
    let shown = twins.insert(Some(row), &fixed_box(60.0, 40.0));
    let mut hidden = Style::default();
    hidden.layout.hidden = true;
    let hidden = twins.insert(Some(shown), &hidden);
    twins.text(hidden, 40.0);
    twins.layout(TWIN_VIEWPORT);
    twins.set_text(1, 90.0);
    twins.layout(TWIN_VIEWPORT);
    let root = twins.nodes[0];
    twins.text(root, 20.0);
    twins.layout(TWIN_VIEWPORT);
}

#[test]
fn a_box_smaller_than_its_padding_ends_where_the_whole_layout_puts_it() {
    let mut block = Style::default();
    block.layout.display = Display::Block;
    let mut twins = Twins::new(&block);
    let mut small = fixed_box(20.0, 20.0);
    small.layout.padding = Edges::all(Length::px(15.0).into()).into();
    let small = twins.insert(Some(twins.nodes[0]), &small);
    twins.text(small, 60.0);
    twins.layout(TWIN_VIEWPORT);
    twins.set_text(0, 90.0);
    twins.layout(TWIN_VIEWPORT);
}

/// Changes the texts in the rows of the pinning `column` after its first row
/// went.
fn change_texts_in_pinned_rows(mut twins: Twins, column: WidgetId, row: &Style) {
    let rows: Vec<_> = (0..4)
        .map(|_| {
            let row = twins.insert(Some(column), row);
            twins.text(row, 30.0);
            row
        })
        .collect();
    for tree in &mut twins.trees {
        tree.set_pin(column, Some((2, 7.3)));
    }
    twins.layout(TWIN_VIEWPORT);
    for tree in &mut twins.trees {
        tree.remove(rows[0]);
        tree.set_pin(column, Some((1, 7.3)));
    }
    let live = &twins.trees[0].nodes;
    twins.nodes.retain(|id| live.contains_key(*id));
    twins.texts.remove(0);
    twins.layout(TWIN_VIEWPORT);
    for at in 0..3 {
        twins.set_text(at, 120.0);
        twins.layout(TWIN_VIEWPORT);
    }
}

#[test]
fn a_box_in_a_pinning_column_keeps_the_fraction_of_its_row() {
    let mut column = Style::default();
    column.layout.direction = Direction::Column;
    let twins = Twins::new(&column);
    let root = twins.nodes[0];
    change_texts_in_pinned_rows(twins, root, &fixed_box(80.0, 20.4));
}

#[test]
fn a_box_around_a_pinning_column_ends_where_its_rows_end() {
    let mut twins = Twins::new(&Style::default());
    let mut around = Style::default();
    around.layout.align_self = Some(Align::Start);
    let around = twins.insert(Some(twins.nodes[0]), &around);
    let fixed = twins.insert(Some(around), &fixed_box(80.0, 61.2));
    let mut column = Style::default();
    column.layout.direction = Direction::Column;
    column.layout.shrink = 0.0;
    let column = twins.insert(Some(fixed), &column);
    let mut row = Style::default();
    row.layout.height = Length::px(20.4);
    row.layout.shrink = 0.0;
    change_texts_in_pinned_rows(twins, column, &row);
}
