use super::{ROLES, Script, Selector, SelectorError, parse_role, role_name};
use crate::app::{App, AppConfig, RepaintMode};
use crate::element::{Element, IntoElement};
use crate::geometry::{Color, Size};
use crate::reactive::{RwSignal, prelude::*};
use crate::semantics::Role;
use crate::widget::{Panel, panel};

fn app<E: IntoElement>(build: impl Fn() -> E + 'static) -> App {
    let config = AppConfig {
        viewport: Size::new(200.0, 100.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, build);
    app.frame();
    app
}

fn node(role: Role, name: &str) -> Element<Panel> {
    panel().role(role).accessible_label(name)
}

fn find(app: &App, selector: &str) -> Result<Role, SelectorError> {
    let found = app.find(&Selector::parse(selector)?)?;
    Ok(app.semantics_node(found.node).expect("it shows").role)
}

fn dialogs() -> Element<Panel> {
    let dialog = |name| {
        node(Role::Group, name)
            .child(panel().child(node(Role::Button, "Save")))
            .child(node(Role::Button, name))
    };
    panel()
        .child(dialog("One"))
        .child(dialog("Two [2]"))
        .child(panel().role(Role::Label).accessible_value("Ready"))
}

#[test]
fn a_selector_needs_exactly_one_match() {
    let app = app(dialogs);
    assert_eq!(find(&app, "role:button[One]"), Ok(Role::Button));
    assert_eq!(find(&app, "text:Ready"), Ok(Role::Label));
    assert_eq!(
        find(&app, "role:button[On]"),
        Err(SelectorError::NotFound {
            selector: "role:button[On]".into()
        }),
    );
    let Err(SelectorError::Ambiguous { selector, matches }) = find(&app, " text:One ") else {
        panic!("a group and a button have this name");
    };
    assert_eq!(selector, "text:One");
    let roles: Vec<Role> = matches.iter().map(|(_, role)| *role).collect();
    assert_eq!(roles, [Role::Group, Role::Button]);
    assert!(
        matches
            .iter()
            .all(|(at, _)| at.surface == app.root_surface())
    );
}

#[test]
fn a_scope_looks_only_inside_the_one_node_before_it() {
    let app = app(dialogs);
    let save = "role:group[Two [2]]>>role:Button[Save]";
    assert_eq!(find(&app, save), Ok(Role::Button));
    let missing = |selector: &str, up_to: &str| {
        let selector = find(&app, selector);
        let up_to = up_to.into();
        assert_eq!(selector, Err(SelectorError::NotFound { selector: up_to }));
    };
    missing("role:group[Three] >> role:button", "role:group[Three]");
    missing(
        "role:group[One] >> text:Ready",
        "role:group[One] >> text:Ready",
    );
    missing(
        "role:group[One] >> role:group",
        "role:group[One] >> role:group",
    );
    let ambiguous = find(&app, "role:group >> role:button[One]");
    let Err(SelectorError::Ambiguous { selector, .. }) = ambiguous else {
        panic!("two groups match the scope");
    };
    assert_eq!(selector, "role:group");
}

#[test]
fn malformed_selectors_say_what_is_wrong() {
    for (source, message) in [
        ("", "expected `role:` or `text:`"),
        ("button[Save]", "expected `role:` or `text:`"),
        ("id:3", "expected `role:` or `text:`"),
        ("role:", "there is no role ``"),
        ("role:buton", "there is no role `buton`"),
        ("role:button[Save", "expected `]` after the name"),
        ("role:button[Save [1]", "expected `]` after the name"),
        ("role:button[]", "expected a name between the brackets"),
        ("role:button[Save]]", "expected `>>` before `]`"),
        ("role:button Save", "expected `>>` before `Save`"),
        ("text:", "expected a text after `text:`"),
        ("text: >> role:button", "expected a text after `text:`"),
        ("role:list >>", "expected `role:` or `text:`"),
        (">> role:list", "expected `role:` or `text:`"),
        (
            "role:list >> role:window[A]",
            "a window is not inside another node",
        ),
    ] {
        let error = SelectorError::Parse {
            source: source.into(),
            message: message.into(),
        };
        assert_eq!(Selector::parse(source), Err(error));
    }
}

#[test]
fn a_selector_reads_back_what_it_shows() {
    for (name, role) in ROLES {
        assert_eq!(parse_role(name), Some(*role));
        assert_eq!(parse_role(&format!("{role:?}")), Some(*role));
        assert_eq!(role_name(*role), *name);
    }
    let selector = Selector::parse("role:window[A]  >>text:b [c>>role:tab").unwrap();
    assert_eq!(
        selector.to_string(),
        "role:window[A] >> text:b [c >> role:tab"
    );
    assert_eq!(Selector::parse(&selector.to_string()), Ok(selector));
}

#[test]
fn a_press_on_what_takes_none_is_refused() {
    let pressed = RwSignal::new(0);
    let count = pressed.clone();
    let mut app = app(move || {
        let press = |name, count: RwSignal<i32>| {
            node(Role::Button, name).on_press(move || count.update(|count| *count += 1))
        };
        panel()
            .child(press("On", count.clone()))
            .child(press("Off", count.clone()).disabled(true))
            .child(node(Role::Label, "Plain"))
    });
    let mut press = |selector: &str| Selector::parse(selector).unwrap().press(&mut app);
    assert!(press("text:On").is_ok());
    for selector in ["text:Off", "text:Plain"] {
        let refused = SelectorError::Refused {
            selector: selector.into(),
        };
        assert_eq!(press(selector), Err(refused));
    }
    assert_eq!(pressed.get(), 1);
}

#[test]
fn malformed_scripts_name_the_line() {
    for (source, message) in [
        ("click text:A", "expected `press`, `type` or `wait`"),
        ("press", "expected `role:` or `text:`"),
        ("type A into text:B", "expected a text in quotes"),
        ("type \"A into text:B", "expected a quote after the text"),
        ("type \"A\" text:B", "expected `into` after the text"),
        (
            "type \"\\t\" into text:B",
            "a backslash stands before a quote, a backslash or an n",
        ),
    ] {
        let script = Script::parse(&format!("# First\n\npress text:A\n  {source}\npress"));
        let Err(SelectorError::Parse { message: found, .. }) = script else {
            panic!("{source} is no step");
        };
        assert_eq!(found, format!("line 4: {message}"));
    }
}
