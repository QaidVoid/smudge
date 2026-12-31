//! The bridge between the widget tree's accessibility projection and
//! AccessKit.
//!
//! [`Projection`] turns what an [`App`] reports about its
//! widgets into the [`TreeUpdate`]s an AccessKit adapter sends to
//! the platform's accessibility APIs. The platform layer owns the adapter
//! and the window; this crate owns only the mapping, so it needs no window,
//! no event loop and no thread, and everything it does can be tested in
//! process.
//!
//! Accessibility for web and other wasm targets is not supported in this
//! release: browsers expose their own accessibility trees, and projecting
//! into them needs a different transport.
//!
//! Custom widgets follow the marking contract documented on
//! [`Widget::semantics`] and [`Widget::role`] for incremental updates.
//!
//! [`Widget::semantics`]: smudge_core::widget::Widget::semantics
//! [`Widget::role`]: smudge_core::widget::Widget::role

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use smudge_core::app::App;
use smudge_core::geometry::Rect;
use smudge_core::semantics::{Announcement, ScrollRoom, SemanticsNode};
use smudge_core::semantics::{Checked, Politeness, Role, TextAffinity, TextOffset, TextRun};
use smudge_core::style::Direction;
use smudge_core::tree::WidgetId;

use accesskit::{Live, Node, NodeId, Orientation, Rect as AccessKitRect, Toggled};
use accesskit::{Role as AccessKitRole, TreeId, TreeInfo, TreeUpdate};

/// The node id of the synthesized window root.
///
/// A widget id encodes a slot-map version and index that both fit in 32
/// bits, with the null key alone using all ones for the index, so an id of
/// all ones can never collide with a widget.
const WINDOW_ROOT: NodeId = NodeId(u64::MAX);

/// Returns the node id numbered `serial` among the nodes the projection
/// makes up itself: the announcements and the text runs.
///
/// Its index is all ones, which no widget id has, and its version is
/// `serial`, which stops short of all ones so it never names
/// [`WINDOW_ROOT`].
fn synthetic_id(serial: u32) -> NodeId {
    NodeId((u64::from(serial % u32::MAX) << 32) | u64::from(u32::MAX))
}

/// Builds the AccessKit tree updates for one app.
///
/// Keep one projection per window. Call [`Projection::update`] after a
/// frame settles and hand the result to the adapter. Messages queued for
/// the next frame do not delay that update. Between frames, send pending
/// [semantic changes](App::has_a11y_changes) once the reactive and visual
/// work from input settles. Focus alone can change without a repaint.
/// During continuous motion the native window can send the tree and
/// announcements while it confirms focus separately. See
/// [`Projection::update_with_focus_invalidation`].
pub struct Projection {
    /// The window title, which names the window root.
    title: String,
    /// Whether the window is a dialog, and then whether it is modal.
    dialog: Option<bool>,
    /// The focus named by the last update.
    focus: NodeId,
    /// The app's focus revision at the last successful update.
    focus_revision: u64,
    /// The full-request flag of an interrupted build. Either kind needs a
    /// rebuild because the consumer may be missing nodes cached before the panic.
    retry_full: Option<bool>,
    /// The surface size the window root's bounds were last sent with.
    surface: (f64, f64),
    /// Every node AccessKit holds, as it was last sent: a digest of the
    /// node, so an incremental update leaves out a node that a frame touched
    /// without changing anything it projects, such as a text field whose
    /// caret moved, and its children, so a node AccessKit dropped is
    /// forgotten and sent again when it returns.
    sent: HashMap<NodeId, Sent>,
    /// The roots the window root was last sent with.
    roots: Vec<NodeId>,
    /// The announcement nodes the window root holds after its roots, until
    /// the next announcements replace them.
    announced: Vec<NodeId>,
    /// The ids of the text runs of each node that has any, in order, kept
    /// while the node lives so a reader's place in the text stays put.
    runs: HashMap<NodeId, Vec<NodeId>>,
    /// The source offsets and character lengths last sent for live text runs.
    run_sources: HashMap<NodeId, RunSource>,
    /// The ids of the links of each node that has any, by the link's index,
    /// kept while the node lives.
    links: HashMap<NodeId, Vec<NodeId>>,
    /// The node and the index of the link each link node stands for, which a
    /// press on it runs.
    link_targets: HashMap<NodeId, (WidgetId, usize)>,
    /// The serial of the next node the projection makes up.
    serial: u32,
    /// Whether nodes that do not show are left out.
    only_visible: bool,
}

/// What a field that hides its text has in the place of its lines.
const EMPTY_LINE: TextRun = TextRun {
    start: 0,
    text: String::new(),
    character_lengths: Vec::new(),
    word_starts: Vec::new(),
    character_positions: Vec::new(),
    character_widths: Vec::new(),
    bounds: Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 0.0,
        y1: 0.0,
    },
    right_to_left: false,
    continues_line: false,
};

struct RunSource {
    owner: WidgetId,
    start: usize,
    lengths: Vec<u8>,
}

/// What the projection last sent for one node.
struct Sent {
    /// The digest of the node.
    digest: u64,
    /// The digest of its text runs.
    runs: u64,
    /// The node's children.
    children: Vec<NodeId>,
}

impl Projection {
    /// Names the window root `title` from the next update on, which must be
    /// a full one for the name to reach assistive technology.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// Presents the window root as a dialog, which with `modal` has to be
    /// answered before the window that opened it. Call it before the first
    /// update.
    pub fn set_dialog(&mut self, modal: bool) {
        self.dialog = Some(modal);
    }

    /// Leaves out what the views around it cut off, and cuts the bounds of
    /// what shows in part. Call it before the first update.
    ///
    /// A reader on Android takes everything in the tree for something on the
    /// screen, and scrolls a view to get to the rest. Desktop readers do not
    /// use this: they read a whole page from its tree, and a node that does
    /// not show has to be there for them to go to it.
    ///
    /// The focused node always stays, because an update names it, and has no
    /// bounds while it does not show. A node around something that stays is
    /// then a bare container.
    ///
    /// A field that hides its text then gives not even its bullets, because
    /// they tell how long the text is. It is a password with one empty line,
    /// whatever it holds.
    pub fn leave_out_hidden(&mut self) {
        self.only_visible = true;
    }

    /// Creates a projection for a window with `title`.
    pub fn new(title: impl Into<String>) -> Projection {
        Projection {
            title: title.into(),
            dialog: None,
            focus: WINDOW_ROOT,
            focus_revision: 0,
            retry_full: None,
            surface: (0.0, 0.0),
            sent: HashMap::new(),
            roots: Vec::new(),
            announced: Vec::new(),
            runs: HashMap::new(),
            run_sources: HashMap::new(),
            links: HashMap::new(),
            link_targets: HashMap::new(),
            serial: 0,
            only_visible: false,
        }
    }

    /// Builds the update that brings AccessKit up to date with `app`.
    ///
    /// `full` rebuilds every node from scratch, which the first update after
    /// an activation and the first update after a scale change need. The
    /// surface size is in physical pixels and `scale` is the mapping from the
    /// logical pixels the app reports its bounds in, so the projected bounds
    /// land where the widgets are drawn.
    ///
    /// The announcements the app queued become at most two nodes under the
    /// window root, one per politeness, each named by its messages joined
    /// by line feeds in posting order across announcers and live with its
    /// politeness, which a screen reader can speak as the node arrives. A
    /// screen reader reports the nodes one update adds in no set order, so
    /// one node per politeness keeps the messages in order. The nodes stay
    /// until the next announcements replace them, so a reader that asks for
    /// a node's name after the event still finds it. Retrying an interrupted
    /// incremental update keeps those nodes. A full request stays pending
    /// across retries and clears the previous nodes on success.
    ///
    /// The update always carries the current focus, even when nothing else
    /// changed, and it always names a node AccessKit knows, because a tree
    /// update must name a focused node. An incremental update leaves out a
    /// changed node whose projection is the same as the one last sent, so a
    /// large text value is sent again only when the text changed.
    ///
    /// # Panics
    ///
    /// Widget query panics propagate. Pending changes and announcements remain
    /// in the app. Retry the update to rebuild the consumer tree and resolve
    /// the current focus before handling further accessibility actions.
    pub fn update(
        &mut self,
        app: &mut App,
        surface_width: f64,
        surface_height: f64,
        scale: f32,
        full: bool,
    ) -> TreeUpdate {
        self.update_with_focus_invalidation(app, surface_width, surface_height, scale, full)
            .0
    }

    /// Builds the same update as [`Projection::update`] and reports whether
    /// the app marked the focused widget for projection or reset the tree.
    ///
    /// When focus is on a link, its containing widget is the one checked.
    /// A repaint can trigger a binding without changing the widget's
    /// accessible description. The flag includes these invalidations even
    /// when the incremental update omits the widget. A backend can use the
    /// flag to defer reporting a new focus while paint wakes bindings.
    ///
    /// # Panics
    ///
    /// Widget queries can panic. Retry as described by [`Self::update`].
    pub fn update_with_focus_invalidation(
        &mut self,
        app: &mut App,
        surface_width: f64,
        surface_height: f64,
        scale: f32,
        full: bool,
    ) -> (TreeUpdate, bool) {
        let revision = app.focus_revision();
        let recovering = self.retry_full.is_some();
        let full = full || self.retry_full == Some(true);
        let rebuild = full || recovering;
        self.retry_full = Some(full);
        let surface = (surface_width, surface_height);
        let ((mut update, invalidated), announcements) =
            app.with_a11y_projection(|app, changes| {
                let invalidated = changes.reset
                    || app
                        .focused()
                        .is_some_and(|id| changes.changed.contains(&id));
                let full_tree = (rebuild || changes.reset).then(|| app.semantics_nodes());
                let update = self.build_update(
                    app,
                    surface,
                    scale,
                    full_tree.as_deref(),
                    changes,
                    rebuild || invalidated || self.focus_revision != revision,
                );
                ((update, invalidated || recovering), full_tree)
            });
        if full {
            self.announced.clear();
        }
        self.append_announcements(&mut update, announcements, surface);
        self.focus_revision = revision;
        self.retry_full = None;
        (update, invalidated)
    }

    fn build_update(
        &mut self,
        app: &App,
        surface: (f64, f64),
        scale: f32,
        full_tree: Option<&[SemanticsNode]>,
        changes: smudge_core::semantics::A11yChanges,
        refresh_focus: bool,
    ) -> TreeUpdate {
        let mut update = if let Some(projected) = full_tree {
            self.build_full(app, surface, scale, projected)
        } else {
            let mut nodes: Vec<(NodeId, Node)> = Vec::new();
            let mut queue = Queue::new(changes.changed, self.only_visible);
            let mut roots_changed = changes.roots_changed;
            while let Some(id) = queue.next() {
                let held = self.sent.contains_key(&NodeId(id.as_u64()));
                let shows = !self.only_visible || app.has_visible_part(id);
                if !held && !shows {
                    continue;
                }
                let Some(mut node) = app.semantics_node(id) else {
                    continue;
                };
                if self.only_visible && held != shows {
                    match node.parent {
                        Some(parent) => queue.add(parent),
                        None => roots_changed = true,
                    }
                }
                if !shows {
                    continue;
                }
                let view = self.cut(app, &mut node);
                let id = NodeId(node.id.as_u64());
                if self.only_visible {
                    let unsent =
                        |child: &&WidgetId| !self.sent.contains_key(&NodeId(child.as_u64()));
                    node.children
                        .iter()
                        .filter(unsent)
                        .for_each(|child| queue.add(*child));
                }
                let focus_stops = app.focus_stops(node.id);
                let geometry = link_geometry(app, &node, focus_stops);
                let entry = self.entry(app, node.id, node.role);
                let digest = digest(&node, scale, focus_stops, &geometry, entry, view);
                let runs = runs_digest(&node, scale);
                let same = |sent: &Sent| (sent.digest, sent.runs);
                let before = self.sent.get(&id).map(same);
                if before == Some((digest, runs)) {
                    continue;
                }
                let children = node_ids(&node.children);
                let previous = self.sent.insert(
                    id,
                    Sent {
                        digest,
                        runs,
                        children: children.clone(),
                    },
                );
                if let Some(previous) = previous {
                    self.forget_dropped(app, &previous.children, &children);
                }
                let send_runs = before.is_none_or(|(_, sent)| sent != runs);
                self.push_node(
                    (&node, view),
                    scale,
                    entry,
                    &geometry,
                    send_runs,
                    &mut nodes,
                );
            }
            let mut send_window = surface != self.surface;
            if roots_changed {
                let mut roots = app.semantics_roots();
                roots.retain(|id| self.holds(app, *id));
                let roots = node_ids(&roots);
                if roots != self.roots {
                    let previous = std::mem::take(&mut self.roots);
                    self.forget_dropped(app, &previous, &roots);
                    self.roots = roots;
                    send_window = true;
                }
            }
            if send_window {
                nodes.push((WINDOW_ROOT, self.window_node(self.roots.clone(), surface)));
            }
            TreeUpdate {
                nodes,
                tree: None,
                tree_id: TreeId::ROOT,
                focus: WINDOW_ROOT,
            }
        };
        self.surface = surface;
        if app
            .focused()
            .is_none_or(|id| !self.sent.contains_key(&NodeId(id.as_u64())))
        {
            self.focus = WINDOW_ROOT;
        } else if refresh_focus {
            self.focus = self.current_focus(app);
        }
        update.focus = self.focus;
        update
    }

    fn append_announcements(
        &mut self,
        update: &mut TreeUpdate,
        mut announcements: Vec<Announcement>,
        surface: (f64, f64),
    ) {
        let window_sent = update.nodes.iter().any(|(id, _)| *id == WINDOW_ROOT);
        let mut fresh = false;
        for politeness in [Politeness::Assertive, Politeness::Polite] {
            let mut messages = announcements
                .iter_mut()
                .filter(|announcement| announcement.politeness == politeness)
                .map(|announcement| &mut announcement.message);
            let Some(first) = messages.next() else {
                continue;
            };
            if !fresh {
                self.announced.clear();
                fresh = true;
            }
            let mut label = std::mem::take(first);
            for message in messages {
                label.push('\n');
                label.push_str(message);
            }
            let id = self.next_synthetic();
            let mut node = Node::new(AccessKitRole::Status);
            node.set_label(label);
            node.set_live(match politeness {
                Politeness::Polite => Live::Polite,
                Politeness::Assertive => Live::Assertive,
            });
            self.announced.push(id);
            update.nodes.push((id, node));
        }
        if fresh || (window_sent && !self.announced.is_empty()) {
            let mut children = self.roots.clone();
            children.extend_from_slice(&self.announced);
            update.nodes.retain(|(id, _)| *id != WINDOW_ROOT);
            update
                .nodes
                .push((WINDOW_ROOT, self.window_node(children, surface)));
        }
    }

    /// Resolves a focused stop only after its synthetic link was emitted.
    /// If it has no run, or the owner is not projected, use the window root.
    fn current_focus(&self, app: &App) -> NodeId {
        if let Some((owner, stop)) = app.focused_stop() {
            return self
                .links
                .get(&NodeId(owner.as_u64()))
                .and_then(|links| links.get(stop))
                .copied()
                .filter(|id| self.link_targets.contains_key(id))
                .unwrap_or(WINDOW_ROOT);
        }
        app.focused().map_or(WINDOW_ROOT, |id| NodeId(id.as_u64()))
    }

    /// Builds an update that carries the window root and every projected
    /// node.
    fn build_full(
        &mut self,
        app: &App,
        surface: (f64, f64),
        scale: f32,
        projected: &[SemanticsNode],
    ) -> TreeUpdate {
        let cut: Vec<(SemanticsNode, View)>;
        let projected: Vec<(&SemanticsNode, View)> = if self.only_visible {
            cut = projected
                .iter()
                .filter(|node| self.holds(app, node.id))
                .map(|node| {
                    let mut node = node.clone();
                    let view = self.cut(app, &mut node);
                    (node, view)
                })
                .collect();
            cut.iter().map(|(node, view)| (node, *view)).collect()
        } else {
            projected.iter().map(|node| (node, View::Whole)).collect()
        };
        let roots: Vec<WidgetId> = projected
            .iter()
            .map(|(node, _)| node)
            .filter(|node| node.parent.is_none())
            .map(|node| node.id)
            .collect();
        let mut nodes = Vec::with_capacity(projected.len() + 1);
        let roots = node_ids(&roots);
        self.roots = roots.clone();
        nodes.push((WINDOW_ROOT, self.window_node(roots, surface)));
        self.sent.clear();
        let live: HashSet<NodeId> = projected
            .iter()
            .map(|(node, _)| NodeId(node.id.as_u64()))
            .collect();
        self.runs.retain(|id, _| live.contains(id));
        self.run_sources.clear();
        self.links.retain(|id, _| live.contains(id));
        let links = &self.links;
        self.link_targets.retain(|link, (owner, _)| {
            links
                .get(&NodeId(owner.as_u64()))
                .is_some_and(|ids| ids.contains(link))
        });
        for (node, view) in projected {
            let id = NodeId(node.id.as_u64());
            let focus_stops = app.focus_stops(node.id);
            let geometry = link_geometry(app, node, focus_stops);
            let entry = self.entry(app, node.id, node.role);
            let sent = Sent {
                digest: digest(node, scale, focus_stops, &geometry, entry, view),
                runs: runs_digest(node, scale),
                children: node_ids(&node.children),
            };
            self.sent.insert(id, sent);
            self.push_node((node, view), scale, entry, &geometry, true, &mut nodes);
        }
        let mut tree = TreeInfo::new(WINDOW_ROOT);
        tree.toolkit_name = Some("smudge".to_owned());
        TreeUpdate {
            nodes,
            tree: Some(tree),
            tree_id: TreeId::ROOT,
            focus: WINDOW_ROOT,
        }
    }

    /// Returns whether the last update left `id` in the tree, for a widget or
    /// for a link.
    pub fn contains(&self, id: NodeId) -> bool {
        self.sent.contains_key(&id) || self.link_targets.contains_key(&id)
    }

    /// Returns what the keyboard does at the node `id`.
    fn entry(&self, app: &App, id: WidgetId, role: Role) -> Entry {
        let active = app.active_descendant();
        let axis = app.arrow_axis(id).filter(|_| role == Role::TabList);
        Entry {
            editable: app.text_editable(id),
            active: active
                .filter(|&node| app.focused() == Some(id) && node != id && self.holds(app, node)),
            orientation: axis.map(|axis| match axis {
                Direction::Row => Orientation::Horizontal,
                Direction::Column => Orientation::Vertical,
            }),
        }
    }

    /// Returns whether the tree holds the projected node `id`.
    fn holds(&self, app: &App, id: WidgetId) -> bool {
        app.is_projected(id) && (!self.only_visible || app.has_visible_part(id))
    }

    /// Cuts `node` and its children to what shows, when the projection leaves
    /// the rest out.
    fn cut(&self, app: &App, node: &mut SemanticsNode) -> View {
        if !self.only_visible {
            return View::Whole;
        }
        node.children.retain(|child| app.has_visible_part(*child));
        if node.masked {
            node.value = None;
            node.text_selection = None;
            node.links.clear();
            node.text_runs = vec![EMPTY_LINE];
        }
        let stop = app.focused_stop().filter(|(owner, _)| *owner == node.id);
        let stop = stop.map(|(_, stop)| stop);
        match app.visible_bounds(node.id) {
            Some(bounds) => {
                node.bounds = bounds;
                View::Cut(stop)
            }
            None if app.focused() == Some(node.id) => {
                node.bounds = Rect::default();
                View::Cut(stop)
            }
            None => {
                node.bounds = Rect::default();
                node.text_runs.clear();
                node.links.clear();
                View::Bare
            }
        }
    }

    /// Forgets every node of `previous` that `current` no longer holds,
    /// with the nodes below it, since AccessKit drops a node no parent
    /// holds and it has to be sent whole when it returns.
    fn forget_dropped(&mut self, app: &App, previous: &[NodeId], current: &[NodeId]) {
        if previous == current {
            return;
        }
        let current: HashSet<NodeId> = current.iter().copied().collect();
        let mut stack: Vec<NodeId> = previous
            .iter()
            .filter(|id| !current.contains(id))
            .copied()
            .collect();
        while let Some(id) = stack.pop() {
            if self.holds(app, WidgetId::from_u64(id.0)) {
                continue;
            }
            for run in self.runs.remove(&id).unwrap_or_default() {
                self.run_sources.remove(&run);
            }
            for link in self.links.remove(&id).unwrap_or_default() {
                self.link_targets.remove(&link);
            }
            if let Some(sent) = self.sent.remove(&id) {
                stack.extend(sent.children);
            }
        }
    }

    /// Returns the node and the index of the link the link node `id` stands
    /// for, which [`App::press_link`] runs when a screen reader presses it,
    /// or `None` when `id` names no link.
    pub fn link_target(&self, id: NodeId) -> Option<(WidgetId, usize)> {
        self.link_targets.get(&id).copied()
    }

    /// Converts a position in a live AccessKit run to its widget and byte
    /// offset. The end of a run belongs to its upstream side; its interior
    /// and start are downstream. Unknown ids and invalid indices return
    /// `None`.
    pub fn text_offset(&self, position: accesskit::TextPosition) -> Option<(WidgetId, TextOffset)> {
        let run = self.run_sources.get(&position.node)?;
        let before = run.lengths.get(..position.character_index)?;
        let byte = before.iter().try_fold(run.start, |byte, &length| {
            byte.checked_add(usize::from(length))
        })?;
        let affinity = if position.character_index == run.lengths.len() {
            TextAffinity::Upstream
        } else {
            TextAffinity::Downstream
        };
        Some((run.owner, TextOffset { byte, affinity }))
    }

    /// Returns the next id of a node the projection makes up.
    fn next_synthetic(&mut self) -> NodeId {
        let id = synthetic_id(self.serial);
        self.serial = self.serial.wrapping_add(1);
        id
    }

    /// Appends the AccessKit node `node` projects to `nodes`, followed by a
    /// node for each of its text runs, which it holds ahead of its children,
    /// when `send_runs` says the runs changed since they were last sent.
    fn push_node(
        &mut self,
        (node, view): (&SemanticsNode, View),
        scale: f32,
        entry: Entry,
        geometry: &[Option<Rect>],
        send_runs: bool,
        nodes: &mut Vec<(NodeId, Node)>,
    ) {
        let id = NodeId(node.id.as_u64());
        let runs: Vec<_> = node
            .text_runs
            .iter()
            .filter_map(|run| run_end(run).map(|end| (run, end)))
            .collect();
        let mut ids = self.runs.remove(&id).unwrap_or_default();
        for run in ids.iter().skip(runs.len()) {
            self.run_sources.remove(run);
        }
        ids.truncate(runs.len());
        while ids.len() < runs.len() {
            let run = self.next_synthetic();
            ids.push(run);
        }
        let mut link_ids = self.links.remove(&id).unwrap_or_default();
        for gone in link_ids.iter().skip(node.links.len()) {
            self.link_targets.remove(gone);
        }
        link_ids.truncate(node.links.len());
        while link_ids.len() < node.links.len() {
            let link = self.next_synthetic();
            link_ids.push(link);
        }
        // A link holds the runs that overlap its range, which a run meets
        // whole unless the link ends inside a cluster, and takes their place
        // among the node's children.
        let mut members: Vec<Vec<usize>> = vec![Vec::new(); node.links.len()];
        let owners: Vec<_> = runs
            .iter()
            .enumerate()
            .map(|(index, (run, end))| {
                let link = run_link(node, run.start, *end);
                if let Some(link) = link {
                    members[link].push(index);
                }
                link
            })
            .collect();
        let without_runs = geometry.iter().enumerate().filter_map(|(index, rect)| {
            (rect.is_some() && members[index].is_empty()).then_some(index)
        });
        let mut children = Vec::with_capacity(ids.len() + node.children.len());
        let mut boxes = without_runs.peekable();
        for (index, (((run, _), run_id), link)) in runs.iter().zip(&ids).zip(owners).enumerate() {
            while let Some(&link) = boxes.peek() {
                if node.links[link].start > run.start {
                    break;
                }
                children.push(link_ids[link]);
                boxes.next();
            }
            match link {
                Some(link) => {
                    if members[link].first() == Some(&index) {
                        children.push(link_ids[link]);
                    }
                }
                None => children.push(*run_id),
            }
        }
        children.extend(boxes.map(|link| link_ids[link]));
        children.extend(node_ids(&node.children));
        let mut out = match view {
            View::Bare => Node::new(AccessKitRole::GenericContainer),
            _ => build_node(node, scale, entry),
        };
        if view == View::Bare && !node.children.is_empty() {
            out.set_children(node_ids(&node.children));
        }
        if view != View::Whole && node.bounds.is_empty() {
            out.clear_bounds();
        }
        if let Some(selection) = node.text_selection
            && !ids.is_empty()
        {
            out.set_text_selection(accesskit::TextSelection {
                anchor: text_position(&runs, &ids, selection.anchor),
                focus: text_position(&runs, &ids, selection.focus),
            });
        }
        if !ids.is_empty() || geometry.iter().any(Option::is_some) {
            out.set_children(children);
        }
        nodes.push((id, out));
        for (index, (link, members)) in link_ids.iter().zip(&members).enumerate() {
            let bounds = geometry.get(index).copied().flatten();
            let mut out = if !members.is_empty() {
                build_link(&runs, &ids, members, scale)
            } else if bounds.is_some() {
                let mut out = Node::new(AccessKitRole::Link);
                if let Some(label) = node
                    .value
                    .as_deref()
                    .and_then(|text| text.get(node.links[index].clone()))
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                {
                    out.set_label(label.to_owned());
                }
                out.add_action(accesskit::Action::Click);
                out
            } else {
                self.link_targets.remove(link);
                continue;
            };
            self.link_targets.insert(*link, (node.id, index));
            if let Some(rect) = bounds {
                out.set_bounds(scaled_bounds(rect, scale));
            }
            if node.disabled {
                out.set_disabled();
            } else if index < geometry.len() {
                out.add_action(accesskit::Action::Focus);
            }
            if let View::Cut(stop) = view {
                cut_link(
                    &mut out,
                    scaled_bounds(node.bounds, scale),
                    stop == Some(index),
                );
            }
            nodes.push((*link, out));
        }
        if send_runs {
            for (index, ((run, _), run_id)) in runs.iter().zip(&ids).enumerate() {
                self.run_sources.insert(
                    *run_id,
                    RunSource {
                        owner: node.id,
                        start: run.start,
                        lengths: run.character_lengths.clone(),
                    },
                );
                let mut out = build_run(run, scale);
                if run.continues_line && index > 0 {
                    out.set_previous_on_line(ids[index - 1]);
                }
                if let Some((next, _)) = runs.get(index + 1)
                    && next.continues_line
                {
                    out.set_next_on_line(ids[index + 1]);
                }
                nodes.push((*run_id, out));
            }
        }
        if !ids.is_empty() {
            self.runs.insert(id, ids);
        }
        if !link_ids.is_empty() {
            self.links.insert(id, link_ids);
        }
    }

    /// Builds the window root, which holds `roots` and fills the surface.
    fn window_node(&self, roots: Vec<NodeId>, (width, height): (f64, f64)) -> Node {
        let mut window = Node::new(match self.dialog {
            Some(_) => AccessKitRole::Dialog,
            None => AccessKitRole::Window,
        });
        if self.dialog == Some(true) {
            window.set_modal();
        }
        window.set_label(self.title.clone());
        window.set_bounds(AccessKitRect {
            x0: 0.0,
            y0: 0.0,
            x1: width,
            y1: height,
        });
        window.set_children(roots);
        window
    }
}

/// What the keyboard does at a node.
#[derive(Clone, Copy, Debug, Hash)]
struct Entry {
    /// Whether it types into the node.
    editable: bool,
    /// The node that its other keys act on while this one has the focus.
    active: Option<WidgetId>,
    /// The way a tab list runs, when its arrow keys follow one.
    orientation: Option<Orientation>,
}

/// How much of a node an update tells.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum View {
    /// All of it, whether it shows or not.
    Whole,
    /// What shows of it, and the link with this index because it has the
    /// focus.
    Cut(Option<usize>),
    /// Nothing but its children.
    Bare,
}

/// The widgets an update still has to look at, each of them once.
struct Queue {
    ids: Vec<WidgetId>,
    next: usize,
    /// The widgets in `ids`, when more can come.
    known: HashSet<WidgetId>,
}

impl Queue {
    fn new(ids: Vec<WidgetId>, grows: bool) -> Self {
        let known = if grows {
            ids.iter().copied().collect()
        } else {
            HashSet::new()
        };
        Queue {
            ids,
            next: 0,
            known,
        }
    }

    fn next(&mut self) -> Option<WidgetId> {
        let id = self.ids.get(self.next).copied();
        self.next += 1;
        id
    }

    fn add(&mut self, id: WidgetId) {
        if self.known.insert(id) {
            self.ids.push(id);
        }
    }
}

/// Cuts the bounds of a link to the ones of its widget. A link that does not
/// show is nothing but its text, unless it has the focus.
fn cut_link(link: &mut Node, within: AccessKitRect, focused: bool) {
    let Some(bounds) = link.bounds() else {
        return;
    };
    let shown = bounds.intersect(within);
    if !shown.is_empty() {
        link.set_bounds(shown);
    } else if focused {
        link.clear_bounds();
    } else {
        let mut bare = Node::new(AccessKitRole::GenericContainer);
        bare.set_children(link.children().to_vec());
        *link = bare;
    }
}

/// A nonempty run belongs to its first overlapping logical link, if any.
fn run_link(node: &SemanticsNode, start: usize, end: usize) -> Option<usize> {
    node.links
        .iter()
        .position(|range| !range.is_empty() && start < range.end && range.start < end)
}

/// Indexed link geometry includes inline objects that text runs may omit.
fn link_geometry(app: &App, node: &SemanticsNode, focus_stops: usize) -> Vec<Option<Rect>> {
    (0..focus_stops.min(node.links.len()))
        .map(|index| {
            app.focus_stop_rect(node.id, index)
                .filter(|rect| !rect.is_empty())
        })
        .collect()
}

/// Returns a digest of everything [`build_node`] reads from `node` at
/// `scale`, which tells a node that changed from one that did not.
fn digest(
    node: &SemanticsNode,
    scale: f32,
    focus_stops: usize,
    geometry: &[Option<Rect>],
    entry: Entry,
    view: View,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    (focus_stops, entry, view).hash(&mut hasher);
    for (index, rect) in geometry.iter().enumerate() {
        if let Some(rect) = rect {
            index.hash(&mut hasher);
            for coordinate in [rect.x0, rect.y0, rect.x1, rect.y1] {
                coordinate.to_bits().hash(&mut hasher);
            }
        }
    }
    node.id.as_u64().hash(&mut hasher);
    for child in &node.children {
        child.as_u64().hash(&mut hasher);
    }
    role_of(node).hash(&mut hasher);
    node.label.hash(&mut hasher);
    node.value.hash(&mut hasher);
    node.checked.hash(&mut hasher);
    (node.position, node.set_size, node.level).hash(&mut hasher);
    node.sort_direction.hash(&mut hasher);
    (node.row_index, node.column_index).hash(&mut hasher);
    (node.row_count, node.column_count).hash(&mut hasher);
    node.text_selection.hash(&mut hasher);
    for link in &node.links {
        (link.start, link.end).hash(&mut hasher);
    }
    if let Some(range) = node.range {
        for number in [range.value, range.min, range.max] {
            number.to_bits().hash(&mut hasher);
        }
    }
    let bounds = node.bounds;
    for coordinate in [bounds.x0, bounds.y0, bounds.x1, bounds.y1, scale] {
        coordinate.to_bits().hash(&mut hasher);
    }
    (node.focusable, node.disabled, node.pressable).hash(&mut hasher);
    node.description.hash(&mut hasher);
    (node.selected, node.expanded).hash(&mut hasher);
    node.invalid.hash(&mut hasher);
    node.placeholder.hash(&mut hasher);
    if let Some(room) = node.scroll {
        for side in [room.up, room.down, room.left, room.right] {
            side.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Returns a digest of the text runs of `node` at `scale`, which tells runs
/// that changed from runs that did not, so a move of the caret alone sends
/// the node without its runs.
fn runs_digest(node: &SemanticsNode, scale: f32) -> u64 {
    let mut hasher = DefaultHasher::new();
    scale.to_bits().hash(&mut hasher);
    for run in node.text_runs.iter().filter(|run| run_end(run).is_some()) {
        (run.start, run.right_to_left, run.continues_line).hash(&mut hasher);
        run.text.hash(&mut hasher);
        run.character_lengths.hash(&mut hasher);
        run.word_starts.hash(&mut hasher);
        for number in run
            .character_positions
            .iter()
            .chain(&run.character_widths)
            .chain([
                &run.bounds.x0,
                &run.bounds.y0,
                &run.bounds.x1,
                &run.bounds.y1,
            ])
        {
            number.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Maps one projected node onto an AccessKit node.
///
/// The bounds are scaled to physical pixels and expanded outward, so a node
/// never reports a box smaller than the one it paints into. The node carries
/// its children, because AccessKit replaces a node it already knows with the
/// one an update carries.
fn build_node(node: &SemanticsNode, scale: f32, entry: Entry) -> Node {
    let mut out = Node::new(match role_of(node) {
        AccessKitRole::ComboBox if entry.editable => AccessKitRole::EditableComboBox,
        role => role,
    });
    if let Some(label) = &node.label {
        out.set_label(label.clone());
    }
    if let Some(value) = &node.value {
        out.set_value(value.clone());
    }
    if let Some(checked) = node.checked {
        out.set_toggled(match checked {
            Checked::True => Toggled::True,
            Checked::False => Toggled::False,
            Checked::Mixed => Toggled::Mixed,
        });
    }
    // A range that is not finite or runs backwards is left out, which reads
    // as a control with no known value, such as a busy progress bar.
    if let Some(range) = node.range
        && range.min.is_finite()
        && range.max.is_finite()
        && range.min <= range.max
        && range.value.is_finite()
    {
        out.set_numeric_value(range.value.clamp(range.min, range.max));
        out.set_min_numeric_value(range.min);
        out.set_max_numeric_value(range.max);
    }
    if let Some(position) = node.position {
        out.set_position_in_set(position);
    }
    if let Some(description) = &node.description {
        out.set_description(description.clone());
    }
    if let Some(selected) = node.selected {
        out.set_selected(selected);
    }
    if let Some(expanded) = node.expanded {
        out.set_expanded(expanded);
        if !node.disabled {
            out.add_action(match expanded {
                true => accesskit::Action::Collapse,
                false => accesskit::Action::Expand,
            });
        }
    }
    if let Some(size) = node.set_size {
        out.set_size_of_set(size);
    }
    if let Some(orientation) = entry.orientation {
        out.set_orientation(orientation);
    }
    // AccessKit counts heading levels from zero, and the projection from 1.
    if let Some(level) = node.level {
        out.set_level(level.saturating_sub(1));
    }
    if let Some(index) = node.row_index {
        out.set_row_index(index);
    }
    if let Some(index) = node.column_index {
        out.set_column_index(index);
    }
    if let Some(count) = node.row_count {
        out.set_row_count(count);
    }
    if let Some(count) = node.column_count {
        out.set_column_count(count);
    }
    if let Some(sort) = node.sort_direction {
        out.set_sort_direction(match sort {
            smudge_core::semantics::SortDirection::Ascending => accesskit::SortDirection::Ascending,
            smudge_core::semantics::SortDirection::Descending => {
                accesskit::SortDirection::Descending
            }
            smudge_core::semantics::SortDirection::Other => accesskit::SortDirection::Other,
        });
    }
    if matches!(
        node.role,
        Role::CheckBox | Role::Switch | Role::RadioButton | Role::MenuItemCheckBox
    ) && !node.pressable
    {
        out.set_read_only();
    }
    out.set_bounds(scaled_bounds(node.bounds, scale));
    if !node.children.is_empty() {
        out.set_children(node_ids(&node.children));
    }
    if node.disabled {
        out.set_disabled();
    }
    if node.role == Role::Dialog {
        out.set_modal();
    }
    if node.invalid {
        out.set_invalid(accesskit::Invalid::True);
    }
    if node.pressable {
        out.add_action(accesskit::Action::Click);
    }
    if node.focusable {
        out.add_action(accesskit::Action::Focus);
    }
    if let Some(active) = entry.active {
        out.set_active_descendant(NodeId(active.as_u64()));
    }
    if entry.editable && !node.disabled {
        out.add_action(accesskit::Action::SetTextSelection);
        out.add_action(accesskit::Action::ReplaceSelectedText);
        out.add_action(accesskit::Action::SetValue);
    }
    if node.focusable && !node.disabled && matches!(node.role, Role::Slider | Role::SpinButton) {
        out.add_action(accesskit::Action::Increment);
        out.add_action(accesskit::Action::Decrement);
    }
    if let Some(placeholder) = &node.placeholder {
        out.set_placeholder(placeholder.clone());
    }
    if let Some(room) = node.scroll {
        add_scroll(&mut out, room, scale, node.disabled);
    }
    out
}

/// Reports where a view is scrolled to and offers the ways it can still go.
fn add_scroll(out: &mut Node, room: ScrollRoom, scale: f32, disabled: bool) {
    let scaled = |distance: f32| f64::from(distance) * f64::from(scale);
    if room.left + room.right > 0.0 {
        out.set_scroll_x(scaled(room.left));
        out.set_scroll_x_min(0.0);
        out.set_scroll_x_max(scaled(room.left + room.right));
    }
    if room.up + room.down > 0.0 {
        out.set_scroll_y(scaled(room.up));
        out.set_scroll_y_min(0.0);
        out.set_scroll_y_max(scaled(room.up + room.down));
    }
    if disabled {
        return;
    }
    for (side, action) in [
        (room.up, accesskit::Action::ScrollUp),
        (room.down, accesskit::Action::ScrollDown),
        (room.left, accesskit::Action::ScrollLeft),
        (room.right, accesskit::Action::ScrollRight),
    ] {
        if side > 0.0 {
            out.add_action(action);
        }
    }
}

fn run_end(run: &TextRun) -> Option<usize> {
    let end = run.start.checked_add(run.text.len())?;
    if run.character_lengths.len() > (usize::MAX - run.start) / usize::from(u8::MAX) {
        run.character_lengths
            .iter()
            .try_fold(run.start, |at, length| at.checked_add(usize::from(*length)))?;
    }
    Some(end)
}

/// Returns where `offset` into the text `runs` hold lands: on the character
/// that holds its byte, or past the last character of the last run, which
/// is where a caret after all the text sits, in an empty last run when the
/// text ends in a line break. Upstream affinity at a run boundary chooses
/// the end of the preceding run, except when a hard break starts a new
/// line. `ids` names the runs in the same order and is not empty.
fn text_position(
    runs: &[(&TextRun, usize)],
    ids: &[NodeId],
    offset: TextOffset,
) -> accesskit::TextPosition {
    let byte = offset.byte;
    for (index, ((run, _), id)) in runs.iter().zip(ids).enumerate() {
        let mut at = run.start;
        for (character, length) in run.character_lengths.iter().enumerate() {
            let Some(end) = at.checked_add(usize::from(*length)) else {
                break;
            };
            if (at..end).contains(&byte) {
                if offset.affinity == TextAffinity::Upstream
                    && byte == run.start
                    && let Some(previous) = index.checked_sub(1)
                    && runs[previous].1 == byte
                    && !runs[previous].0.text.ends_with([
                        '\n', '\r', '\u{0b}', '\u{0c}', '\u{85}', '\u{2028}', '\u{2029}',
                    ])
                {
                    return accesskit::TextPosition {
                        node: ids[previous],
                        character_index: runs[previous].0.character_lengths.len(),
                    };
                }
                return accesskit::TextPosition {
                    node: *id,
                    character_index: character,
                };
            }
            at = end;
        }
    }
    let last = runs.len().min(ids.len()) - 1;
    accesskit::TextPosition {
        node: ids[last],
        character_index: runs[last].0.character_lengths.len(),
    }
}

/// Builds the link node that holds the runs of `runs` at `members`, named
/// by their text and pressed with a click. `ids` names the runs.
fn build_link(runs: &[(&TextRun, usize)], ids: &[NodeId], members: &[usize], scale: f32) -> Node {
    let mut out = Node::new(AccessKitRole::Link);
    let text: String = members
        .iter()
        .map(|index| runs[*index].0.text.as_str())
        .collect();
    out.set_label(text.trim_end_matches('\n').to_owned());
    let mut bounds: Option<Rect> = None;
    for index in members {
        let run = runs[*index].0.bounds;
        bounds = Some(bounds.map_or(run, |bounds| bounds.union(run)));
    }
    if let Some(bounds) = bounds {
        out.set_bounds(scaled_bounds(bounds, scale));
    }
    out.set_children(members.iter().map(|index| ids[*index]).collect::<Vec<_>>());
    out.add_action(accesskit::Action::Click);
    out
}

/// Maps one text run onto an AccessKit text run node, its positions and
/// widths scaled to physical pixels as its bounds are.
fn build_run(run: &TextRun, scale: f32) -> Node {
    let mut out = Node::new(AccessKitRole::TextRun);
    out.set_value(run.text.clone());
    out.set_character_lengths(run.character_lengths.clone());
    out.set_word_starts(run.word_starts.clone());
    let bounds = scaled_bounds(run.bounds, scale);
    // The positions count from the scaled bounds, which round outward, so
    // the characters land where the glyphs paint.
    let shift = if run.right_to_left {
        (bounds.x1 - f64::from(run.bounds.x1 * scale)) as f32
    } else {
        (f64::from(run.bounds.x0 * scale) - bounds.x0) as f32
    };
    out.set_character_positions(
        run.character_positions
            .iter()
            .map(|position| position * scale + shift)
            .collect::<Vec<f32>>(),
    );
    out.set_character_widths(
        run.character_widths
            .iter()
            .map(|width| width * scale)
            .collect::<Vec<f32>>(),
    );
    out.set_bounds(bounds);
    out.set_text_direction(if run.right_to_left {
        accesskit::TextDirection::RightToLeft
    } else {
        accesskit::TextDirection::LeftToRight
    });
    out
}

/// Maps widget ids onto the node ids the projection gives them.
fn node_ids(ids: &[WidgetId]) -> Vec<NodeId> {
    ids.iter().map(|id| NodeId(id.as_u64())).collect()
}

/// Returns the role of `node`. One that hides its text is a password to every
/// reader, whatever the app calls it.
fn role_of(node: &SemanticsNode) -> AccessKitRole {
    if node.masked {
        AccessKitRole::PasswordInput
    } else {
        map_role(node.role)
    }
}

/// Maps a projection role onto the AccessKit role with the same meaning.
fn map_role(role: Role) -> AccessKitRole {
    match role {
        Role::Window => AccessKitRole::Window,
        Role::Group => AccessKitRole::Group,
        Role::Button => AccessKitRole::Button,
        Role::Label => AccessKitRole::Label,
        Role::Image => AccessKitRole::Image,
        Role::TextInput => AccessKitRole::TextInput,
        Role::PasswordInput => AccessKitRole::PasswordInput,
        Role::MultilineTextInput => AccessKitRole::MultilineTextInput,
        Role::ScrollView => AccessKitRole::ScrollView,
        Role::List => AccessKitRole::List,
        Role::ListItem => AccessKitRole::ListItem,
        Role::Splitter => AccessKitRole::Splitter,
        Role::CheckBox => AccessKitRole::CheckBox,
        Role::Switch => AccessKitRole::Switch,
        Role::RadioButton => AccessKitRole::RadioButton,
        Role::ProgressBar => AccessKitRole::ProgressIndicator,
        Role::Link => AccessKitRole::Link,
        Role::Heading => AccessKitRole::Heading,
        Role::MenuBar => AccessKitRole::MenuBar,
        Role::Menu => AccessKitRole::Menu,
        Role::MenuItem => AccessKitRole::MenuItem,
        Role::MenuItemCheckBox => AccessKitRole::MenuItemCheckBox,
        Role::ComboBox => AccessKitRole::ComboBox,
        Role::ListBox => AccessKitRole::ListBox,
        Role::ListBoxOption => AccessKitRole::ListBoxOption,
        Role::Tooltip => AccessKitRole::Tooltip,
        Role::Slider => AccessKitRole::Slider,
        Role::SpinButton => AccessKitRole::SpinButton,
        Role::TabList => AccessKitRole::TabList,
        Role::Tab => AccessKitRole::Tab,
        Role::TabPanel => AccessKitRole::TabPanel,
        Role::Dialog => AccessKitRole::Dialog,
        Role::ColorWell => AccessKitRole::ColorWell,
        Role::Tree => AccessKitRole::Tree,
        Role::TreeItem => AccessKitRole::TreeItem,
        Role::Table => AccessKitRole::Table,
        Role::Row => AccessKitRole::Row,
        Role::Cell => AccessKitRole::Cell,
        Role::ColumnHeader => AccessKitRole::ColumnHeader,
        // A role added after this mapping reports as a plain group.
        _ => AccessKitRole::Group,
    }
}

/// Scales logical bounds to physical pixels, expanding outward.
fn scaled_bounds(bounds: Rect, scale: f32) -> AccessKitRect {
    AccessKitRect {
        x0: f64::from((bounds.x0 * scale).floor()),
        y0: f64::from((bounds.y0 * scale).floor()),
        x1: f64::from((bounds.x1 * scale).ceil()),
        y1: f64::from((bounds.y1 * scale).ceil()),
    }
}
