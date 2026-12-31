use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use accesskit_android::Adapter;
use proptest::prelude::*;
use smudge_core::element::{IntoElement, Placement, show};
use smudge_core::geometry::{Color, Point};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role as Kind, TextAffinity, TextOffset, TextSelection};
use smudge_core::style::{Edges, Overflow, px};
use smudge_core::tree::WidgetId;
use smudge_core::widget::panel;
use smudge_platform::WindowOptions;
use smudge_platform::backend::accesskit::{
    Action, ActionData, ActionRequest, ActivationHandler, Node, NodeId, Role, TextPosition,
    TextSelection as Selected, TreeId, TreeUpdate,
};
use smudge_text::{
    Span, SpanStyle, TextInputExt, TextSystem, label, rich_text, text_area, text_input,
};
use smudge_widgets::{dropdown, modal};

use super::details::{self, Details};
use super::{Place, STOPS, Stop, Veil, popup};
use crate::bridge::{HostedSlot, bridge, hosted_view};
use crate::host::keyboard::Call;
use crate::host::{Host, lend, services};
use crate::{run, wire};

/// Android's number for a mouse that enters a view.
const ENTER: i32 = 9;

/// A phone that shows what `build` makes, as Java sees it.
fn phone<E: IntoElement + 'static>(build: impl Fn() -> E + Clone + 'static) -> Host {
    let main = move || {
        let build = build.clone();
        let view = move || {
            TextSystem::bundled_only().install();
            build()
        };
        run::run(WindowOptions::default(), view).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.create(1, 400, 800, 2.0);
    host
}

fn asks(host: &Host, request: i32) -> bool {
    host.canvas.encoder.borrow().ints()[wire::REQUESTS].get() & request != 0
}

/// Shows the app and lets it work until it rests.
fn settle(host: &mut Host) {
    settle_in(host, 1);
}

fn settle_in(host: &mut Host, view: i32) {
    host.started(view);
    for time in 0..10 {
        if !asks(host, wire::FRAME) {
            return;
        }
        host.frame(view, time);
    }
    panic!("the app never rests");
}

/// An app with a label that says what the signal holds.
fn said() -> (Host, RwSignal<String>) {
    let text = RwSignal::new(String::from("before"));
    let shown = text.clone();
    let host = phone(move || {
        let shown = shown.clone();
        label(move || shown.get())
    });
    (host, text)
}

/// An app with a password field that says what the first signal holds, and
/// hides it while the second one is set.
fn secret(text: &str) -> (Host, RwSignal<String>, RwSignal<bool>) {
    let value = RwSignal::new(String::from(text));
    let masked = RwSignal::new(true);
    let (bound, hides) = (value.clone(), masked.clone());
    let mut host = phone(move || {
        let hides = hides.clone();
        let input = text_input(bound.clone())
            .password(move || hides.get())
            .width(px(150.0));
        panel().column().child(input).child(label("Save"))
    });
    settle(&mut host);
    (host, value, masked)
}

/// The tree that a reader gets that comes now, or what changed since.
fn tree(host: &mut Host, anew: bool) -> Option<TreeUpdate> {
    let app = host.app.as_mut().expect("the app has started");
    app.leave_out_hidden();
    app.accessibility(anew)
}

fn field(update: &TreeUpdate, role: Role) -> NodeId {
    let node = update.nodes.iter().find(|(_, node)| node.role() == role);
    node.expect("the tree has the field").0
}

#[test]
fn an_app_that_nobody_reads_makes_no_tree() {
    let (mut host, text) = said();
    settle(&mut host);
    text.set(String::from("after"));
    host.woke();
    settle(&mut host);
    assert!(!asks(&host, wire::TELL));
    let first = tree(&mut host, false).expect("the app has drawn");
    assert!(first.tree.is_some(), "nobody asked before");
}

#[test]
fn a_reader_hears_what_changes_until_it_is_switched_off() {
    let (mut host, text) = said();
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    assert!(asks(&host, wire::TELL));
    host.reader.take_events();
    host.woke();
    assert!(!asks(&host, wire::TELL), "nothing changed");
    text.set(String::from("after"));
    host.woke();
    settle(&mut host);
    assert!(asks(&host, wire::TELL));
    host.unread();
    text.set(String::from("last"));
    host.woke();
    settle(&mut host);
    assert!(!asks(&host, wire::TELL));
}

#[test]
fn a_reader_that_asks_before_the_first_frame_hears_of_the_tree_after_it() {
    let (mut host, _text) = said();
    host.hover(1, ENTER, 10.0, 10.0);
    host.reader.take_events();
    settle(&mut host);
    assert!(asks(&host, wire::TELL));
}

#[test]
fn a_view_that_no_longer_shows_the_app_reads_nothing() {
    let (mut host, _text) = said();
    settle(&mut host);
    host.create(2, 400, 800, 2.0);
    host.hover(1, ENTER, 10.0, 10.0);
    assert!(!asks(&host, wire::TELL));
}

#[test]
fn a_view_that_ends_takes_only_its_own_reader_along() {
    let (mut host, _text) = said();
    settle(&mut host);
    host.create(2, 400, 800, 2.0);
    settle_in(&mut host, 2);
    host.hover(2, ENTER, 10.0, 10.0);
    host.destroyed(1, false);
    assert!(asks(&host, wire::TELL), "the first view is long gone");
    host.destroyed(2, false);
    assert!(
        host.reader.take_events().is_empty(),
        "nobody is left to hear it"
    );
}

#[test]
fn a_question_inside_another_call_gets_no_answer() {
    let (host, _text) = said();
    let host = RefCell::new(Some(host));
    let nested = lend(&host, |_| lend(&host, |_| ()));
    assert_eq!(nested, Some(None));
    assert_eq!(lend(&host, |_| ()), Some(()));
    assert_eq!(lend(&RefCell::new(None), |_| ()), None);
}

#[test]
fn only_a_double_tap_on_a_field_shows_the_keyboard() {
    let value = RwSignal::new(String::new());
    let mut host = phone(move || text_input(value.clone()));
    settle(&mut host);
    let update = tree(&mut host, true).expect("the app has drawn");
    let focus = || ActionRequest {
        action: Action::Focus,
        target_tree: TreeId::ROOT,
        target_node: field(&update, Role::TextInput),
        data: None,
    };
    let mut asked = |tapped| {
        host.call(|host| {
            let app = host.app.as_mut().expect("the app has started");
            assert!(host.reader.grant(app, &mut host.keyboard, focus(), tapped));
        });
        asks(&host, wire::SHOW)
    };
    assert!(!asked(false));
    assert!(asked(true), "it has the focus already");
}

/// Asks for the selection from `anchor` to `focus`, in characters of the first
/// line, and returns whether the app selected it.
fn select(host: &mut Host, anchor: usize, focus: usize) -> bool {
    let update = tree(host, true).expect("the app has drawn");
    let id = field(&update, Role::TextInput);
    let node = update.nodes.iter().find(|(node, _)| *node == id);
    let line = node.expect("the tree has the field").1.children()[0];
    let at = |character_index| TextPosition {
        node: line,
        character_index,
    };
    let wish = ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: Some(ActionData::SetTextSelection(Selected {
            anchor: at(anchor),
            focus: at(focus),
        })),
    };
    let mut done = false;
    host.call(|host| {
        let app = host.app.as_mut().expect("the app has started");
        done = host.reader.grant(app, &mut host.keyboard, wish, false);
    });
    done
}

#[test]
fn a_reader_selects_in_a_word_that_the_keyboard_still_works_on() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut host = phone(move || text_input(bound.clone()).autofocus());
    settle(&mut host);
    host.connect(1);
    let connection = host.canvas.encoder.borrow().ints()[wire::CONNECTION].get();
    let write = |host: &mut Host, what, text: &str| {
        host.edit(Call {
            connection,
            what,
            a: 0,
            b: 0,
            caret: 1,
            text: String::from(text),
        });
        host.woke();
        settle(host);
    };
    write(&mut host, wire::COMPOSE, "word");
    assert!(select(&mut host, 1, 3));
    assert_eq!(value.get(), "word");
    write(&mut host, wire::FINISH_MARK, "");
    write(&mut host, wire::COMMIT, "i");
    assert_eq!(value.get(), "wid", "the selection is the reader's");
}

#[test]
fn a_reader_hears_of_the_selection_that_stays_when_the_app_refuses_another() {
    let mut host = phone(|| {
        let trap = panel().trap_focus().child(panel().focusable().autofocus());
        let value = RwSignal::new(String::from("word"));
        panel().column().child(text_input(value)).child(trap)
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    host.reader.take_events();
    host.woke();
    assert!(!asks(&host, wire::TELL));
    let mut update = tree(&mut host, true).expect("the app has drawn");
    let id = field(&update, Role::TextInput);
    let runs = update.nodes.iter().find(|(node, _)| *node == id);
    let line = runs.expect("the tree has the field").1.children()[0];
    update.nodes.retain(|(node, _)| *node == id);
    update.tree = None;
    let at = |character_index| TextPosition {
        node: line,
        character_index,
    };
    update.nodes[0].1.set_text_selection(Selected {
        anchor: at(1),
        focus: at(3),
    });
    host.reader.adapter.update_if_active(|| update);
    assert!(!select(&mut host, 1, 3));
    assert!(
        asks(&host, wire::TELL),
        "the adapter still has the refused one"
    );
}

/// Gives an adapter what a reader would hear, and keeps what it knows then.
#[derive(Default)]
struct Heard {
    adapter: Adapter,
    veil: Veil,
    nodes: HashMap<NodeId, Node>,
}

/// The whole tree, for an adapter that has none.
struct Whole(TreeUpdate);

impl ActivationHandler for Whole {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(self.0.clone())
    }
}

impl Heard {
    fn follow(&mut self, host: &mut Host) {
        let first = self.nodes.is_empty();
        let Some(mut update) = tree(host, first) else {
            return;
        };
        let app = host.app.as_mut().expect("the app has started").app();
        let hidden = self.veil.cover(app, &mut update);
        if first {
            let mut whole = Whole(update.clone());
            self.adapter.on_hover_event(&mut whole, ENTER, 10.0, 10.0);
        }
        for update in hidden.into_iter().chain([update]) {
            self.nodes.extend(update.nodes.iter().cloned());
            self.adapter.update_if_active(|| update);
        }
    }

    /// Returns the nodes that hang on the window, as the adapter keeps them.
    fn known(&self) -> Vec<&Node> {
        let window = |node: &&Node| node.role() == Role::Window;
        let mut stack: Vec<_> = self.nodes.values().filter(window).collect();
        let mut known = Vec::new();
        while let Some(node) = stack.pop() {
            known.push(node);
            stack.extend(node.children().iter().map(|id| &self.nodes[id]));
        }
        known
    }

    /// Checks that nothing of a hidden text is known, not even its length.
    fn check(&self, masked: bool) {
        for node in self.known() {
            let all = format!("{node:?}");
            assert!(!all.contains('\u{2022}'), "a bullet for each letter: {all}");
            assert!(!masked || !all.contains('q'), "a letter: {all}");
            if node.role() == Role::PasswordInput {
                assert!(masked && node.text_selection().is_none());
                for run in node.children().iter().map(|id| &self.nodes[id]) {
                    assert!(run.character_lengths().is_empty());
                }
            }
        }
    }
}

/// What happens to a password field and to the page it is on.
#[derive(Clone, Copy, Debug)]
enum Step {
    Mask(bool),
    Hide(bool),
    Remove(bool),
    Cover(bool),
    Scroll(bool),
    Type,
    Clear,
    Focus,
}

fn steps() -> impl Strategy<Value = Vec<(Step, bool)>> {
    let step = prop_oneof![
        3 => any::<bool>().prop_map(Step::Mask),
        2 => any::<bool>().prop_map(Step::Hide),
        2 => any::<bool>().prop_map(Step::Remove),
        2 => any::<bool>().prop_map(Step::Cover),
        2 => any::<bool>().prop_map(Step::Scroll),
        2 => Just(Step::Type),
        1 => Just(Step::Clear),
        1 => Just(Step::Focus),
    ];
    prop::collection::vec((step, any::<bool>()), 1..16)
}

/// Runs `steps` over a password field with this role, and checks what a reader
/// knows after each one that it hears.
fn follow_password(role: Option<Kind>, steps: &[(Step, bool)]) {
    let [masked, hidden, removed, covered, scrolled] =
        [true, false, false, false, false].map(RwSignal::new);
    let value = RwSignal::new(String::from("qqq"));
    let mut host = {
        let signals = (masked.clone(), hidden.clone(), removed.clone());
        let (covered, value) = (covered.clone(), value.clone());
        let scrolled = scrolled.clone();
        phone(move || {
            let (masked, hidden, removed) = signals.clone();
            let value = value.clone();
            let field = move || {
                let masked = masked.clone();
                let field = text_input(value.clone()).password(move || masked.get());
                match role {
                    Some(role) => field.role(role),
                    None => field,
                }
            };
            let page = panel()
                .hidden(move || hidden.get())
                .child(show(move || !removed.get(), field));
            let dialog = modal(covered.clone(), || label("Sure?"));
            let scrolled = scrolled.clone();
            let top = move || if scrolled.get() { 200.0 } else { 0.0 };
            let view = panel()
                .column()
                .height(px(100.0))
                .overflow(Overflow::Scroll)
                .scroll_offset(move || Point { x: 0.0, y: top() })
                .child(page.shrink(0.0))
                .child(panel().height(px(800.0)).shrink(0.0));
            panel().column().child(view).child(dialog)
        })
    };
    settle(&mut host);
    let mut heard = Heard::default();
    heard.follow(&mut host);
    heard.check(true);
    for (step, hears) in steps {
        match *step {
            Step::Mask(on) => masked.set(on),
            Step::Hide(on) => hidden.set(on),
            Step::Remove(on) => removed.set(on),
            Step::Cover(on) => covered.set(on),
            Step::Scroll(on) => scrolled.set(on),
            Step::Type => value.update(|text| text.push('q')),
            Step::Clear => value.set(String::new()),
            Step::Focus => {
                let app = host.app.as_mut().expect("the app has started");
                let nodes = app.app().semantics_nodes();
                if let Some(field) = nodes.iter().find(|node| node.masked) {
                    app.accessibility_action(ActionRequest {
                        action: Action::Focus,
                        target_tree: TreeId::ROOT,
                        target_node: NodeId(field.id.as_u64()),
                        data: None,
                    });
                }
            }
        }
        host.woke();
        settle(&mut host);
        if *hears {
            heard.follow(&mut host);
            heard.check(masked.get());
        }
    }
}

#[test]
fn a_shown_password_that_is_masked_while_its_page_is_hidden_comes_back() {
    let steps = [
        Step::Mask(false),
        Step::Hide(true),
        Step::Mask(true),
        Step::Hide(false),
    ];
    follow_password(None, &steps.map(|step| (step, true)));
}

#[test]
fn a_shown_password_that_is_masked_while_it_is_scrolled_away_comes_back() {
    let steps = [
        Step::Mask(false),
        Step::Scroll(true),
        Step::Mask(true),
        Step::Scroll(false),
    ];
    follow_password(None, &steps.map(|step| (step, true)));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn no_order_of_steps_tells_a_reader_a_hidden_password(
        role in prop::sample::select(vec![None, Some(Kind::TextInput), Some(Kind::Group)]),
        steps in steps(),
    ) {
        follow_password(role, &steps);
    }
}

#[test]
fn a_password_field_gives_neither_its_text_nor_its_length() {
    let (mut host, value, masked) = secret("quixotry");
    let mut veil = Veil::default();
    let mut read = |host: &mut Host, anew| {
        let mut update = tree(host, anew).expect("something changed");
        let app = host.app.as_mut().expect("the app has started").app();
        let hidden = veil.cover(app, &mut update);
        (hidden, update)
    };
    let empty = |update: &TreeUpdate| {
        let all = format!("{update:?}");
        assert!(!all.contains("quixotry") && !all.contains('\u{2022}'));
        let id = field(update, Role::PasswordInput);
        let password = update.nodes.iter().find(|(node, _)| *node == id);
        let runs = password.map_or(&[][..], |(_, node)| node.children());
        assert!(!runs.is_empty());
        for (node_id, node) in &update.nodes {
            if *node_id == id || runs.contains(node_id) {
                assert_eq!(node.value().unwrap_or_default(), "");
                assert!(node.character_lengths().is_empty());
                assert!(node.text_selection().is_none());
            }
        }
    };
    let (hidden, first) = read(&mut host, true);
    assert!(hidden.is_none());
    empty(&first);

    value.set(String::from("quixotry twice"));
    host.woke();
    settle(&mut host);
    assert_eq!(tree(&mut host, false), None, "nobody hears of the edit");

    masked.set(false);
    host.woke();
    settle(&mut host);
    let (hidden, shown) = read(&mut host, false);
    assert!(hidden.is_none());
    assert!(format!("{shown:?}").contains("quixotry twice"));

    masked.set(true);
    host.woke();
    settle(&mut host);
    let (hidden, covered) = read(&mut host, false);
    empty(&covered);
    let hidden = hidden.expect("the adapter knew the text");
    empty(&hidden);
    let id = field(&covered, Role::PasswordInput);
    let node = |update: &TreeUpdate| {
        let node = update.nodes.iter().find(|(node, _)| *node == id);
        node.expect("both have the field").1.clone()
    };
    assert_ne!(
        node(&hidden),
        node(&covered),
        "the reader hears of the change"
    );
}

#[test]
fn a_password_field_keeps_the_button_inside_it() {
    let masked = RwSignal::new(true);
    let hides = masked.clone();
    let more = RwSignal::new(false);
    let shows = more.clone();
    let mut host = phone(move || {
        let (hides, shows) = (hides.clone(), shows.clone());
        let named = |name| panel().focusable().role(Kind::Button).child(label(name));
        text_input(RwSignal::new(String::from("quixotry")))
            .password(move || hides.get())
            .child(named("Show"))
            .child(show(move || shows.get(), move || named("Help")))
    });
    settle(&mut host);
    let mut heard = Heard::default();
    heard.follow(&mut host);
    heard.check(true);
    let buttons = |heard: &Heard| {
        let known = heard.known();
        known
            .iter()
            .filter(|node| node.role() == Role::Button)
            .count()
    };
    assert_eq!(buttons(&heard), 1);
    masked.set(false);
    host.woke();
    settle(&mut host);
    heard.follow(&mut host);
    more.set(true);
    masked.set(true);
    host.woke();
    settle(&mut host);
    heard.follow(&mut host);
    heard.check(true);
    assert_eq!(buttons(&heard), 2, "one came as the text was hidden");
}

#[test]
fn a_password_that_grows_past_one_run_changes_nothing() {
    let (mut host, value, _masked) = secret(&"q".repeat(255));
    let first = tree(&mut host, true).expect("the app has drawn");
    let field = first
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::PasswordInput);
    let children = field.expect("the tree has the field").1.children().to_vec();
    host.reader = Default::default();
    host.hover(1, ENTER, 10.0, 10.0);
    host.reader.take_events();
    for length in [256, 600, 3, 0] {
        value.set("q".repeat(length));
        host.woke();
        settle(&mut host);
        assert!(
            !asks(&host, wire::TELL),
            "{length} characters tell something"
        );
    }
    let last = tree(&mut host, true).expect("the app has drawn");
    let field = last
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::PasswordInput);
    assert_eq!(field.expect("it is still there").1.children(), children);
}

#[test]
fn a_reader_hears_that_a_password_shows_or_hides_but_not_that_it_grows() {
    let (mut host, value, masked) = secret("");
    host.hover(1, ENTER, 10.0, 10.0);
    let steps = [
        ("", false, true),
        ("", true, true),
        ("quixotry", true, false),
        ("quixotry", false, true),
        ("quixotry", true, true),
    ];
    for (text, hides, heard) in steps {
        host.reader.take_events();
        value.set(String::from(text));
        masked.set(hides);
        host.woke();
        settle(&mut host);
        assert_eq!(asks(&host, wire::TELL), heard, "{text:?}, hidden: {hides}");
    }
}

/// What Android hears of the first node of this kind.
fn details(host: &mut Host, kind: Kind) -> Option<Details> {
    let id = widget(host, kind)?;
    let app = host.app.as_mut().expect("the app has started").app();
    Details::of(app, id, true)
}

fn widget(host: &mut Host, kind: Kind) -> Option<WidgetId> {
    let app = host.app.as_mut().expect("the app has started").app();
    let nodes = app.semantics_nodes();
    Some(nodes.iter().find(|node| node.role == kind)?.id)
}

#[test]
fn a_field_says_its_hint_and_why_its_value_is_refused() {
    let refused = RwSignal::new(false);
    let refuses = refused.clone();
    let mut host = phone(move || {
        let (refuses, why) = (refuses.clone(), refuses.clone());
        text_input(RwSignal::new(String::new()))
            .placeholder("First and last")
            .accessible_label("Name")
            .invalid(move || refuses.get())
            .accessible_description(move || {
                String::from(if why.get() {
                    "Too short"
                } else {
                    "As in the passport"
                })
            })
    });
    settle(&mut host);
    let sound = details(&mut host, Kind::TextInput).expect("the field has a node");
    assert_eq!(
        sound.hint.as_deref(),
        Some("First and last, As in the passport")
    );
    assert_eq!(sound.error, None);
    refused.set(true);
    host.woke();
    settle(&mut host);
    let wrong = details(&mut host, Kind::TextInput).expect("the field has a node");
    assert_eq!(wrong.hint.as_deref(), Some("First and last"));
    assert_eq!(wrong.error.as_deref(), Some("Too short"));
}

#[test]
fn the_field_with_the_focus_says_how_long_its_text_can_be() {
    for most in [Some(12), None] {
        let mut host = phone(move || {
            let field = text_input(RwSignal::new(String::new()));
            let field = match most {
                Some(most) => field.max_length(most),
                None => field,
            };
            let other = text_area(RwSignal::new(String::new()));
            panel().child(field).child(other)
        });
        settle(&mut host);
        let id = widget(&mut host, Kind::TextInput).expect("the field has a node");
        let app = host.app.as_mut().expect("the app has started").app();
        app.request_focus(id);
        settle(&mut host);
        let details = details(&mut host, Kind::TextInput).expect("the field has a node");
        assert_eq!(details.longest, most.map(|most| most as i32));
        let other =
            self::details(&mut host, Kind::MultilineTextInput).expect("so has the other one");
        assert_eq!(other.longest, None, "the other field has no such limit");
    }
}

#[test]
fn a_tab_has_its_place_in_a_row_and_an_option_in_a_column() {
    let set = |holder, kind| {
        panel().role(holder).accessible_set_size(3_usize).child(
            panel()
                .role(kind)
                .accessible_position(2_usize)
                .accessible_selected(true),
        )
    };
    let mut host = phone(move || {
        let tabs = set(Kind::TabList, Kind::Tab);
        panel()
            .child(tabs)
            .child(set(Kind::ListBox, Kind::ListBoxOption))
    });
    settle(&mut host);
    for (holder, kind, size, place) in [
        (Kind::TabList, Kind::Tab, [1, 3], [0, 2]),
        (Kind::ListBox, Kind::ListBoxOption, [3, 1], [2, 0]),
    ] {
        let holder = details(&mut host, holder).expect("the set has a node");
        let item = details(&mut host, kind).expect("the item has a node");
        assert_eq!((holder.size, item.place), (Some(size), Some(place)));
        assert!(item.selected);
    }
}

#[test]
fn a_tab_has_its_place_in_a_column_where_the_tabs_run_down() {
    use smudge_core::style::Direction;
    let mut host = phone(|| {
        panel().child(
            panel()
                .role(Kind::TabList)
                .navigate_with_arrows(Direction::Column)
                .accessible_set_size(3_usize)
                .child(panel().role(Kind::Tab).accessible_position(2_usize)),
        )
    });
    settle(&mut host);
    let holder = details(&mut host, Kind::TabList).expect("the list has a node");
    let item = details(&mut host, Kind::Tab).expect("the tab has a node");
    assert_eq!((holder.size, item.place), (Some([3, 1]), Some([2, 0])));
}

#[test]
fn a_heading_a_link_and_a_dialog_say_what_they_are() {
    let mut host = phone(|| {
        panel()
            .role(Kind::Dialog)
            .accessible_label("Delete?")
            .child(label("Account").role(Kind::Heading))
            .child(label("Help").role(Kind::Link))
    });
    settle(&mut host);
    let title = details(&mut host, Kind::Dialog).and_then(|dialog| dialog.pane);
    assert_eq!(title.as_deref(), Some("Delete?"));
    assert!(details(&mut host, Kind::Heading).is_some_and(|it| it.heading && !it.link));
    assert!(details(&mut host, Kind::Link).is_some_and(|it| it.link && !it.heading));
}

/// Has the reader do `code` to the field.
fn act(host: &mut Host, field: WidgetId, code: i32, text: Option<&str>) -> Option<bool> {
    let mut done = None;
    host.call(|host| {
        done = host.act_beyond(NodeId(field.as_u64()), code, text.map(String::from));
        host.turn();
    });
    settle(host);
    done
}

/// Selects the first letters of the field and returns whether the reader can
/// copy, cut and paste there.
fn offers(host: &mut Host, field: WidgetId) -> [bool; 3] {
    let focus = ActionRequest {
        action: Action::Focus,
        target_tree: TreeId::ROOT,
        target_node: NodeId(field.as_u64()),
        data: None,
    };
    let app = host.app.as_mut().expect("the app has started");
    app.accessibility_action(focus);
    let at = |byte| TextOffset {
        byte,
        affinity: TextAffinity::Downstream,
    };
    let letters = TextSelection {
        anchor: at(0),
        focus: at(3),
    };
    assert!(app.app().set_text_selection(field, letters));
    let details = Details::of(app.app(), field, true).expect("the field has a node");
    [details::COPY, details::CUT, details::PASTE].map(|code| details.actions.contains(&code))
}

#[test]
fn a_reader_replaces_the_text_of_a_field_and_copies_from_it() {
    let value = RwSignal::new(String::from("before"));
    let bound = value.clone();
    let mut host = phone(move || text_input(bound.clone()));
    settle(&mut host);
    tree(&mut host, true);
    let field = widget(&mut host, Kind::TextInput).expect("the field has a node");
    let new = Some("new words");
    assert_eq!(act(&mut host, field, details::SET_TEXT, new), Some(true));
    assert_eq!(value.get(), "new words");
    let copied = act(&mut host, field, details::COPY, None);
    assert_eq!(copied, Some(false), "the field has no focus");
    assert_eq!(offers(&mut host, field), [true; 3]);
    assert_eq!(act(&mut host, field, details::COPY, None), Some(true));
    assert!(asks(&host, wire::SERVICES), "the clipboard gets the text");
}

#[test]
fn a_reader_copies_no_password() {
    let (mut host, _value, masked) = secret("quixotry");
    tree(&mut host, true);
    let field = widget(&mut host, Kind::PasswordInput).expect("the field has a node");
    for hides in [true, false] {
        masked.set(hides);
        host.woke();
        settle(&mut host);
        assert_eq!(offers(&mut host, field), [false, false, true]);
        assert_eq!(act(&mut host, field, details::COPY, None), Some(false));
        assert_eq!(act(&mut host, field, details::CUT, None), Some(false));
    }
}

/// Takes the reader to the node with this name, and returns its number.
fn read(host: &mut Host, name: &str, id: i32) -> i32 {
    let app = host.app.as_mut().expect("the app has started");
    let nodes = app.app().semantics_nodes();
    let node = nodes
        .iter()
        .find(|node| node.label.as_deref().or(node.value.as_deref()) == Some(name));
    let node = NodeId(node.expect("the node shows").id.as_u64());
    host.reader.visit(Stop {
        place: Place::Node(id),
        popup: popup(app, node),
    });
    id
}

/// Where the reader goes now, the best place first.
fn ways(host: &mut Host) -> Vec<Place> {
    let app = host.app.as_mut().expect("the app has started").app();
    host.reader.ways(app)
}

/// The nodes that the reader can go back to when something has closed, the
/// next one last.
fn back(host: &mut Host) -> Option<Vec<i32>> {
    host.woke();
    settle(host);
    let returns = host.reader.returns;
    let ways = ways(host).into_iter().rev();
    let ways = ways.map(|place| match place {
        Place::Node(id) => id,
        Place::Hosted(number) => panic!("the app has no view {number}"),
    });
    returns.then(|| ways.collect())
}

#[test]
fn a_reader_goes_back_when_what_held_it_closes() {
    let open = RwSignal::new(true);
    let shown = open.clone();
    let mut host = phone(move || {
        let list = || {
            let option = |name| label(name).role(Kind::ListBoxOption);
            panel()
                .role(Kind::ListBox)
                .child(option("Small"))
                .child(option("Large"))
        };
        panel()
            .role(Kind::ComboBox)
            .accessible_label("Size")
            .width(px(100.0))
            .height(px(40.0))
            .overlay(shown.clone(), Placement::Below, list)
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    let size = read(&mut host, "Size", 0);
    for id in 1..=STOPS as i32 {
        read(&mut host, if id % 2 == 0 { "Small" } else { "Large" }, id);
    }
    assert_eq!(back(&mut host), None, "the list is open");
    open.set(false);
    assert_eq!(back(&mut host), Some(vec![size]), "only the box is left");
}

#[test]
fn a_reader_goes_back_to_the_dialog_below_the_one_that_closes() {
    let [first, second] = [true, false].map(RwSignal::new);
    let (outer, inner) = (first.clone(), second.clone());
    let mut host = phone(move || {
        let button = |name| label(name).role(Kind::Button);
        panel()
            .column()
            .child(button("Account"))
            .child(modal(outer.clone(), move || button("Delete")))
            .child(modal(inner.clone(), move || button("Sure")))
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    first.set(false);
    host.woke();
    settle(&mut host);
    let account = read(&mut host, "Account", 1);
    first.set(true);
    assert_eq!(back(&mut host), None);
    let delete = read(&mut host, "Delete", 2);
    second.set(true);
    assert_eq!(back(&mut host), None, "it is covered and not closed");
    read(&mut host, "Sure", 3);
    second.set(false);
    assert_eq!(back(&mut host), Some(vec![account, delete]));
    second.set(true);
    assert_eq!(back(&mut host), None);
    read(&mut host, "Sure", 3);
    first.set(false);
    assert_eq!(back(&mut host), None, "the one above is open");
    second.set(false);
    assert_eq!(back(&mut host), Some(vec![account]));
}

/// Android asks for the node with this name, and gets this number for it.
fn asked(host: &mut Host, name: &str, id: i32) {
    let app = host.app.as_mut().expect("the app has started").app();
    let nodes = app.semantics_nodes();
    let node = nodes
        .iter()
        .find(|node| node.label.as_deref().or(node.value.as_deref()) == Some(name));
    let node = NodeId(node.expect("the node shows").id.as_u64());
    host.reader.numbers.insert(node, id);
}

/// The numbers of the hosted views, in the order of the app.
fn hosted(host: &mut Host) -> Vec<i32> {
    let app = host.app.as_mut().expect("the app has started").app();
    let nodes = app.semantics_nodes();
    let slots = nodes
        .iter()
        .filter_map(|node| app.read_widget(node.id, HostedSlot::number));
    slots.collect()
}

fn map() -> impl IntoElement + 'static {
    hosted_view(&bridge("com.example.Maps").view("city"))
        .width(px(100.0))
        .height(px(40.0))
}

#[test]
fn a_hosted_view_has_a_node_between_what_is_beside_it() {
    let mut host = phone(|| {
        let row = |name| label(name).height(px(20.0));
        panel()
            .column()
            .child(row("first"))
            .child(map())
            .child(row("second"))
    });
    settle(&mut host);
    let update = tree(&mut host, true).expect("the app has drawn");
    let view = field(&update, Role::Group);
    let mut nodes = update.nodes.iter();
    let around = nodes.find_map(|(_, node)| {
        let at = node.children().iter().position(|child| *child == view)?;
        Some((at, node.children().len()))
    });
    assert_eq!(around, Some((1, 3)));
    let number = hosted(&mut host)[0];
    assert_eq!(host.slot(1, number), None, "Android has not asked for it");
    host.reader.numbers.insert(view, 5);
    assert_eq!(host.slot(1, number), Some(5));
    assert_eq!(host.slot(2, number), None, "no such window");
}

#[test]
fn only_the_element_that_shows_a_view_has_it_for_a_reader() {
    let plain = RwSignal::new(false);
    let is_plain = plain.clone();
    let mut host = phone(move || {
        let view = bridge("com.example.Maps").view("city");
        let is_plain = is_plain.clone();
        let place = |view| hosted_view(view).width(px(100.0)).height(px(40.0));
        panel()
            .column()
            .child(place(&view).corner_radius(move || f32::from(u8::from(!is_plain.get())).into()))
            .child(label("between").height(px(20.0)))
            .child(place(&view))
    });
    let slots = |host: &mut Host| {
        host.woke();
        settle(host);
        let app = host.app.as_mut().expect("the app has started").app();
        let nodes = app.semantics_nodes().into_iter();
        let slots = nodes.filter(|node| app.read_widget(node.id, HostedSlot::number).is_some());
        let slots: Vec<_> = slots.map(|node| NodeId(node.id.as_u64())).collect();
        let stands = slots.into_iter().map(|slot| host.stands_in(slot));
        stands.collect::<Vec<_>>()
    };
    let [none, number] = slots(&mut host)[..] else {
        panic!("the view has two elements");
    };
    assert_eq!(none, -1);
    assert!(number > 0);
    plain.set(true);
    assert_eq!(slots(&mut host), [number, -1]);
}

#[test]
fn a_reader_finds_a_place_on_a_page_that_is_all_new() {
    let page = RwSignal::new(0);
    let turned = page.clone();
    let mut host = phone(move || {
        let (hosts, turned) = (turned.clone(), turned.clone());
        panel()
            .column()
            .child(label("title").height(px(20.0)))
            .child(show(move || hosts.get() == 0, map))
            .child(show(
                move || turned.get() == 1,
                || panel().child(label("new")).child(label("newer")),
            ))
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    let gone = hosted(&mut host)[0];
    host.visits(1, gone);
    page.set(1);
    host.woke();
    settle(&mut host);
    assert_eq!(ways(&mut host), [], "Android has asked for nothing yet");
    assert!(asks(&host, wire::TELL));
    asked(&mut host, "title", 1);
    asked(&mut host, "newer", 2);
    assert_eq!(ways(&mut host), [2, 1].map(Place::Node));
    host.reader.visit(Stop {
        place: Place::Node(2),
        popup: None,
    });
    assert_eq!(ways(&mut host), [], "the reader has a place");
    assert!(!host.reader.strands);
}

#[test]
fn a_reader_on_a_view_goes_into_a_dialog_that_opens_over_it() {
    let open = RwSignal::new(false);
    let opens = open.clone();
    let mut host = phone(move || {
        panel()
            .column()
            .child(label("behind").height(px(20.0)))
            .child(map())
            .child(modal(opens.clone(), || label("Sure")))
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    asked(&mut host, "behind", 1);
    let below = hosted(&mut host)[0];
    host.visits(1, below);
    open.set(true);
    host.woke();
    settle(&mut host);
    asked(&mut host, "Sure", 2);
    assert_eq!(ways(&mut host), [Place::Node(2)]);
}

#[test]
fn a_reader_leaves_a_view_that_hides_when_something_covers_it() {
    let shown = RwSignal::new(false);
    let shows = shown.clone();
    let mut host = phone(move || {
        let shows = shows.clone();
        let map = bridge("com.example.Maps").view("city").hide_when_covered();
        let above = panel().absolute().inset(Edges::all(px(0.0)));
        panel()
            .column()
            .child(label("beside").height(px(20.0)))
            .child(
                panel()
                    .child(hosted_view(&map).width(px(100.0)).height(px(40.0)))
                    .child(above.background(Color::BLACK).hidden(move || !shows.get())),
            )
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    asked(&mut host, "beside", 1);
    let covered = hosted(&mut host)[0];
    host.visits(1, covered);
    assert_eq!(ways(&mut host), []);
    shown.set(true);
    host.woke();
    settle(&mut host);
    assert_eq!(ways(&mut host), [Place::Node(1)]);
}

#[test]
fn a_reader_leaves_a_view_that_has_the_keyboard_once_that_is_cut_off() {
    let above = RwSignal::new(px(0.0));
    let height = above.clone();
    let mut host = phone(move || {
        let height = height.clone();
        let list = panel()
            .column()
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .child(panel().shrink(0.0).height(move || height.get()))
            .child(panel().shrink(0.0).child(map()));
        panel().column().child(label("first")).child(list)
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    asked(&mut host, "first", 7);
    let cut = hosted(&mut host)[0];
    host.holds(1, cut);
    host.visits(1, cut);
    above.set(px(80.0));
    host.woke();
    settle(&mut host);
    assert_eq!(ways(&mut host), [Place::Node(7)]);
    let holder = host.canvas.encoder.borrow().ints()[wire::HOLDER].get();
    assert_eq!(holder, cut, "the keyboard stays in it");
}

#[test]
fn the_numbers_of_what_is_gone_go_and_those_of_what_is_hidden_stay() {
    let [shown, hidden] = [true, false].map(RwSignal::new);
    let (shows, hides) = (shown.clone(), hidden.clone());
    let mut host = phone(move || {
        let (shows, hides) = (shows.clone(), hides.clone());
        panel()
            .child(show(move || shows.get(), || label("gone")))
            .child(label("hidden").hidden(move || hides.get()))
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    asked(&mut host, "gone", 1);
    asked(&mut host, "hidden", 2);
    shown.set(false);
    hidden.set(true);
    host.woke();
    settle(&mut host);
    let numbers: Vec<_> = host.reader.numbers.values().copied().collect();
    assert_eq!(numbers, [2]);
}

#[test]
fn a_reader_goes_to_what_is_nearest_when_the_view_it_is_on_goes() {
    let shown = RwSignal::new(true);
    let shows = shown.clone();
    let mut host = phone(move || {
        let row = |name| label(name).height(px(20.0));
        panel()
            .column()
            .child(row("first"))
            .child(row("second"))
            .child(show(
                {
                    let shows = shows.clone();
                    move || shows.get()
                },
                || panel().child(map()),
            ))
            .child(map())
            .child(row("third"))
            .child(row("fourth"))
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    for (id, name) in ["first", "second", "third", "fourth"].iter().enumerate() {
        asked(&mut host, name, id as i32);
    }
    let gone = hosted(&mut host)[0];
    host.visits(1, gone);
    assert_eq!(ways(&mut host), [], "the view is there");
    shown.set(false);
    host.woke();
    settle(&mut host);
    host.reader.take_events();
    host.leaves(1, gone);
    assert!(asks(&host, wire::TELL));
    let left = hosted(&mut host)[0];
    let [first, second, third, fourth] = [0, 1, 2, 3].map(Place::Node);
    let near = [Place::Hosted(left), second, third, first, fourth];
    assert_eq!(ways(&mut host), near);
    host.leaves(1, gone);
    host.visits(1, left);
    host.leaves(1, gone);
    assert_eq!(ways(&mut host), [], "the reader has left it");
}

#[test]
fn a_reader_leaves_a_view_that_a_list_cuts_off_before_java_takes_it_away() {
    let above = RwSignal::new(px(0.0));
    let height = above.clone();
    let mut host = phone(move || {
        let height = height.clone();
        let list = panel()
            .column()
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .child(panel().shrink(0.0).height(move || height.get()))
            .child(panel().shrink(0.0).child(map()))
            .child(label("own").focusable().shrink(0.0));
        panel()
            .column()
            .child(label("first").height(px(20.0)))
            .child(list)
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    asked(&mut host, "first", 7);
    asked(&mut host, "own", 8);
    let app = host.app.as_mut().expect("the app has started").app();
    let nodes = app.semantics_nodes().into_iter();
    let mut own = nodes.filter(|node| node.focusable).map(|node| node.id);
    let own = own.next_back().expect("the label takes the focus");
    assert!(app.focus_in_place(own));
    let cut = hosted(&mut host)[0];
    host.visits(1, cut);
    above.set(px(40.0));
    host.woke();
    settle(&mut host);
    assert_eq!(ways(&mut host), [Place::Node(7)]);
}

#[test]
fn a_reader_goes_back_to_a_hosted_view_when_a_dialog_closes() {
    let open = RwSignal::new(false);
    let opens = open.clone();
    let mut host = phone(move || {
        panel()
            .column()
            .child(map())
            .child(modal(opens.clone(), || panel().child(map())))
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    let below = hosted(&mut host)[0];
    host.visits(1, below);
    open.set(true);
    host.woke();
    settle(&mut host);
    let inside = hosted(&mut host)[0];
    assert_ne!(inside, below, "the dialog hides what is behind it");
    host.visits(1, inside);
    assert_eq!(host.slot(1, below), None);
    open.set(false);
    host.woke();
    settle(&mut host);
    host.leaves(1, inside);
    assert_eq!(ways(&mut host).first(), Some(&Place::Hosted(below)));
}

#[test]
fn a_reader_on_a_link_goes_back_when_the_dialog_around_its_text_closes() {
    let open = RwSignal::new(true);
    let shown = open.clone();
    let mut host = phone(move || {
        modal(shown.clone(), || {
            rich_text(Rc::<[Span]>::from([
                Span::new("See ", SpanStyle::default()),
                Span::link("the rules", || {}),
            ]))
        })
    });
    settle(&mut host);
    host.hover(1, ENTER, 10.0, 10.0);
    host.reader.take_events();
    let update = tree(&mut host, true).expect("the app has drawn");
    let link = field(&update, Role::Link);
    let app = host.app.as_mut().expect("the app has started");
    let popup = popup(app, link);
    assert!(popup.is_some());
    let place = Place::Node(1);
    host.reader.visit(Stop { place, popup });
    open.set(false);
    assert_eq!(back(&mut host), Some(vec![]));
}

#[test]
fn a_reader_opens_and_closes_a_branch_without_pressing_it() {
    let open = RwSignal::new(false);
    let (shown, set) = (open.clone(), open.clone());
    let mut host = phone(move || {
        let (shown, set) = (shown.clone(), set.clone());
        panel()
            .role(Kind::TreeItem)
            .on_press(|| panic!("it is not picked"))
            .accessible_expanded(move || shown.get())
            .on_expand(move |open| set.set(open))
    });
    settle(&mut host);
    tree(&mut host, true);
    let branch = widget(&mut host, Kind::TreeItem).expect("the branch shows");
    let other = act(&mut host, branch, details::COLLAPSE, None);
    assert_eq!(other, Some(false), "it is closed");
    assert_eq!(act(&mut host, branch, details::EXPAND, None), Some(true));
    assert!(open.get());
    assert_eq!(act(&mut host, branch, details::COLLAPSE, None), Some(true));
    assert!(!open.get());
}

#[test]
fn a_reader_opens_a_list_again_before_the_next_frame() {
    let choices = || ["Small", "Large"].map(String::from).to_vec();
    let mut host = phone(move || dropdown(choices, RwSignal::new(0)));
    settle(&mut host);
    tree(&mut host, true);
    let list = widget(&mut host, Kind::ComboBox).expect("the list shows");
    let codes = [details::EXPAND, details::COLLAPSE, details::EXPAND];
    let done = codes.map(|code| {
        let mut done = None;
        host.call(|host| {
            done = host.act_beyond(NodeId(list.as_u64()), code, None);
            host.turn();
        });
        done
    });
    assert_eq!(done, [Some(true); 3]);
}

#[test]
fn a_reader_pastes_into_a_word_that_the_keyboard_still_works_on() {
    let value = RwSignal::new(String::new());
    let bound = value.clone();
    let mut host = phone(move || text_input(bound.clone()).autofocus());
    settle(&mut host);
    tree(&mut host, true);
    host.clip(true);
    host.connect(1);
    let connection = host.canvas.encoder.borrow().ints()[wire::CONNECTION].get();
    host.edit(Call {
        connection,
        what: wire::COMPOSE,
        a: 0,
        b: 0,
        caret: 1,
        text: String::from("pass"),
    });
    settle(&mut host);
    let field = widget(&mut host, Kind::TextInput).expect("the field has a node");
    assert_eq!(act(&mut host, field, details::PASTE, None), Some(true));
    host.service();
    host.clipboard(1, 0, services::HAS_TEXT, Some(String::from("word")));
    assert_eq!(value.get(), "password");
}
