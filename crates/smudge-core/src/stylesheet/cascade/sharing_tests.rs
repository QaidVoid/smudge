use std::cell::Cell;
use std::rc::Rc;

use slotmap::SlotMap;

use super::{Cascade, Part, Subject, WidgetId};
use crate::geometry::Size;
use crate::stylesheet::Stylesheet;
use crate::stylesheet::cascade::{Contained, StyleEngine};
use crate::stylesheet::media::MediaEnvironment;
use crate::stylesheet::selector::InteractionState;
use crate::theme::ColorScheme;

fn sheet(text: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("rows.css", text);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

#[test]
fn equal_rows_under_distinct_wrappers_reuse_the_full_ordered_node_and_part_lists() {
    let mut ids = SlotMap::<WidgetId, ()>::with_key();
    let [root, a, b, first, second] = std::array::from_fn(|_| ids.insert(()));
    let lookup = |id| {
        let row = id == first || id == second;
        Some(Subject {
            root: id == root,
            parent: if row {
                Some(if id == first { a } else { b })
            } else {
                (id != root).then_some(root)
            },
            name: row.then_some("row"),
            slot: row.then_some("item"),
            classes: if id == first {
                &["x", "y"]
            } else if id == second {
                &["y", "x"]
            } else {
                &[]
            },
            conditions: 0,
            container: None,
            states: if id == second {
                InteractionState::Disabled as u8
            } else {
                0
            },
        })
    };
    let mut cascade = Cascade::default();
    let slot = cascade.reserve_app();
    cascade.replace_app(
        slot,
        sheet(
            "row { opacity: 1; } :root row { opacity: 0.3; } .y { opacity: 0.6; }
         item { opacity: 0.7; } .x { opacity: 0.5; } row:disabled { opacity: 0.2; }
         ::link { color: red; } item::link { color: green; } :root .x::link { color: blue; }",
        ),
    );
    for id in [root, a, b, first] {
        cascade.match_node(id, &lookup);
    }
    let reads = Cell::new(0);
    cascade.match_node(second, &|id| {
        if id != second {
            reads.set(reads.get() + 1);
        }
        lookup(id)
    });
    assert_eq!(reads.get(), 0, "a hit must not walk ancestors again");
    let mut rows = cascade.index.compute_matches(second, &lookup);
    let mut parts = cascade.index.part_rows(Part::Link as usize);
    rows.retain(|&r| {
        if cascade.index.get(r).part().is_some() {
            parts.push(r);
            false
        } else {
            true
        }
    });
    cascade.index.sort(&mut parts);
    assert_eq!(rows.len(), 6);
    assert_eq!(parts.len(), 3);
    for id in [first, second] {
        assert_eq!(cascade.matches.node(id).expect("row rules").rows, rows);
        let [(Part::Link, link)] = cascade.matches.parts(id) else {
            panic!("only the link has a scoped rule");
        };
        assert_eq!(link.rows, parts);
    }
}

#[test]
fn last_unmount_and_sheet_or_media_changes_release_even_empty_lists() {
    let mut ids = SlotMap::<WidgetId, ()>::with_key();
    let [a, b, root] = std::array::from_fn(|_| ids.insert(()));
    let lookup = |id| {
        Some(Subject {
            parent: None,
            name: Some("row"),
            slot: None,
            root: id == root,
            classes: &[],
            conditions: 0,
            container: None,
            states: 0,
        })
    };
    let mut cascade = Cascade::default();
    let slot = cascade.reserve_app();
    cascade.replace_app(
        slot,
        sheet(
            ":root { opacity: 1; } @media (prefers-color-scheme: dark) { row { opacity: 0.5; } }",
        ),
    );
    for id in [a, b] {
        cascade.match_node(id, &lookup);
    }
    let snapshot = |cascade: &Cascade, id| Rc::downgrade(&cascade.matches.nodes[id]);
    let empty = snapshot(&cascade, a);
    assert!(empty.ptr_eq(&snapshot(&cascade, b)));
    assert!(cascade.matches.node(b).is_none());
    cascade.match_node(root, &lookup);
    assert!(cascade.matches.node(root).is_some());
    cascade.forget(a);
    assert!(empty.upgrade().is_some());
    ids.remove(a);
    let replacement = ids.insert(());
    cascade.match_node(replacement, &lookup);
    cascade.forget(a);
    assert!(empty.ptr_eq(&snapshot(&cascade, replacement)));
    cascade.set_media_environment(MediaEnvironment::new(
        ColorScheme::Dark,
        false,
        false,
        false,
    ));
    assert!(empty.upgrade().is_none());
    cascade.match_node(b, &lookup);
    assert!(cascade.matches.node(b).is_some());
    let old = snapshot(&cascade, b);
    cascade.replace_app(slot, sheet("aside:selected { opacity: 1; }"));
    assert!(old.upgrade().is_none());
    cascade.match_node(b, &lookup);
    assert!(cascade.matches.node(b).is_none());
    let inactive = snapshot(&cascade, b);
    cascade.match_node(b, &|id| {
        let mut node = lookup(id)?;
        node.conditions = crate::stylesheet::selector::Condition::Selected as u8;
        Some(node)
    });
    assert!(inactive.upgrade().is_none());
    let last = snapshot(&cascade, b);
    cascade.forget(b);
    assert!(last.upgrade().is_none());
}

#[test]
fn a_size_that_a_container_does_not_contain_matches_nothing_and_warns_once() {
    let mut ids = SlotMap::<WidgetId, ()>::with_key();
    let [side, first, second] = std::array::from_fn(|_| ids.insert(()));
    let contained = Contained {
        inline: true,
        block: false,
        size: Some(Size {
            width: 100.0,
            height: 100.0,
        }),
    };
    let lookup = |id| {
        Some(Subject {
            root: id == side,
            parent: (id != side).then_some(side),
            name: (id != side).then_some("row"),
            slot: None,
            classes: if id == second { &["other"] } else { &[] },
            conditions: 0,
            states: 0,
            container: (id == side).then_some(("side", contained)),
        })
    };
    let mut cascade = Cascade::default();
    let slot = cascade.index.reserve_app();
    let sheet = sheet(
        "@container side (min-height: 10px) { row { padding: 1px; } }
         @container side (min-width: 10px) { row { margin: 1px; } }",
    );
    cascade.index.replace_app(slot, sheet);
    for id in [side, first, second, first] {
        cascade.rematch(id, &lookup);
    }
    let matched = cascade.matches.node(first).expect("the width matches");
    assert_eq!(matched.rows.len(), 1);
    assert_eq!(
        cascade.warned.borrow().len(),
        usize::from(cfg!(debug_assertions))
    );
}
