//! What a screen reader hears of the app, and what it does in it.
//!
//! The adapter keeps a copy of the accessibility tree and answers Android's
//! questions from it. It gets the tree with the first question, and after that
//! what each call from Java changed. While nobody asks, the app does nothing
//! for a reader.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[cfg(target_os = "android")]
use accesskit_android::PlatformAction;
#[cfg(target_os = "android")]
use accesskit_android::jni::{Env, errors::Result, objects::JObject};
use accesskit_android::{Adapter, QueuedEvents};
use smudge_core::app::App;
use smudge_core::input::{ClipboardAction, InputEvent};
use smudge_core::semantics::Role as Kind;
use smudge_core::tree::WidgetId;
use smudge_platform::backend::DriverHandle;
#[cfg(target_os = "android")]
use smudge_platform::backend::accesskit::ActionHandler;
use smudge_platform::backend::accesskit::{
    Action, ActionData, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeId, TreeUpdate,
};

use self::details::Details;
use super::keyboard::{Keyboard, Source};
use super::{Host, services};
use crate::bridge::HostedSlot;

mod details;

/// Android's number for the action that gives a node the keyboard focus.
#[cfg(target_os = "android")]
const FOCUS: i32 = 1;
/// Android's number for the action of a double tap.
#[cfg(target_os = "android")]
const CLICK: i32 = 16;
/// Android's number for the action that takes the reader to a node.
#[cfg(target_os = "android")]
const READ: i32 = 64;
/// Android's number for the action that takes the reader away from a node.
#[cfg(target_os = "android")]
const LEAVE: i32 = 128;
/// Android's number for the whole view.
#[cfg(target_os = "android")]
const VIEW: i32 = -1;
/// Android's number for the focus of the keyboard.
#[cfg(target_os = "android")]
const KEYS: i32 = 1;
/// How many nodes the way back holds of each popup, and of what is in none.
#[cfg(any(target_os = "android", test))]
const STOPS: usize = 16;

/// What the reader of the app knows and still has to hear.
#[derive(Default)]
pub(crate) struct Reader {
    adapter: Adapter,
    /// Whether a reader asks for the app.
    on: bool,
    /// Whether the adapter waits for the whole tree, because the app had not
    /// drawn yet when the first question came, or because the app refused what
    /// the adapter took as done.
    anew: bool,
    veil: Veil,
    events: Vec<QueuedEvents>,
    /// Android's numbers for the nodes that it asked for.
    numbers: HashMap<NodeId, i32>,
    /// Where the reader went, the latest place last.
    stops: Vec<Stop>,
    /// Whether what held the last of them has closed.
    returns: bool,
    /// The node that Android says the reader is on.
    #[cfg(target_os = "android")]
    reads: Option<i32>,
    /// The hosted view that the reader is on.
    hosted: Option<i32>,
    /// What there is to read before and after that view, in the order of the
    /// app.
    around: [Vec<WidgetId>; 2],
    /// Whether that view went with the reader on it, which has not come to
    /// another place yet.
    strands: bool,
}

/// Somewhere a reader can be.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(dead_code, reason = "a reader goes somewhere only through Java")
)]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// A node, by Android's number for it.
    Node(i32),
    /// A hosted view, by its number.
    Hosted(i32),
}

/// A place that the reader went to.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(dead_code, reason = "a reader goes somewhere only through Java")
)]
struct Stop {
    place: Place,
    /// The dialog, the menu or the list of choices around it.
    popup: Option<WidgetId>,
}

impl Reader {
    /// Tells the adapter what changed in `app`. A hosted view can hide without a
    /// change that a reader hears of, because what covers it may have no node.
    pub(crate) fn follow(&mut self, app: &mut DriverHandle) {
        if !self.on {
            return;
        }
        let Some(mut update) = app.accessibility(self.anew) else {
            let app = app.app();
            if self
                .hosted
                .is_some_and(|number| !HostedSlot::is_reached(app, number))
            {
                self.look_around(app);
            }
            return;
        };
        self.anew = false;
        if let Some(hidden) = self.veil.cover(app.app(), &mut update) {
            let _ = self.adapter.update_if_active(|| hidden);
        }
        self.events.extend(self.adapter.update_if_active(|| update));
        let app = app.app();
        let closed = |stop: &Stop| {
            let open = |popup| app.is_projected(popup) || app.has_visible_part(popup);
            stop.popup.is_some_and(|popup| !open(popup))
        };
        self.numbers
            .retain(|node, _| app.has_widget(WidgetId::from_u64(node.0)));
        self.returns |= self.stops.last().is_some_and(closed);
        self.stops.retain(|stop| !closed(stop));
        self.look_around(app);
    }

    /// Returns whether there are events to raise.
    pub(crate) fn has_events(&self) -> bool {
        self.returns || self.strands || !self.events.is_empty()
    }

    /// Notes what lies around the hosted view that the reader is on. One behind
    /// a dialog is gone for the reader. So is one that is cut off, also while
    /// Java still draws the row of pixels that its edge shares with what shows.
    fn look_around(&mut self, app: &App) {
        let Some(number) = self.hosted else {
            return;
        };
        let slot = HostedSlot::of(app, number);
        let mut page = page(app);
        match page.iter().position(|id| Some(*id) == slot) {
            Some(at) => {
                let after = page.split_off(at + 1);
                page.pop();
                self.around = [page, after];
            }
            None => {
                self.hosted = None;
                self.strands = true;
            }
        }
    }

    fn take_events(&mut self) -> Vec<QueuedEvents> {
        std::mem::take(&mut self.events)
    }

    /// Notes where the reader is.
    #[cfg(any(target_os = "android", test))]
    fn visit(&mut self, stop: Stop) {
        self.strands = false;
        self.stops.retain(|before| before.place != stop.place);
        let beside = |before: &Stop| before.popup == stop.popup;
        if self.stops.iter().filter(|before| beside(before)).count() == STOPS {
            let oldest = self.stops.iter().position(beside);
            oldest.map(|at| self.stops.remove(at));
        }
        self.stops.push(stop);
    }

    /// Does what the adapter wants from the app, and returns whether the app
    /// did it. A double tap on a text field also shows the keyboard, as a tap
    /// does. The adapter moves a selection before it asks, so it has to hear
    /// where the selection is when the app leaves it there.
    #[cfg(any(target_os = "android", test))]
    fn grant(
        &mut self,
        app: &mut DriverHandle,
        keyboard: &mut Keyboard,
        wish: ActionRequest,
        tapped: bool,
    ) -> bool {
        let target = WidgetId::from_u64(wish.target_node.0);
        let selects = wish.action == Action::SetTextSelection;
        let done = app.accessibility_action(wish);
        self.anew |= selects && !done;
        tapped && keyboard.call_up(app.app(), target) || done
    }

    /// Lends the adapter, and what gives it the tree when it has none.
    fn ask<'a>(&'a mut self, app: &'a mut DriverHandle) -> (&'a mut Adapter, Tree<'a>) {
        self.on = true;
        let tree = Tree {
            app,
            anew: &mut self.anew,
            veil: &mut self.veil,
        };
        (&mut self.adapter, tree)
    }
}

/// Gives the adapter the whole tree.
struct Tree<'a> {
    app: &'a mut DriverHandle,
    anew: &'a mut bool,
    veil: &'a mut Veil,
}

impl ActivationHandler for Tree<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        *self.anew = true;
        self.app.leave_out_hidden();
        let mut update = self.app.accessibility(true)?;
        *self.anew = false;
        *self.veil = Veil::default();
        self.veil.cover(self.app.app(), &mut update);
        Some(update)
    }
}

/// Keeps what the adapter wants from the app until the adapter is done.
#[cfg(target_os = "android")]
#[derive(Default)]
struct Wishes(Vec<ActionRequest>);

#[cfg(target_os = "android")]
impl ActionHandler for Wishes {
    fn do_action(&mut self, request: ActionRequest) {
        self.0.push(request);
    }
}

/// Keeps a text that a field hides from now on out of the events.
#[derive(Default)]
struct Veil {
    /// The fields whose text the adapter knows.
    open: HashSet<NodeId>,
    /// The window, which is always there.
    root: Option<NodeId>,
    /// What had the focus in the last update.
    focus: Option<NodeId>,
}

impl Veil {
    /// Returns an update to apply before `update` when a field hides a text
    /// that the adapter knows, whose events hold that text and must not be
    /// raised. The field counts as busy there, so that `update` still changes
    /// it and says so.
    ///
    /// The adapter drops a field that is hidden or scrolled away, and takes
    /// nothing for it before it is back.
    fn cover(&mut self, app: &App, update: &mut TreeUpdate) -> Option<TreeUpdate> {
        if let Some(tree) = &update.tree {
            self.root = Some(tree.root);
        }
        self.open.retain(|id| {
            let id = WidgetId::from_u64(id.0);
            app.is_projected(id) && app.has_visible_part(id)
        });
        let mut hidden = Vec::new();
        for (id, node) in &mut update.nodes {
            match node.role() {
                Role::PasswordInput => {
                    node.remove_action(Action::SetTextSelection);
                    if self.open.remove(id) {
                        let mut node = node.clone();
                        node.set_busy();
                        hidden.push((*id, node));
                    }
                }
                role => {
                    let field = matches!(role, Role::TextInput | Role::MultilineTextInput);
                    if field || node.text_selection().is_some() {
                        self.open.insert(*id);
                    }
                }
            }
        }
        let before = self.focus.replace(update.focus);
        if hidden.is_empty() {
            return None;
        }
        let new: HashMap<NodeId, &Node> =
            update.nodes.iter().map(|(id, node)| (*id, node)).collect();
        let mut at = 0;
        while let Some((_, node)) = hidden.get(at) {
            let below = node.children().iter();
            let below: Vec<_> = below
                .filter_map(|id| Some((*id, (*new.get(id)?).clone())))
                .collect();
            hidden.extend(below);
            at += 1;
        }
        Some(TreeUpdate {
            nodes: hidden,
            tree: None,
            tree_id: update.tree_id,
            focus: before
                .filter(|focus| *focus == update.focus)
                .or(self.root)?,
        })
    }
}

/// Returns what shows and has something to read, in the order of the app. A
/// hosted view is there with the element that has it.
fn page(app: &App) -> Vec<WidgetId> {
    let mut page = Vec::new();
    let mut stack = app.semantics_roots();
    stack.reverse();
    while let Some(id) = stack.pop() {
        let shows = app.visible_bounds(id).is_some();
        if let Some(has_view) = app.read_widget(id, HostedSlot::has_view) {
            page.extend((shows && has_view).then_some(id));
            continue;
        }
        if !app.has_visible_part(id) {
            continue;
        }
        let Some(node) = app.semantics_node(id) else {
            continue;
        };
        let reads = node.label.is_some() || node.children.is_empty();
        page.extend((shows && reads).then_some(id));
        stack.extend(node.children.iter().rev());
    }
    page
}

/// Returns `page` with what is nearest to a lost place first, where `around`
/// was before and after it. What is new between the two took that place.
#[cfg(any(target_os = "android", test))]
fn nearest(page: &[WidgetId], [before, after]: &[Vec<WidgetId>; 2]) -> Vec<WidgetId> {
    let at = |id: &WidgetId| page.iter().position(|other| other == id);
    let start = before.iter().rev().find_map(at).map_or(0, |at| at + 1);
    let end = after.iter().find_map(at).unwrap_or(page.len()).max(start);
    let (mut before, mut after) = (page[..start].iter().rev(), page[end..].iter());
    let mut near = page[start..end].to_vec();
    while near.len() < page.len() {
        near.extend(after.next());
        near.extend(before.next());
    }
    near
}

/// Returns the dialog, the menu or the list of choices around `node`.
#[cfg(any(target_os = "android", test))]
fn popup(app: &mut DriverHandle, node: NodeId) -> Option<WidgetId> {
    let link = app.accessibility_link(node);
    let app = app.app();
    let mut next = app.semantics_node(link.unwrap_or(WidgetId::from_u64(node.0)));
    while let Some(node) = next {
        if matches!(node.role, Kind::Dialog | Kind::Menu | Kind::ListBox) {
            return Some(node.id);
        }
        next = node.parent.and_then(|parent| app.semantics_node(parent));
    }
    None
}

#[cfg(any(target_os = "android", test))]
impl Reader {
    /// Returns where the reader goes now that what it was in has closed or that
    /// the hosted view it was on went, the best place first. Android has to have
    /// asked for a node to go there. Without any the reader waits for one.
    fn ways(&mut self, app: &App) -> Vec<Place> {
        let mut ways = Vec::new();
        if std::mem::take(&mut self.returns) {
            ways.extend(self.stops.iter().rev().map(|stop| stop.place));
        }
        if self.strands {
            let place = |id: WidgetId| {
                let number = app.read_widget(id, HostedSlot::number);
                let node = || self.numbers.get(&NodeId(id.as_u64())).copied();
                number
                    .map(Place::Hosted)
                    .or_else(|| node().map(Place::Node))
            };
            let near = nearest(&page(app), &self.around);
            ways.extend(near.into_iter().filter_map(place));
        }
        ways
    }
}

/// The methods that need Java, and with it a device.
#[cfg(target_os = "android")]
impl Reader {
    /// Returns the node that Android knows as `id`. The adapter tells it with
    /// the request that an action makes, which goes nowhere here.
    fn node(&mut self, env: &mut Env<'_>, id: i32) -> Option<NodeId> {
        let focus = PlatformAction::from_java(env, FOCUS, &JObject::null()).ok()??;
        let mut wishes = Wishes::default();
        let _ = self.adapter.perform_action(&mut wishes, id, &focus)?;
        wishes.0.pop().map(|wish| wish.target_node)
    }

    /// Has the adapter forget that the reader was on the node `id`, which is
    /// gone. The adapter lets go only of nodes that are there, so the reader
    /// goes to the whole view and leaves it, and nobody hears of that. A node
    /// that comes back would otherwise say that the reader is on it.
    fn forget(&mut self, env: &mut Env<'_>, id: i32) {
        if self.reads != Some(id) {
            return;
        }
        self.reads = None;
        for code in [READ, LEAVE] {
            if let Ok(Some(action)) = PlatformAction::from_java(env, code, &JObject::null()) {
                let _ = self
                    .adapter
                    .perform_action(&mut Wishes::default(), VIEW, &action);
            }
        }
    }

    /// Takes the reader to the first of the places of [`Reader::ways`] that is
    /// there. Returns the number of a hosted view, which Java goes to, or zero.
    fn go_back(&mut self, handle: &mut DriverHandle, env: &mut Env<'_>) -> Result<i32> {
        let app = handle.app();
        let ways = self.ways(app);
        let there = |reader: &mut Reader, env: &mut Env<'_>, place| match place {
            Place::Node(id) => reader.node(env, id).is_some(),
            Place::Hosted(number) => {
                let slot = HostedSlot::of(app, number);
                slot.is_some_and(|slot| app.visible_bounds(slot).is_some())
            }
        };
        let place = ways.into_iter().find(|place| there(self, env, *place));
        let id = match place {
            Some(Place::Hosted(number)) if self.hosted != Some(number) => return Ok(number),
            Some(Place::Node(id)) if self.strands || self.reads != Some(id) => id,
            _ => return Ok(if self.strands { -1 } else { 0 }),
        };
        if let Some(node) = self.node(env, id) {
            let popup = popup(handle, node);
            let place = Place::Node(id);
            self.visit(Stop { place, popup });
        }
        if let Some(read) = PlatformAction::from_java(env, READ, &JObject::null())? {
            self.reads = Some(id);
            self.hosted = None;
            let events = self
                .adapter
                .perform_action(&mut Wishes::default(), id, &read);
            self.events.extend(events);
        }
        Ok(0)
    }
}

/// The methods that need Java, and with it a device.
#[cfg(target_os = "android")]
impl Host {
    /// Returns what Android asks about the node `id` of `view`, or null when
    /// there is no such node.
    ///
    /// # Errors
    ///
    /// Returns the error of a call to Android.
    pub(crate) fn node<'local>(
        &mut self,
        env: &mut Env<'local>,
        view: &JObject<'_>,
        number: i32,
        id: i32,
    ) -> Result<JObject<'local>> {
        let shows = self.shows(number);
        let Some(app) = self.app.as_mut().filter(|_| shows) else {
            return Ok(JObject::null());
        };
        let (adapter, mut tree) = self.reader.ask(app);
        let info = adapter.create_accessibility_node_info(&mut tree, env, view, id)?;
        if id != VIEW
            && let Some(node) = self.reader.node(env, id)
        {
            self.reader.numbers.insert(node, id);
            self.complete(env, &info, node)?;
        }
        Ok(info)
    }

    /// Returns the node that has the focus of this kind like [`Host::node`].
    ///
    /// # Errors
    ///
    /// Returns the error of a call to Android.
    pub(crate) fn focused<'local>(
        &mut self,
        env: &mut Env<'local>,
        view: &JObject<'_>,
        number: i32,
        kind: i32,
    ) -> Result<JObject<'local>> {
        let shows = self.shows(number);
        let Some(app) = self.app.as_mut().filter(|_| shows) else {
            return Ok(JObject::null());
        };
        let (adapter, mut tree) = self.reader.ask(app);
        let info = adapter.find_focus(&mut tree, env, view, kind)?;
        let node = match kind {
            KEYS => self.reader.veil.focus,
            _ => {
                let reads = self.reader.reads;
                reads.and_then(|id| self.reader.node(env, id))
            }
        };
        if let Some(node) = node {
            self.complete(env, &info, node)?;
        }
        Ok(info)
    }

    /// Adds to `info`, which is what the adapter says about `node`, what it
    /// leaves out.
    fn complete(&mut self, env: &mut Env<'_>, info: &JObject<'_>, node: NodeId) -> Result<()> {
        let pastes = self.canvas.services.has_text.get();
        let Some(app) = self.app.as_mut().filter(|_| !info.is_null()) else {
            return Ok(());
        };
        if app.accessibility_link(node).is_some() {
            return details::mark_link(env, info);
        }
        match Details::of(app.app(), WidgetId::from_u64(node.0), pastes) {
            Some(details) => details::add(env, info, &details),
            None => Ok(()),
        }
    }

    /// Has the adapter do something to a node, and returns whether the app did
    /// it. The reader does not go where it is already. Android would take it
    /// away from the node it was on, and that is the same one.
    fn act_as_adapter(
        &mut self,
        id: i32,
        node: NodeId,
        code: i32,
        action: &PlatformAction,
    ) -> bool {
        let there = self.reader.reads == Some(id);
        let Some(app) = self.app.as_mut().filter(|_| code != READ || !there) else {
            return false;
        };
        let mut wishes = Wishes::default();
        let events = self.reader.adapter.perform_action(&mut wishes, id, action);
        let mut done = events.is_some();
        for wish in wishes.0 {
            done = self
                .reader
                .grant(app, &mut self.keyboard, wish, code == CLICK);
        }
        self.reader.events.extend(events.filter(|_| done));
        if code == READ && done {
            let popup = popup(app, node);
            let place = Place::Node(id);
            self.reader.visit(Stop { place, popup });
            self.reader.reads = Some(id);
            self.reader.hosted = None;
        }
        if code == LEAVE && there {
            self.reader.reads = None;
        }
        done
    }

    /// Takes the events that wait, and first takes the reader back from what
    /// has closed. Whoever raises them must have let go of the host, because
    /// Android can ask about a node meanwhile. Also returns the number of the
    /// hosted view that the reader has to go to, zero, or -1 while it waits for
    /// a node to go to.
    ///
    /// # Errors
    ///
    /// Returns the error of a call to Java.
    pub(crate) fn told(&mut self, env: &mut Env<'_>) -> Result<(Vec<QueuedEvents>, i32)> {
        let number = match &mut self.app {
            Some(app) => self.reader.go_back(app, env)?,
            None => 0,
        };
        Ok((self.reader.take_events(), number))
    }

    /// Returns the number of the hosted view that stands in the node `id`, -1
    /// for one that another node has, or zero for a node of the app.
    pub(crate) fn hosted(&mut self, env: &mut Env<'_>, view: i32, id: i32) -> i32 {
        let node = self.reader.node(env, id).filter(|_| self.shows(view));
        node.map_or(0, |node| self.stands_in(node))
    }

    /// Does what the reader asks of the node `id`. `code` is Android's number
    /// for `action`, and `text` is what the reader brings with it.
    pub(crate) fn act(
        &mut self,
        env: &mut Env<'_>,
        view: i32,
        id: i32,
        code: i32,
        action: &PlatformAction,
        text: Option<String>,
    ) -> i32 {
        self.call(|host| {
            if !host.shows(view) {
                return;
            }
            let Some(node) = host.reader.node(env, id) else {
                if code == LEAVE {
                    host.reader.forget(env, id);
                }
                return;
            };
            let own = host.act_beyond(node, code, text);
            let done = own.unwrap_or_else(|| host.act_as_adapter(id, node, code, action));
            host.keyboard.did(done);
            host.follow_changes();
            host.turn();
        })
    }
}

#[cfg(any(target_os = "android", test))]
impl Host {
    /// Returns what `Host::hosted` does for a node of the adapter.
    fn stands_in(&mut self, node: NodeId) -> i32 {
        let id = WidgetId::from_u64(node.0);
        let app = self.app.as_mut().map(DriverHandle::app);
        let number = app.and_then(|app| {
            let number = app.read_widget(id, HostedSlot::number)?;
            let own = HostedSlot::of(app, number) == Some(id);
            Some(if own { number } else { -1 })
        });
        number.unwrap_or(0)
    }

    /// Returns Android's number for the node that a hosted view stands in, once
    /// Android has asked for that node. The adapter tells no number before.
    pub(crate) fn slot(&mut self, view: i32, number: i32) -> Option<i32> {
        let shows = self.shows(view);
        let app = self.app.as_mut().filter(|_| shows)?;
        let slot = HostedSlot::of(app.app(), number)?;
        self.reader.numbers.get(&NodeId(slot.as_u64())).copied()
    }

    /// Notes that the reader went to a hosted view.
    pub(crate) fn visits(&mut self, view: i32, number: i32) {
        let shows = self.shows(view);
        let Some(app) = self.app.as_mut().filter(|_| shows) else {
            return;
        };
        if let Some(slot) = HostedSlot::of(app.app(), number) {
            let popup = popup(app, NodeId(slot.as_u64()));
            let place = Place::Hosted(number);
            self.reader.visit(Stop { place, popup });
            self.reader.hosted = Some(number);
            self.reader.look_around(app.app());
        }
    }

    /// Notes that a hosted view goes, or stops to show, with the reader on it.
    pub(crate) fn leaves(&mut self, view: i32, number: i32) -> i32 {
        self.call(|host| {
            if host.shows(view) && host.reader.hosted == Some(number) {
                host.reader.hosted = None;
                host.reader.strands = true;
            }
        })
    }

    /// Does something to a node that the adapter knows no action for. Returns
    /// whether the app did it, or `None` for an action of the adapter.
    fn act_beyond(&mut self, node: NodeId, code: i32, text: Option<String>) -> Option<bool> {
        let app = self.app.as_mut()?;
        let pastes = self.canvas.services.has_text.get();
        let widget = WidgetId::from_u64(node.0);
        let mut ask = |action, data| {
            let wish = ActionRequest {
                action,
                target_tree: TreeId::ROOT,
                target_node: node,
                data,
            };
            Some(app.accessibility_action(wish))
        };
        let clip = match code {
            details::SET_TEXT => {
                let text = Some(ActionData::Value(text.unwrap_or_default().into()));
                return ask(Action::SetValue, text);
            }
            details::EXPAND => return ask(Action::Expand, None),
            details::COLLAPSE => return ask(Action::Collapse, None),
            details::COPY => ClipboardAction::Copy,
            details::CUT => ClipboardAction::Cut,
            details::PASTE => ClipboardAction::Paste,
            _ => return None,
        };
        let details = Details::of(app.app(), widget, pastes);
        if details.is_none_or(|details| !details.actions.contains(&code)) {
            return Some(false);
        }
        if self.surface.is_none() {
            return Some(false);
        }
        let services = Rc::clone(&self.canvas.services);
        let input = InputEvent::Clipboard(clip);
        services::hand_over(
            &services,
            &mut self.keyboard,
            app,
            Source::Keys,
            true,
            input,
        );
        Some(true)
    }
}

impl Host {
    /// Finds what lies under the finger of a person who explores the screen.
    pub(crate) fn hover(&mut self, view: i32, action: i32, x: f32, y: f32) -> i32 {
        self.call(|host| {
            let shows = host.shows(view);
            if let Some(app) = host.app.as_mut().filter(|_| shows) {
                let (adapter, mut tree) = host.reader.ask(app);
                let events = adapter.on_hover_event(&mut tree, action, x, y);
                host.reader.events.extend(events);
            }
        })
    }

    /// Forgets the reader, which was switched off.
    pub(crate) fn unread(&mut self) {
        self.reader = Reader::default();
    }
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;
