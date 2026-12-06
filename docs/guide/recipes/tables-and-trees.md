# Tables and trees

<p class="lead">A table never reorders its rows: it reports which column the user pressed and which way, and the application sorts to match. A tree never asks for the children of a closed branch. This page builds a sortable table over a memo and a tree that loads a folder when it is unfolded.</p>

## A sortable table

The rows the table shows are a memo over the data and the sort the user asked for. The view writes the column and the direction to the signal `view.sort()` holds. An effect copies that into the memo's input, and the memo sorts a fresh list, so the data signal keeps the order the app saved:

```rust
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
```

Pressing the Name header sorts by name, pressing it again flips the direction, and a third press clears the sort. Because the rows are keyed by name, the selection and the focus follow their rows through a re-sort. Read `view.widths()` to save the column widths beside the rest of the app state. See [Data views](/guide/data-views#tables) for the keyboard controls.

## A tree that loads when it unfolds

`tree_view` calls `children` for a node only while the node is open, so the first unfold is the moment to load. This example uses an in-memory directory listing. A cache keyed by folder ID keeps the result, so reopening a branch does not call the loader again:

```rust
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
```

The loader runs on the interface thread, so do not perform disk or network I/O inside `children`. For a slow listing, watch `tree.expanded()` in an effect and start a [worker](/guide/recipes/work-off-the-ui-thread) for each newly opened, uncached folder. Keep pending folder IDs so a folder does not start twice. Store the results in a signal keyed by ID and have `children` read that signal. The indent in a row comes from the depth argument, which counts from zero at the roots.
