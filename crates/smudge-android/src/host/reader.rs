//! What a screen reader hears of the app, and what it does in it.
//!
//! The adapter keeps a copy of the accessibility tree and answers Android's
//! questions from it. It gets the tree with the first question, and after that
//! what each call from Java changed. While nobody asks, the app does nothing
//! for a reader.

use std::collections::{HashMap, HashSet};

#[cfg(target_os = "android")]
use accesskit_android::PlatformAction;
#[cfg(target_os = "android")]
use accesskit_android::jni::{Env, errors::Result, objects::JObject};
use accesskit_android::{Adapter, QueuedEvents};
use smudge_core::app::App;
use smudge_core::tree::WidgetId;
use smudge_platform::backend::DriverHandle;
#[cfg(target_os = "android")]
use smudge_platform::backend::accesskit::ActionHandler;
use smudge_platform::backend::accesskit::{
    Action, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeUpdate,
};

use super::Host;
use super::keyboard::Keyboard;
#[cfg(target_os = "android")]
use crate::bridge::HostedSlot;

/// Android's number for the action of a double tap.
#[cfg(target_os = "android")]
const CLICK: i32 = 16;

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
}

impl Reader {
    /// Tells the adapter what changed in `app`.
    pub(crate) fn follow(&mut self, app: &mut DriverHandle) {
        if !self.on {
            return;
        }
        let Some(mut update) = app.accessibility(self.anew) else {
            return;
        };
        self.anew = false;
        if let Some(hidden) = self.veil.cover(app.app(), &mut update) {
            let _ = self.adapter.update_if_active(|| hidden);
        }
        self.events.extend(self.adapter.update_if_active(|| update));
    }

    /// Returns whether there are events to raise.
    pub(crate) fn has_events(&self) -> bool {
        !self.events.is_empty()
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
        adapter.create_accessibility_node_info(&mut tree, env, view, id)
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
        adapter.find_focus(&mut tree, env, view, kind)
    }

    /// Returns whether a reader may go to the hosted view with this number. It
    /// must not while a dialog lies above the view.
    pub(crate) fn reaches(&mut self, view: i32, number: i32) -> bool {
        let shows = self.shows(view);
        let app = self.app.as_mut().filter(|_| shows);
        app.is_some_and(|app| {
            app.app()
                .reaches_widget(|slot: &HostedSlot| slot.number() == number)
        })
    }

    /// Does what the reader asks of the node `id`. `code` is Android's number
    /// for `action`.
    pub(crate) fn act(&mut self, view: i32, id: i32, code: i32, action: &PlatformAction) -> i32 {
        self.call(|host| {
            let shows = host.shows(view);
            let Some(app) = host.app.as_mut().filter(|_| shows) else {
                return;
            };
            let mut wishes = Wishes::default();
            let events = host.reader.adapter.perform_action(&mut wishes, id, action);
            let mut done = events.is_some();
            for wish in wishes.0 {
                done = host
                    .reader
                    .grant(app, &mut host.keyboard, wish, code == CLICK);
            }
            host.keyboard.did(done);
            host.reader.events.extend(events.filter(|_| done));
            host.follow_changes();
            host.turn();
        })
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

    /// Takes the events that wait. Whoever raises them must have let go of the
    /// host, because Android can ask about a node meanwhile.
    pub(crate) fn told(&mut self) -> Vec<QueuedEvents> {
        std::mem::take(&mut self.reader.events)
    }

    /// Forgets the reader, which was switched off.
    pub(crate) fn unread(&mut self) {
        self.reader = Reader::default();
    }
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;
