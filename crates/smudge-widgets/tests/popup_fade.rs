//! Menus, dropdown lists, tooltips and toasts that a stylesheet fades.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{IntoElement, TOOLTIP_DELAY};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, text_input};
use smudge_widgets::{
    Toast, Toasts, TooltipExt, button, column, dropdown, menu, menu_bar, menu_item, modal,
    toast_host,
};

const MS: Duration = Duration::from_millis(1);

/// About one frame at 60 Hz.
const FRAME: Duration = Duration::from_millis(16);

struct Scene {
    window: Harness,
}

/// A window of 300 by 200 with `build`'s element at its top left.
fn scene<E: IntoElement + 'static>(css: &str, build: impl Fn() -> E + 'static) -> Scene {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(300.0, 200.0, 1.0, move || {
        panel().align_items(Align::Start).child(build())
    });
    let sheet = Stylesheet::parse("app.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    window.app().add_stylesheet(sheet);
    window.frame();
    Scene { window }
}

impl Scene {
    /// Whether nothing asks for another frame, now or later.
    fn idle(&mut self) -> bool {
        self.window.settle();
        !self.window.app().is_animating() && self.window.app().next_deadline().is_none()
    }

    /// Runs frames until nothing moves, and returns how many.
    fn play(&mut self) -> u32 {
        let mut frames = 0;
        while self.window.app().is_animating() {
            assert!(frames < 200, "the motion never ends");
            self.window.advance(FRAME);
            frames += 1;
        }
        frames
    }

    fn node(&mut self, find: impl Fn(&SemanticsNode) -> bool) -> Option<SemanticsNode> {
        self.window.app().semantics_nodes().into_iter().find(find)
    }

    fn named(&mut self, name: &str) -> Option<SemanticsNode> {
        self.node(|node| node.label.as_deref() == Some(name))
    }

    fn focused(&mut self) -> Option<String> {
        self.node(|node| node.focused)?.label
    }

    fn middle(&mut self, name: &str) -> Point {
        middle(
            self.named(name)
                .unwrap_or_else(|| panic!("{name} shows"))
                .bounds,
        )
    }
}

fn middle(rect: Rect) -> Point {
    Point {
        x: (rect.x0 + rect.x1) / 2.0,
        y: (rect.y0 + rect.y1) / 2.0,
    }
}

const FADES: &str = "menu, listbox, tooltip, toast { fade: spring(smooth); background: black; }";

type Log = Rc<RefCell<Vec<String>>>;

/// A menu of what `items` names over a button that counts its presses.
fn menu_scene(css: &str, items: &RwSignal<Vec<&'static str>>) -> (Scene, Log, Rc<Cell<u32>>) {
    let (log, under) = (Log::default(), Rc::new(Cell::new(0)));
    let (chosen, count, items) = (Rc::clone(&log), Rc::clone(&under), items.clone());
    let scene = scene(css, move || {
        let (chosen, count, items) = (Rc::clone(&chosen), Rc::clone(&count), items.clone());
        column()
            .align_items(Align::Start)
            .child(menu("Edit", move || {
                let entry = |name: &'static str| {
                    let chosen = Rc::clone(&chosen);
                    menu_item(name, move || chosen.borrow_mut().push(name.to_owned()))
                };
                items.read(Clone::clone).into_iter().map(entry).collect()
            }))
            .child(
                panel()
                    .width(px(300.0))
                    .height(px(150.0))
                    .on_press(move || count.set(count.get() + 1)),
            )
    });
    (scene, log, under)
}

#[test]
fn a_menu_that_fades_out_is_gone_for_input_readers_and_the_focus() {
    let items = RwSignal::new(vec!["Cut", "Copy"]);
    let (mut scene, log, under) = menu_scene(FADES, &items);
    let title = scene.middle("Edit");
    scene.window.click(title);
    scene.window.frame();
    assert!(scene.play() > 5, "it fades in");
    let copy = scene.middle("Copy");
    let inside = Point { x: 2.5, y: copy.y };
    let solid = |scene: &Scene| scene.window.pixel(2, copy.y as u32).expect("inside")[0];
    assert_eq!(solid(&scene), 0);

    scene.window.click(copy);
    scene.window.frame();
    assert_eq!(*log.borrow(), ["Copy"]);
    assert!(scene.named("Copy").is_none());
    assert!(scene.named("Edit").is_some_and(|node| node.focused));
    scene.window.advance(FRAME);
    assert!((1..200).contains(&solid(&scene)), "it still shows in part");
    assert!(scene.window.app().is_animating());

    scene.window.click(inside);
    scene.window.press_key(Key::Escape);
    assert_eq!((log.borrow().len(), under.get()), (1, 1));
    assert!(scene.play() > 5);
    scene.window.assert_matches_full_repaint();
    assert!(scene.idle());
}

#[test]
fn a_menu_opened_again_while_it_fades_has_its_items_of_now_and_the_focus() {
    let items = RwSignal::new(vec!["Cut", "Copy"]);
    let (mut scene, log, _) = menu_scene(FADES, &items);
    let title = scene.middle("Edit");
    scene.window.click(title);
    scene.window.frame();
    scene.play();
    scene.window.press_key(Key::ArrowDown);
    scene.window.press_key(Key::Escape);
    scene.window.advance(FRAME);
    scene.window.advance(FRAME);
    assert!(scene.named("Cut").is_none());

    items.set(vec!["Paste", "Clear"]);
    scene.window.press_key(Key::ArrowDown);
    scene.window.frame();
    scene.window.frame();
    assert!(scene.named("Cut").is_none());
    assert!(scene.named("Paste").is_some_and(|node| node.focused));
    scene.window.press_key(Key::Enter);
    scene.window.frame();
    assert_eq!(*log.borrow(), ["Paste"]);
    scene.play();
    assert!(scene.idle());
}

#[test]
fn a_dropdown_list_fades_and_opens_on_the_choice_of_now() {
    let selected = RwSignal::new(0);
    let read = selected.clone();
    let mut scene = scene(FADES, move || {
        let choices = || ["Apple", "Banana"].map(String::from).to_vec();
        dropdown(choices, read.clone()).accessible_label("Fruit")
    });
    let field = scene.middle("Fruit");
    scene.window.click(field);
    scene.window.frame();
    assert!(scene.play() > 5);
    let banana = scene.middle("Banana");
    scene.window.click(banana);
    scene.window.advance(FRAME);
    assert_eq!(selected.get(), 1);
    assert!(scene.named("Banana").is_none());
    assert!(scene.named("Fruit").is_some_and(|node| node.focused));
    assert!(scene.window.app().is_animating());

    scene.window.press_key(Key::Enter);
    scene.window.frame();
    scene.window.frame();
    assert!(scene.named("Banana").is_some_and(|node| node.focused));
    scene.play();
    scene.window.press_key(Key::Escape);
    scene.window.frame();
    assert!(scene.play() > 5);
    assert!(scene.idle());
}

#[test]
fn a_tooltip_fades_and_comes_back() {
    let mut scene = scene(FADES, || button("Save").tooltip_text("Save the map"));
    let is_tip = |node: &SemanticsNode| node.role == Role::Tooltip;
    let (over, away) = (scene.middle("Save"), Point { x: 250.0, y: 150.0 });
    scene.window.move_to(over);
    scene.window.advance(TOOLTIP_DELAY);
    scene.window.frame();
    assert!(scene.node(is_tip).is_some());
    assert!(scene.play() > 5);
    scene.window.move_to(away);
    scene.window.advance(FRAME);
    assert!(scene.node(is_tip).is_none());
    assert!(scene.window.app().is_animating());
    scene.window.move_to(over);
    scene.play();
    scene.window.advance(TOOLTIP_DELAY);
    scene.window.frame();
    assert!(scene.node(is_tip).is_some());
}

#[test]
fn a_toast_fades_and_takes_no_press_on_its_way_out() {
    let toasts = Toasts::new();
    let host = toasts.clone();
    let mut scene = scene(FADES, move || toast_host(&host));
    toasts.show_for("Saved", Duration::from_millis(500));
    scene.window.frame();
    let is_toast = |node: &SemanticsNode| node.value.as_deref() == Some("Saved");
    assert!(scene.node(is_toast).is_some());
    scene.window.advance(MS * 500);
    scene.window.advance(FRAME);
    assert!(scene.node(is_toast).is_none());
    assert!(scene.window.app().is_animating());
    toasts.show("Next");
    scene.window.frame();
    let next = |node: &SemanticsNode| node.value.as_deref() == Some("Next");
    assert!(scene.node(next).is_some());
    scene.window.app().set_reduced_motion(true);
    scene.window.settle();
    assert!(scene.node(next).is_some());
    assert!(scene.play() <= 1);
}

#[test]
fn every_popup_slides_in_and_ends_where_it_opens_without_the_rule() {
    const SLIDES: &str = "menu, listbox, tooltip, toast, backdrop { fade: spring(smooth); }
        menu, listbox, tooltip, toast, dialog { fade-transform: translate(0, -10px); }";
    let top = |css: &str, name: &str, is_first: bool| {
        let toasts = Toasts::new();
        let (host, open) = (toasts.clone(), RwSignal::new(false));
        let read = open.clone();
        let mut scene = scene(css, move || {
            let choices = || ["Apple", "Banana"].map(String::from).to_vec();
            column()
                .align_items(Align::Start)
                .child(menu("Edit", || vec![menu_item("Cut", || {})]))
                .child(dropdown(choices, RwSignal::new(0)).accessible_label("Fruit"))
                .child(button("Save").tooltip_text("Save the map"))
                .child(modal(read.clone(), || button("Close")))
                .child(toast_host(&host))
        });
        let opener = match name {
            "Cut" => Some("Edit"),
            "Banana" => Some("Fruit"),
            _ => None,
        };
        if let Some(at) = opener.map(|opener| scene.middle(opener)) {
            scene.window.click(at);
        }
        match name {
            "Save the map" => {
                let over = scene.middle("Save");
                scene.window.move_to(over);
                scene.window.advance(TOOLTIP_DELAY);
            }
            "Close" => open.set(true),
            "Saved" => toasts.show("Saved"),
            _ => {}
        }
        scene.window.frame();
        scene.window.frame();
        if !is_first {
            scene.play();
            scene.window.settle();
        }
        let shown = scene.node(|node| {
            [&node.label, &node.value]
                .iter()
                .any(|text| text.as_deref() == Some(name))
        });
        shown.unwrap_or_else(|| panic!("{name} shows")).bounds.y0
    };
    for name in ["Cut", "Banana", "Save the map", "Close", "Saved"] {
        let rest = top("", name, false);
        assert!((rest - top(SLIDES, name, false)).abs() < 0.1, "{name}");
        let start = top(SLIDES, name, true);
        assert!((5.0..=10.0).contains(&(rest - start)), "{name}: {start}");
    }
}

#[test]
fn popups_without_the_rule_and_with_reduced_motion_open_and_close_at_once() {
    let items = RwSignal::new(vec!["Cut"]);
    for (css, reduced) in [("", false), (FADES, true)] {
        let (mut scene, ..) = menu_scene(css, &items);
        scene.window.app().set_reduced_motion(reduced);
        let title = scene.middle("Edit");
        scene.window.click(title);
        assert!(scene.idle());
        assert!(scene.named("Cut").is_some());
        let open = scene.window.png();
        scene.window.advance(MS * 500);
        assert_eq!(scene.window.png(), open);
        scene.window.press_key(Key::Escape);
        scene.window.settle();
        assert!(scene.play() <= u32::from(reduced), "it goes in one frame");
        assert!(scene.idle());
        let closed = scene.window.png();
        scene.window.advance(MS * 500);
        assert_eq!(scene.window.png(), closed);
        assert_ne!(open, closed);
    }
}

#[test]
fn the_action_of_a_toast_gives_the_focus_back_as_the_toast_closes() {
    for css in ["", FADES] {
        let toasts = Toasts::new();
        let host = toasts.clone();
        let mut scene = scene(css, move || {
            let name = text_input(RwSignal::new(String::new()));
            column()
                .child(name.accessible_label("Name").autofocus())
                .child(toast_host(&host))
        });
        toasts.show_toast(Toast::new("Deleted").action("Undo", || {}));
        scene.window.settle();
        scene.window.press_key(Key::Tab);
        scene.window.settle();
        assert_eq!(scene.focused().as_deref(), Some("Undo"));
        scene.window.press_key(Key::Enter);
        scene.window.settle();
        assert_eq!(scene.focused().as_deref(), Some("Name"), "{css}");
        scene.play();
        assert_eq!(scene.focused().as_deref(), Some("Name"), "{css}");
    }
}

#[test]
fn a_press_on_an_empty_area_while_a_popup_fades_leaves_the_focus_cleared() {
    let empty = Point { x: 290.0, y: 190.0 };
    for css in ["", FADES] {
        for name in ["Edit", "Fruit"] {
            let mut scene = scene(css, || {
                let choices = || ["Apple", "Banana"].map(String::from).to_vec();
                column()
                    .align_items(Align::Start)
                    .child(menu("Edit", || vec![menu_item("Cut", || {})]))
                    .child(dropdown(choices, RwSignal::new(0)).accessible_label("Fruit"))
            });
            let title = scene.middle(name);
            scene.window.click(title);
            scene.window.settle();
            scene.play();
            scene.window.press_key(Key::Escape);
            scene.window.settle();
            assert_eq!(scene.focused().as_deref(), Some(name));
            scene.window.click(empty);
            scene.window.settle();
            assert_eq!(scene.focused(), None);
            scene.play();
            assert_eq!(scene.focused(), None, "{name}: {css}");
        }
    }
}

#[test]
fn escape_soon_after_moving_across_a_menu_bar_ends_on_the_title_of_the_open_menu() {
    for css in ["", FADES] {
        let mut scene = scene(css, || {
            menu_bar()
                .menu("File", || vec![menu_item("New", || {})])
                .menu("Edit", || vec![menu_item("Cut", || {})])
        });
        let file = scene.middle("File");
        scene.window.click(file);
        scene.window.settle();
        scene.play();
        scene.window.press_key(Key::ArrowRight);
        scene.window.frame();
        assert_eq!(scene.focused().as_deref(), Some("Cut"));
        scene.window.press_key(Key::Escape);
        scene.window.settle();
        scene.play();
        assert_eq!(scene.focused().as_deref(), Some("Edit"), "{css}");
    }
}
