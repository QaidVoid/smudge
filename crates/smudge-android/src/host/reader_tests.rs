use std::cell::RefCell;
use std::collections::HashMap;

use accesskit_android::Adapter;
use proptest::prelude::*;
use smudge_core::element::{IntoElement, show};
use smudge_core::geometry::Point;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role as Kind;
use smudge_core::style::{Overflow, px};
use smudge_core::widget::panel;
use smudge_platform::WindowOptions;
use smudge_platform::backend::accesskit::{
    Action, ActionData, ActionRequest, ActivationHandler, Node, NodeId, Role, TextPosition,
    TextSelection, TreeId, TreeUpdate,
};
use smudge_text::{TextInputExt, TextSystem, label, text_input};
use smudge_widgets::modal;

use super::Veil;
use crate::host::keyboard::Call;
use crate::host::{Host, lend};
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
    host.told();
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
    host.told();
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
    assert!(host.told().is_empty(), "nobody is left to hear it");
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
        data: Some(ActionData::SetTextSelection(TextSelection {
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
    host.told();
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
    update.nodes[0].1.set_text_selection(TextSelection {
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
    host.told();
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
        host.told();
        value.set(String::from(text));
        masked.set(hides);
        host.woke();
        settle(&mut host);
        assert_eq!(asks(&host, wire::TELL), heard, "{text:?}, hidden: {hides}");
    }
}
