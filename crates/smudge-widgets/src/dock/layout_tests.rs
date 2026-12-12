use proptest::prelude::*;

use super::*;

fn group(panels: &[&str], active: &str) -> DockNode {
    DockNode::Group {
        panels: panels.iter().map(|key| (*key).to_owned()).collect(),
        active: active.to_owned(),
    }
}

fn split(direction: Direction, ratio: f32, first: DockNode, second: DockNode) -> DockNode {
    DockNode::Split {
        direction,
        inline_order: false,
        ratio,
        first: Box::new(first),
        second: Box::new(second),
    }
}

#[test]
fn a_center_move_appends_and_activates_the_tab_and_collapses_the_source() -> Result<(), DockError> {
    let mut layout = DockLayout::new(split(
        Direction::Row,
        0.35,
        group(&["editor"], "editor"),
        group(&["files", "search"], "files"),
    ))?;

    layout.move_panel("editor", &[Branch::Second], Zone::Center)?;

    assert_eq!(
        layout.root(),
        Some(&group(&["files", "search", "editor"], "editor"))
    );
    Ok(())
}

#[test]
fn each_edge_splits_the_group_in_the_drop_direction() -> Result<(), DockError> {
    for (zone, direction, new_first) in [
        (Zone::Left, Direction::Row, true),
        (Zone::Right, Direction::Row, false),
        (Zone::Top, Direction::Column, true),
        (Zone::Bottom, Direction::Column, false),
    ] {
        let mut layout = DockLayout::new(group(&["editor", "files", "outline"], "outline"))?;
        layout.move_panel("outline", &[], zone)?;

        let original = group(&["editor", "files"], "files");
        let added = group(&["outline"], "outline");
        let (first, second) = if new_first {
            (added, original)
        } else {
            (original, added)
        };
        assert_eq!(
            layout.root(),
            Some(&split(direction, 0.5, first, second)),
            "{zone:?}"
        );
    }
    Ok(())
}

#[test]
fn moving_to_ones_own_center_or_splitting_a_sole_tab_changes_nothing() -> Result<(), DockError> {
    let mut layout = DockLayout::new(split(
        Direction::Column,
        0.4,
        group(&["files", "search"], "search"),
        group(&["editor"], "editor"),
    ))?;
    let original = layout.clone();

    layout.move_panel("files", &[Branch::First], Zone::Center)?;
    assert_eq!(layout, original);
    layout.move_panel("editor", &[Branch::Second], Zone::Left)?;
    assert_eq!(layout, original);
    Ok(())
}

#[test]
fn moving_between_nested_groups_keeps_the_destination_after_source_collapse()
-> Result<(), DockError> {
    let mut layout = DockLayout::new(split(
        Direction::Row,
        0.45,
        group(&["editor"], "editor"),
        split(
            Direction::Column,
            0.65,
            group(&["files"], "files"),
            group(&["terminal"], "terminal"),
        ),
    ))?;

    layout.move_panel("editor", &[Branch::Second, Branch::First], Zone::Bottom)?;

    assert_eq!(
        layout.root(),
        Some(&split(
            Direction::Column,
            0.65,
            split(
                Direction::Column,
                0.5,
                group(&["files"], "files"),
                group(&["editor"], "editor")
            ),
            group(&["terminal"], "terminal"),
        ))
    );
    Ok(())
}

#[test]
fn closing_the_active_tab_picks_the_right_neighbor_then_the_left() -> Result<(), DockError> {
    let mut layout = DockLayout::new(group(&["files", "editor", "outline"], "editor"))?;

    layout.close("editor")?;
    assert_eq!(
        layout.root(),
        Some(&group(&["files", "outline"], "outline"))
    );
    layout.close("outline")?;
    assert_eq!(layout.root(), Some(&group(&["files"], "files")));
    layout.close("files")?;
    assert!(layout.root().is_none());
    Ok(())
}

#[test]
fn reordering_keeps_the_active_tab_and_clamps_the_final_index() -> Result<(), DockError> {
    let mut layout = DockLayout::default();
    layout.add("files", &[])?;
    layout.add("editor", &[])?;
    layout.add("outline", &[])?;
    assert_eq!(
        layout.root(),
        Some(&group(&["files", "editor", "outline"], "outline"))
    );

    layout.activate("editor")?;
    layout.move_tab("editor", usize::MAX)?;
    assert_eq!(
        layout.root(),
        Some(&group(&["files", "outline", "editor"], "editor"))
    );
    layout.move_tab("outline", 0)?;
    assert_eq!(
        layout.root(),
        Some(&group(&["outline", "files", "editor"], "editor"))
    );
    layout.close("files")?;
    assert_eq!(
        layout.root(),
        Some(&group(&["outline", "editor"], "editor"))
    );
    Ok(())
}

#[test]
fn an_imported_tree_repairs_empty_groups_and_missing_active_tabs() -> Result<(), DockError> {
    let layout = DockLayout::new(split(
        Direction::Column,
        f32::NAN,
        split(
            Direction::Row,
            0.2,
            group(&[], ""),
            group(&["files", "search"], "gone"),
        ),
        group(&["editor"], "editor"),
    ))?;

    assert_eq!(
        layout.root(),
        Some(&split(
            Direction::Column,
            0.5,
            group(&["files", "search"], "files"),
            group(&["editor"], "editor"),
        ))
    );
    Ok(())
}

#[test]
fn a_split_ratio_stays_in_range_for_any_float() -> Result<(), DockError> {
    let first = group(&["files"], "files");
    let second = group(&["editor"], "editor");
    let mut layout = DockLayout::new(split(Direction::Row, 0.5, first.clone(), second.clone()))?;

    for (requested, ratio) in [
        (f32::NEG_INFINITY, 0.0),
        (f32::INFINITY, 1.0),
        (0.25, 0.25),
        (f32::NAN, 0.5),
    ] {
        layout.set_ratio(&[], requested)?;
        assert_eq!(
            layout.root(),
            Some(&split(Direction::Row, ratio, first.clone(), second.clone()))
        );
    }
    Ok(())
}

#[test]
fn stale_requests_and_duplicate_keys_leave_the_layout_untouched() -> Result<(), DockError> {
    let duplicate = split(
        Direction::Row,
        0.5,
        group(&["editor"], "editor"),
        group(&["editor"], "editor"),
    );
    assert_eq!(DockLayout::new(duplicate), Err(DockError::DuplicatePanel));

    let file_path = &[Branch::First];
    let mut layout = DockLayout::new(split(
        Direction::Row,
        0.35,
        group(&["files"], "files"),
        group(&["editor"], "editor"),
    ))?;
    let original = layout.clone();

    assert_eq!(
        layout.move_panel("gone", file_path, Zone::Top),
        Err(DockError::PanelNotFound)
    );
    assert_eq!(
        layout.move_panel("files", &[], Zone::Center),
        Err(DockError::GroupNotFound)
    );
    assert_eq!(
        layout.move_panel("files", &[Branch::Second, Branch::First], Zone::Top),
        Err(DockError::GroupNotFound)
    );
    assert_eq!(layout.move_tab("gone", 0), Err(DockError::PanelNotFound));
    assert_eq!(layout.activate("gone"), Err(DockError::PanelNotFound));
    assert_eq!(layout.close("gone"), Err(DockError::PanelNotFound));
    assert_eq!(
        layout.add("editor", file_path),
        Err(DockError::DuplicatePanel)
    );
    assert_eq!(layout.add("search", &[]), Err(DockError::GroupNotFound));
    assert_eq!(
        layout.set_ratio(file_path, 0.2),
        Err(DockError::SplitNotFound)
    );
    assert_eq!(layout, original);
    Ok(())
}

#[derive(Debug)]
enum Edit {
    Add(u8, usize),
    Move(u8, usize, Zone),
    Close(u8),
    Activate(u8),
    Reorder(u8, usize),
    Ratio(usize, f32),
    Float(u8, Rect),
    MoveFloat(u8, Rect),
}

fn rect() -> impl Strategy<Value = Rect> {
    (
        -200.0..200.0f32,
        -200.0..200.0f32,
        -20.0..250.0f32,
        -20.0..250.0f32,
    )
        .prop_map(|(x, y, w, h)| Rect::new(x, y, x + w, y + h))
}

fn edit() -> impl Strategy<Value = Edit> {
    let key = 0u8..12;
    let position = 0usize..16;
    prop_oneof![
        3 => (key.clone(), position.clone()).prop_map(|(key, target)| Edit::Add(key, target)),
        4 => (key.clone(), position.clone(), prop::sample::select(vec![Zone::Center, Zone::Left, Zone::Right, Zone::Top, Zone::Bottom]))
            .prop_map(|(key, target, zone)| Edit::Move(key, target, zone)),
        2 => key.clone().prop_map(Edit::Close),
        1 => key.clone().prop_map(Edit::Activate),
        1 => (key.clone(), position.clone()).prop_map(|(key, index)| Edit::Reorder(key, index)),
        2 => (position, any::<f32>()).prop_map(|(target, ratio)| Edit::Ratio(target, ratio)),
        3 => (key.clone(), rect()).prop_map(|(key, rect)| Edit::Float(key, rect)),
        2 => (key, rect()).prop_map(|(key, rect)| Edit::MoveFloat(key, rect)),
    ]
}

#[derive(Default)]
struct TreeView {
    groups: Vec<GroupPath>,
    splits: Vec<GroupPath>,
    keys: HashSet<String>,
}

impl TreeView {
    fn inspect(layout: &DockLayout) -> Result<Self, TestCaseError> {
        let mut view = Self::default();
        if let Some(root) = layout.root() {
            view.visit(root, &mut Vec::new())?;
        }
        for group in layout.floating() {
            prop_assert!(
                view.keys.insert(group.panel().to_owned()),
                "duplicate panel {}",
                group.panel()
            );
            prop_assert!(group.rect().width() >= MIN_FLOAT_WIDTH);
            prop_assert!(group.rect().height() >= MIN_FLOAT_HEIGHT);
        }
        Ok(view)
    }

    fn visit(&mut self, node: &DockNode, path: &mut GroupPath) -> Result<(), TestCaseError> {
        match node {
            DockNode::Group { panels, active } => {
                prop_assert!(!panels.is_empty());
                prop_assert!(panels.contains(active));
                for key in panels {
                    prop_assert!(self.keys.insert(key.clone()), "duplicate panel {key}");
                }
                self.groups.push(path.clone());
            }
            DockNode::Split {
                ratio,
                first,
                second,
                ..
            } => {
                prop_assert!((0.0..=1.0).contains(ratio));
                self.splits.push(path.clone());
                for (branch, child) in [(Branch::First, first), (Branch::Second, second)] {
                    path.push(branch);
                    self.visit(child, path)?;
                    path.pop();
                }
            }
        }
        Ok(())
    }
}

fn path_for(paths: &[GroupPath], index: usize) -> &[Branch] {
    paths
        .get(index % (paths.len() + 1))
        .map_or(&[Branch::First; 16], Vec::as_slice)
}

proptest! {
    #[test]
    fn arbitrary_edits_preserve_the_normal_tree_and_the_expected_panel_keys(
        edits in prop::collection::vec(edit(), 1..100),
    ) {
        let mut layout = DockLayout::default();
        let mut expected = HashSet::new();

        for edit in edits {
            let before = layout.clone();
            let view = TreeView::inspect(&layout)?;
            let result = match edit {
                Edit::Add(key, target) => {
                    let key = key.to_string();
                    let target = if view.groups.is_empty() && target % 2 == 0 {
                        &[]
                    } else {
                        path_for(&view.groups, target)
                    };
                    let result = layout.add(&key, target);
                    if result.is_ok() {
                        prop_assert!(expected.insert(key));
                    }
                    result
                }
                Edit::Move(key, target, zone) => {
                    let path = if view.groups.is_empty() && target % 2 == 0 { &[] } else { path_for(&view.groups, target) };
                    layout.move_panel(&key.to_string(), path, zone)
                }
                Edit::Close(key) => {
                    let key = key.to_string();
                    let result = layout.close(&key);
                    if result.is_ok() {
                        prop_assert!(expected.remove(&key));
                    }
                    result
                }
                Edit::Activate(key) => layout.activate(&key.to_string()),
                Edit::Reorder(key, index) => layout.move_tab(&key.to_string(), index),
                Edit::Ratio(target, ratio) => layout.set_ratio(path_for(&view.splits, target), ratio),
                Edit::Float(key, rect) => layout.float(&key.to_string(), rect),
                Edit::MoveFloat(key, rect) => layout.move_floating(&key.to_string(), rect),
            };

            if result.is_err() {
                prop_assert_eq!(&layout, &before, "{edit:?} changed the layout despite returning {result:?}", edit = edit, result = result);
            }
            prop_assert_eq!(&TreeView::inspect(&layout)?.keys, &expected);
            if let Some(root) = layout.root() {
                let normalized = DockLayout::new(root.clone());
                prop_assert_eq!(normalized.as_ref().ok().and_then(DockLayout::root), Some(root));
            }
        }
    }
}

#[test]
fn invalid_floating_edits_do_not_remove_or_duplicate_a_panel() -> Result<(), DockError> {
    let mut layout = DockLayout::new(group(&["one", "two"], "two"))?;
    let before = layout.clone();
    let rect = Rect::new(30.0, 20.0, 210.0, 160.0);
    let invalid = Rect::new(f32::NAN, 0.0, 80.0, 42.0);
    assert_eq!(
        layout.float("two", invalid),
        Err(DockError::InvalidFloatingRect)
    );
    assert_eq!(
        layout.move_floating("one", rect),
        Err(DockError::GroupNotFound)
    );
    assert_eq!(layout, before);
    layout.float("two", rect)?;
    let floated = layout.clone();
    assert_eq!(layout.add("two", &[]), Err(DockError::DuplicatePanel));
    assert_eq!(
        layout.move_floating("two", invalid),
        Err(DockError::InvalidFloatingRect)
    );
    assert_eq!(
        layout.move_panel("two", &[Branch::First], Zone::Center),
        Err(DockError::GroupNotFound)
    );
    assert_eq!(layout, floated);
    layout.close("two")?;
    assert!(!layout.contains("two"));
    assert!(layout.floating().is_empty());
    Ok(())
}

#[test]
fn reconcile_appends_to_the_original_fallback_after_pruning() -> Result<(), DockError> {
    let mut layout = DockLayout::new(split(
        Direction::Row,
        0.35,
        group(&["removed-dock"], "removed-dock"),
        split(
            Direction::Column,
            0.6,
            group(&["editor", "source"], "source"),
            group(&["search", "outline", "removed-float"], "outline"),
        ),
    ))?;
    let rect = Rect::new(300.0, 100.0, 500.0, 240.0);
    layout.float("source", rect)?;
    layout.float("removed-float", rect)?;
    layout.reconcile(
        &[
            "editor", "search", "outline", "source", "files", "files", "logs",
        ],
        &[Branch::Second, Branch::Second],
    );
    assert_eq!(
        layout.root(),
        Some(&split(
            Direction::Column,
            0.6,
            group(&["editor"], "editor"),
            group(&["search", "outline", "files", "logs"], "outline"),
        ))
    );
    assert_eq!(layout.floating().len(), 1);
    assert_eq!(layout.floating()[0].panel(), "source");
    assert_eq!(layout.floating()[0].rect(), rect);
    Ok(())
}

#[test]
fn reconcile_can_reuse_a_fallback_whose_old_tabs_were_all_removed() -> Result<(), DockError> {
    let mut layout = DockLayout::new(split(
        Direction::Row,
        0.35,
        group(&["editor"], "editor"),
        group(&["removed"], "removed"),
    ))?;
    layout.reconcile(&["editor", "files"], &[Branch::Second]);
    assert_eq!(
        layout.root(),
        Some(&split(
            Direction::Row,
            0.35,
            group(&["editor"], "editor"),
            group(&["files"], "files"),
        ))
    );
    Ok(())
}

#[test]
fn reconcile_with_no_fallback_appends_to_the_first_surviving_group() -> Result<(), DockError> {
    let mut layout = DockLayout::new(split(
        Direction::Row,
        0.35,
        group(&["removed", "files"], "removed"),
        group(&["editor"], "editor"),
    ))?;
    layout.reconcile(&["files", "editor", "outline"], &[]);
    assert_eq!(
        layout.root(),
        Some(&split(
            Direction::Row,
            0.35,
            group(&["files", "outline"], "files"),
            group(&["editor"], "editor"),
        ))
    );
    Ok(())
}

#[test]
fn reconcile_an_empty_catalog_removes_everything_and_a_new_catalog_rebuilds_the_root()
-> Result<(), DockError> {
    let mut layout = DockLayout::new(group(&["editor", "outline"], "editor"))?;
    layout.float("outline", Rect::new(20.0, 30.0, 220.0, 180.0))?;
    layout.reconcile(&[], &[Branch::Second]);
    assert_eq!(layout, DockLayout::default());

    layout.reconcile(&["files", "files", "search"], &[Branch::Second]);
    assert_eq!(layout.root(), Some(&group(&["files", "search"], "files")));
    Ok(())
}

#[cfg(feature = "serde")]
#[test]
fn saving_and_loading_keeps_split_ratios_tab_order_and_floating_rects()
-> Result<(), Box<dyn std::error::Error>> {
    let mut layout = DockLayout::new(split(
        Direction::Column,
        0.35,
        group(&["editor", "search"], "search"),
        group(&["files", "outline"], "files"),
    ))?;
    layout.float("outline", Rect::new(30.25, 20.5, 280.0, 140.0))?;
    let loaded: DockLayout = serde_json::from_str(&serde_json::to_string(&layout)?)?;
    assert_eq!(loaded, layout);
    Ok(())
}

#[cfg(feature = "serde")]
#[test]
fn loading_repairs_ratios_empty_groups_active_tabs_and_undersized_floats()
-> Result<(), serde_json::Error> {
    let source = r#"{
        "root": {"Split": {
            "direction": "Column", "ratio": 1.75,
            "first": {"Group": {"panels": ["editor", "search"], "active": "stale"}},
            "second": {"Split": {
                "direction": "Row", "ratio": 0.5,
                "first": {"Group": {"panels": [], "active": "removed"}},
                "second": {"Group": {"panels": ["files"], "active": "files"}}
            }}
        }},
        "floating": [{"panel": "outline", "rect": {"x0": 64, "y0": 32, "x1": 2, "y1": 5}}]
    }"#;
    let layout: DockLayout = serde_json::from_str(source)?;
    assert_eq!(
        layout.root(),
        Some(&split(
            Direction::Column,
            1.0,
            group(&["editor", "search"], "editor"),
            group(&["files"], "files"),
        ))
    );
    assert_eq!(
        layout.floating()[0].rect(),
        Rect::new(64.0, 32.0, 224.0, 128.0)
    );
    Ok(())
}

#[cfg(feature = "serde")]
#[test]
fn loading_rejects_keys_shared_by_docked_and_floating_tabs() {
    let source = r#"{
        "root": {"Group": {"panels": ["editor"], "active": "editor"}},
        "floating": [{"panel": "editor", "rect": {"x0": 0, "y0": 0, "x1": 200, "y1": 100}}]
    }"#;
    assert!(serde_json::from_str::<DockLayout>(source).is_err());
}

#[cfg(feature = "serde")]
#[test]
fn loading_rejects_floating_dimensions_that_overflow() {
    let source = r#"{
        "root": null,
        "floating": [{"panel": "editor", "rect": {"x0": -3e38, "y0": 0, "x1": 3e38, "y1": 100}}]
    }"#;
    assert!(serde_json::from_str::<DockLayout>(source).is_err());
}
