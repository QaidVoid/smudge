//! A tree of rows that folds open and shut: a scroll view over the nodes a
//! tree data model holds, which mounts only the rows near the viewport and
//! asks for a node's children only while the node is open.

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::Hash;
use std::rc::Rc;

use smudge_core::element::{AnyElement, Element, IntoElement, Value};
use smudge_core::hot;
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Direction, Length};
use smudge_core::widget::{Panel, panel};

use crate::activation::Activation;
use crate::signal;
use crate::virtual_list_keyed::{RowFocus, ViewMemo, keyed, view_effect};

/// One row of the flattened tree: a node and the place it sits at.
struct Visible<T, K> {
    /// The node the row shows.
    node: T,
    /// The row's stable id.
    key: K,
    /// How deep the node sits, from zero for a root.
    depth: usize,
    /// The key of the node this one is a child of, or none for a root.
    parent: Option<K>,
    /// The row's place among its siblings, from zero.
    sibling_index: usize,
    /// How many siblings the row has, itself included.
    siblings: usize,
}

/// The flattened rows, compared by identity, so the memo that holds them
/// hands a new value on only when a walk produced a new list.
struct Flat<T, K>(Rc<[Visible<T, K>]>);

impl<T, K> PartialEq for Flat<T, K> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A node the walk has not reached yet, with the place it sits at.
struct Frame<T, K> {
    /// The siblings the node belongs to.
    items: Rc<[T]>,
    /// The node's place among them.
    index: usize,
    /// How deep the node sits.
    depth: usize,
    /// The key of the node's parent, or none for a root.
    parent: Option<K>,
}

/// Walks the tree depth first from the roots, taking a node's children only
/// while the node is open, so a closed branch costs one membership check.
fn flatten<T: Clone, K: Eq + Hash + Clone>(
    roots: &Rc<[T]>,
    children: &dyn Fn(&T) -> Rc<[T]>,
    key: &dyn Fn(&T) -> K,
    open: &HashSet<K>,
) -> Vec<Visible<T, K>> {
    let mut rows = Vec::new();
    let mut stack: Vec<Frame<T, K>> = (0..roots.len())
        .rev()
        .map(|index| Frame {
            items: Rc::clone(roots),
            index,
            depth: 0,
            parent: None,
        })
        .collect();
    while let Some(frame) = stack.pop() {
        let node = frame.items[frame.index].clone();
        let item_key = key(&node);
        let is_open = open.contains(&item_key);
        // The children are taken before the node moves into the row, and
        // kept for after, so a closed node never reaches the closure.
        let kids = is_open.then(|| children(&node));
        rows.push(Visible {
            node,
            key: item_key.clone(),
            depth: frame.depth,
            parent: frame.parent,
            sibling_index: frame.index,
            siblings: frame.items.len(),
        });
        if let Some(kids) = kids {
            stack.extend((0..kids.len()).rev().map(|index| Frame {
                items: Rc::clone(&kids),
                index,
                depth: frame.depth + 1,
                parent: Some(item_key.clone()),
            }));
        }
    }
    rows
}

/// A tree view, which [`tree_view`] creates.
pub struct TreeView<K: Eq + Hash + Clone> {
    /// The keys of the nodes the user opened.
    expanded: RwSignal<HashSet<K>>,
    /// The key of the node the user picked.
    selected: RwSignal<Option<K>>,
    /// What the app does with a row that the person opens.
    activation: Rc<Activation<K>>,
    /// The tree's element.
    content: Element<Panel>,
}

impl<K: Eq + Hash + Clone + 'static> TreeView<K> {
    /// Returns the signal holding the keys of the open nodes, so the
    /// application can open or close a branch itself.
    pub fn expanded(&self) -> RwSignal<HashSet<K>> {
        self.expanded.clone()
    }

    /// Returns the signal holding the key of the picked node, so the
    /// application can pick one or read the pick.
    pub fn selected(&self) -> RwSignal<Option<K>> {
        self.selected.clone()
    }

    /// Runs `activate` with the key of a row that the person opens with Enter or
    /// a double click. Enter then picks the row as well, as it does without this.
    pub fn on_activate(self, activate: impl Fn(&K) + 'static) -> TreeView<K> {
        self.activation.set(hot::wrap1_ref(activate));
        self
    }

    /// Sets the height, which the scroll view inside needs to virtualize.
    pub fn height(mut self, height: impl Into<Value<Length>>) -> TreeView<K> {
        self.content = self.content.height(height);
        self
    }

    /// Sets the width.
    pub fn width(mut self, width: impl Into<Value<Length>>) -> TreeView<K> {
        self.content = self.content.width(width);
        self
    }
}

impl<K: Eq + Hash + Clone + 'static> IntoElement for TreeView<K> {
    fn into_any(self) -> AnyElement {
        self.content.into_any()
    }
}

/// Creates a tree view over `roots`, whose nodes open their `children`
/// while the user unfolds them, inside a scroll view that mounts only the
/// rows near the viewport.
///
/// The `roots`, `children`, and `key` callbacks may read signals and memos
/// but must not write signals, flush, or clean up owners, even indirectly.
///
/// Each node is keyed by `key`, which must return a unique, cheap and
/// stable id, exactly as the keyed virtual list requires. `row` builds a
/// row from its node and its depth, from zero for a root, which an
/// application uses to indent; the row is built when its key first enters
/// the window and stays mounted, with its reactive state, until the key
/// leaves the window. `estimate` is the height a row starts from, and must
/// be positive and finite, as the keyed virtual list's is.
///
/// The nodes a closed branch holds are never asked for: `children` runs
/// for a node only while the node is open, so a lazy data model loads a
/// branch when the user unfolds it. The rows come out in depth-first
/// order, a parent before its children, and the tree's flattening is a
/// memo, so a fold re-walks the tree once.
///
/// The view keeps its own state, which [`TreeView::expanded`] and
/// [`TreeView::selected`] hand back to the application: a press on a row
/// picks it, and so does a move to it with the keys. The forward arrow opens
/// a closed row or moves to its first child, and the backward arrow closes an
/// open row or moves to its parent.
/// These are Right and Left respectively in a left-to-right tree and swap
/// in a right-to-left tree. Up, Down, Home and End walk the mounted rows.
/// The whole tree takes one Tab stop, which lands on the row with the
/// roving focus, or the picked one, or the first.
///
/// The parent and the first child are the ones the tree has when the arrow
/// is pressed, wherever the row was when it mounted. An arrow brings its
/// destination into view, mounting it if it is far away, and requests the
/// focus for it once. Moving the focus elsewhere first, or removing the
/// destination, cancels the request. A row that leaves the window or a closed
/// branch and mounts again does not take the focus back.
///
/// The `tree` uses the parts of [`scroll`](crate::scroll()). Each mounted
/// `tree-item` matches `:selected` while picked and `:expanded` while open.
/// The content that `row` supplies keeps its own style names.
///
/// A screen reader hears a tree of tree items: each mounted row reports
/// its level from one, its place among its siblings and how many siblings
/// it has, and the tree reports how many rows the tree shows, the ones
/// scrolled out of view included. A row reports its expanded state as long
/// as it is mounted, and a leaf therefore reports closed; an application
/// that minds the difference can give its row content its own state.
///
/// A row's level, place and sibling count are read when the row mounts. A
/// row that stays mounted while an edit reshapes its siblings keeps the
/// place it was built with until its key leaves the window, like any keyed
/// row; its expanded and picked state follow their signals while it stays
/// mounted. The node type must be [`Clone`], because a walk copies every
/// node it visits out of the lists `roots` and `children` hand back.
///
/// Build the tree inside the app's build closure or before the app exists. A
/// tree built with no current owner belongs to the app that mounts it. Either
/// way, the rows and the captures of the callbacks go when the view does.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [`default_stylesheet`](crate::default_stylesheet) begins to be destroyed.
/// In debug builds, indexing rows with duplicate keys also panics.
///
/// # Examples
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::tree_view;
///
/// #[derive(Clone)]
/// struct Node {
///     id: u64,
///     name: String,
///     children: Vec<Node>,
/// }
///
/// let tree: RwSignal<Rc<[Node]>> = RwSignal::new(Rc::from(vec![
///     Node {
///         id: 1,
///         name: "src".into(),
///         children: vec![Node {
///             id: 2,
///             name: "main.rs".into(),
///             children: Vec::new(),
///         }],
///     },
/// ]));
/// let view = tree_view(
///     move || tree.get().clone(),
///     |node| Rc::from(node.children.as_slice()),
///     |node| node.id,
///     24.0,
///     |node, depth| label(format!("{}{}", "  ".repeat(depth), node.name)),
/// )
/// .height(px(320.0));
/// ```
#[track_caller]
pub fn tree_view<T, K, E>(
    roots: impl Fn() -> Rc<[T]> + 'static,
    children: impl Fn(&T) -> Rc<[T]> + 'static,
    key: impl Fn(&T) -> K + 'static,
    estimate: f32,
    row: impl Fn(&T, usize) -> E + 'static,
) -> TreeView<K>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    E: IntoElement,
{
    let roots = hot::wrap(roots);
    let children = Rc::new(hot::wrap1_ref(children));
    let key = Rc::new(hot::wrap1_ref(key));

    let expanded = signal(HashSet::new());
    let selected = signal(None::<K>);
    let focus = Rc::new(RowFocus::new());
    let activation = Rc::new(Activation::new());

    let flat = {
        let expanded = expanded.clone();
        ViewMemo::new(move || {
            let roots = roots();
            // The set is copied out of the signal before the walk, so the
            // application's closures never run inside the signal's borrow.
            let open = expanded.get();
            Flat(Rc::from(flatten(
                &roots,
                children.as_ref(),
                key.as_ref(),
                &open,
            )))
        })
    };

    let row = Rc::new(RefCell::new(hot::wrap2_ref_mut(row)));
    let rows_view = Rc::clone(&flat);
    let rows_expanded = expanded.clone();
    let rows_selected = selected.clone();
    let rows_focus = Rc::clone(&focus);
    let rows_activation = Rc::clone(&activation);
    let rows = move |visible: &Visible<T, K>| {
        let item_key = visible.key.clone();
        let content = {
            let mut row = row.borrow_mut();
            row(&visible.node, visible.depth)
        };

        let picked = rows_selected.clone();
        let pick_key = item_key.clone();
        let open = rows_expanded.clone();
        let open_key = item_key.clone();
        let take_focus = Rc::clone(&rows_focus);
        let take_key = item_key.clone();
        let wants_focus = Rc::clone(&rows_focus);
        let wants_key = item_key.clone();
        let move_focus = Rc::clone(&rows_focus);
        let press_key = item_key.clone();
        let press_selected = rows_selected.clone();
        let (down, press) = (Rc::clone(&rows_activation), Rc::clone(&rows_activation));
        let down_key = item_key.clone();
        let enter = Rc::clone(&rows_activation);
        let (move_key, move_selected) = (item_key.clone(), rows_selected.clone());
        let key_selected = rows_selected.clone();
        let (reader_expanded, reader_key) = (rows_expanded.clone(), item_key.clone());
        let arrow_key = item_key.clone();
        let arrow_expanded = rows_expanded.clone();
        let arrow_focus = Rc::clone(&rows_focus);
        let arrow_flat = Rc::clone(&rows_view);

        panel()
            .style_name("tree-item")
            .role(Role::TreeItem)
            .accessible_level(visible.depth + 1)
            .accessible_position(visible.sibling_index)
            .accessible_set_size(visible.siblings)
            .accessible_expanded(move || open.with(|set| set.contains(&open_key)))
            .accessible_selected(move || picked.with(|pick| pick.as_ref() == Some(&pick_key)))
            .focusable()
            .focus_on_request(
                move || wants_focus.wants(&wants_key),
                move || take_focus.claim(&take_key),
            )
            .on_focus_within(move |_| move_focus.cancel())
            .on_arrow_focus(move || move_selected.set(Some(move_key.clone())))
            .on_button_down(move |event| {
                down.press(&down_key, &event);
                Handled::No
            })
            .on_press(move || {
                press_selected.set(Some(press_key.clone()));
                press.release(&press_key);
            })
            .on_expand(move |open| {
                reader_expanded.update(|set| {
                    if open {
                        set.insert(reader_key.clone());
                    } else {
                        set.remove(&reader_key);
                    }
                });
            })
            .on_key_with_direction(move |event, direction| {
                if !event.pressed {
                    return Handled::No;
                }
                let item_key = &arrow_key;
                match crate::reading_key(&event.key, direction) {
                    Key::Enter | Key::Space if !event.repeat => {
                        key_selected.set(Some(item_key.clone()));
                        if event.key == Key::Enter {
                            enter.run(item_key);
                        }
                        Handled::Yes
                    }
                    Key::ArrowRight => {
                        let was_open = arrow_expanded.with(|set| set.contains(item_key));
                        if !was_open {
                            arrow_expanded.update(|set| {
                                set.insert(item_key.clone());
                            });
                            return Handled::Yes;
                        }
                        // The memo recomputes on the read, so an open node
                        // reads the children it took on.
                        let child = arrow_flat.with(|flat| {
                            let mut after = false;
                            for row in flat.0.iter() {
                                if after {
                                    return if row.parent.as_ref() == Some(item_key) {
                                        Some(row.key.clone())
                                    } else {
                                        None
                                    };
                                }
                                after |= &row.key == item_key;
                            }
                            None
                        });
                        match child {
                            Some(child) => {
                                key_selected.set(Some(child.clone()));
                                arrow_focus.request(child);
                                Handled::Yes
                            }
                            None => Handled::No,
                        }
                    }
                    Key::ArrowLeft => {
                        let is_open = arrow_expanded.with(|set| set.contains(item_key));
                        if is_open {
                            arrow_expanded.update(|set| {
                                set.remove(item_key);
                            });
                            Handled::Yes
                        } else if let Some(parent) = arrow_flat.with(|flat| {
                            let row = flat.0.iter().find(|row| &row.key == item_key)?;
                            row.parent.clone()
                        }) {
                            key_selected.set(Some(parent.clone()));
                            arrow_focus.request(parent);
                            Handled::Yes
                        } else {
                            Handled::No
                        }
                    }
                    _ => Handled::No,
                }
            })
            .child(content)
    };

    let list_view = Rc::clone(&flat);
    let list = keyed(
        move || list_view.with(|flat| Rc::clone(&flat.0)),
        |visible: &Visible<T, K>| visible.key.clone(),
        estimate,
        rows,
        false,
        None,
        Some(focus.reveal.clone()),
    )
    .grow(1.0);

    let press_focus = Rc::clone(&focus);
    let shown = flat.clone();
    let settle_requests = view_effect(move || {
        shown.with(|flat| focus.retain(|key| flat.0.iter().any(|row| &row.key == key)));
    });

    TreeView {
        expanded: expanded.clone(),
        selected: selected.clone(),
        activation,
        content: panel()
            .style_name("tree")
            .default_stylesheet(crate::default_stylesheet())
            .column()
            .role(Role::Tree)
            .accessible_set_size(move || {
                settle_requests();
                flat.with(|flat| flat.0.len())
            })
            .on_pointer_focus_gesture(move || press_focus.cancel())
            .navigate_with_arrows(Direction::Column)
            .child(list),
    }
}
