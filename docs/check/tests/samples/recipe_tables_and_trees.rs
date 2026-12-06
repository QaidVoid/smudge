//! Mirrors docs/guide/recipes/tables-and-trees.md: its Rust samples, held
//! as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use smudge::prelude::*;

#[test]
fn a_sortable_table_sorts_its_rows() {
    use std::rc::Rc;

    use smudge::core::semantics::SortDirection;
    use smudge::prelude::*;

    #[derive(Clone, PartialEq)]
    struct Contact {
        name: String,
        size: u64,
    }

    let contacts: RwSignal<Rc<[Contact]>> = RwSignal::new(Rc::from([
        Contact {
            name: String::from("Grace"),
            size: 4,
        },
        Contact {
            name: String::from("Ada"),
            size: 12,
        },
        Contact {
            name: String::from("Linus"),
            size: 31,
        },
    ]));
    let asked = RwSignal::new(None::<(usize, SortDirection)>);
    let order_by = asked.clone();
    let listed: Memo<Rc<[Contact]>> = Memo::new(move || {
        let mut rows: Vec<Contact> = contacts.get().iter().cloned().collect();
        rows.sort_by(|left, right| match order_by.get() {
            Some((column, direction)) => {
                let order = match column {
                    0 => left.name.cmp(&right.name),
                    _ => left.size.cmp(&right.size),
                };
                if direction == SortDirection::Descending {
                    order.reverse()
                } else {
                    order
                }
            }
            None => std::cmp::Ordering::Equal,
        });
        Rc::from(rows)
    });

    let visible_rows = listed.clone();
    let view = table(
        [
            Column::new("Name", 180.0, 80.0, Align::Start, true),
            Column::new("Size", 90.0, 60.0, Align::End, true),
        ],
        move || visible_rows.get(),
        |contact| contact.name.clone(),
        |contact, column_index| {
            if column_index == 0 {
                label(contact.name.clone())
            } else {
                label(format!("{} kB", contact.size))
            }
        },
    )
    .height(px(320.0));

    let mirror = view.sort();
    let sort_request = asked.clone();
    RenderEffect::new(move || sort_request.set(mirror.get()));

    asked.set(Some((0, SortDirection::Ascending)));
    let names: Vec<String> = listed.get().iter().map(|row| row.name.clone()).collect();
    assert_eq!(
        names,
        vec![
            String::from("Ada"),
            String::from("Grace"),
            String::from("Linus")
        ],
        "the memo sorts by the asked column"
    );
    asked.set(Some((0, SortDirection::Descending)));
    assert_eq!(
        listed.get().iter().next().map(|row| row.name.clone()),
        Some(String::from("Linus")),
        "the direction flips the order"
    );
}

#[test]
fn lazy_tree_sample() {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use smudge::prelude::*;

    #[derive(Clone)]
    struct Folder {
        id: u64,
        name: String,
    }

    fn load(id: u64) -> Vec<Folder> {
        match id {
            0 => vec![
                Folder {
                    id: 1,
                    name: String::from("src"),
                },
                Folder {
                    id: 2,
                    name: String::from("docs"),
                },
            ],
            1 => vec![Folder {
                id: 3,
                name: String::from("views"),
            }],
            _ => Vec::new(),
        }
    }

    fn project_tree() -> TreeView<u64> {
        let cache: Rc<RefCell<HashMap<u64, Rc<[Folder]>>>> = Rc::new(RefCell::new(HashMap::new()));
        let children = move |folder: &Folder| {
            let mut cache = cache.borrow_mut();
            Rc::clone(cache.entry(folder.id).or_insert_with(|| Rc::from(load(folder.id))))
        };
        tree_view(
            || Rc::from([Folder {
                id: 0,
                name: String::from("project"),
            }]),
            children,
            |folder| folder.id,
            24.0,
            |folder, depth| label(format!("{}{}", "  ".repeat(depth), folder.name)),
        )
        .height(px(320.0))
    }

    let tree = project_tree();
    let open = tree.expanded();
    let picked = tree.selected();

}
