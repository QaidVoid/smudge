//! Nodes that a stylesheet fades in and out, driven on the virtual clock.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::element::{Placement, for_each, show};
use smudge_core::geometry::{Color, Point};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;

const FRAME: Duration = Duration::from_millis(16);

const FADE: &str = "square { fade: spring(smooth); }";

struct Scene {
    window: Harness,
    css: RwSignal<String>,
    open: RwSignal<bool>,
    built: Rc<Cell<u32>>,
}

#[derive(Clone, Copy, PartialEq)]
enum By {
    Show,
    Overlay,
    List,
}

/// A white window of 40 pixels with a black square over all of it while `open`
/// reads `true`, which fades with a spring of its own when it has one.
fn scene(by: By, css: &str, own: Option<Spring>) -> Scene {
    let open = RwSignal::new(false);
    let built = Rc::new(Cell::new(0));
    let (read, count) = (open.clone(), Rc::clone(&built));
    let mut window = Harness::new(40.0, 40.0, 1.0, move || {
        let count = Rc::clone(&count);
        let square = move || {
            count.set(count.get() + 1);
            let square = panel()
                .style_name("square")
                .width(px(40.0))
                .height(px(40.0))
                .background(Color::BLACK)
                .role(Role::Button);
            match own {
                Some(spring) => square.exit(spring),
                None => square,
            }
        };
        let read = read.clone();
        match by {
            By::Show => panel().child(show(move || read.get(), square)),
            By::Overlay => panel().overlay(read, Placement::BelowRect(Default::default()), square),
            By::List => panel().child(for_each(
                move || if read.get() { vec![1] } else { Vec::new() },
                |key| *key,
                move |_| square(),
            )),
        }
    });
    let css = RwSignal::new(css.to_owned());
    let read = css.clone();
    window.app().bind_stylesheet(move || {
        let sheet = Stylesheet::parse("app.css", &read.get());
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        sheet
    });
    window.settle();
    Scene {
        window,
        css,
        open,
        built,
    }
}

impl Scene {
    fn set(&mut self, open: bool) {
        self.open.set(open);
        self.window.advance(FRAME);
    }

    /// How dark the square is, from 0 to 255.
    fn ink(&self) -> u8 {
        255 - self.window.pixel(20, 20).expect("inside")[0]
    }

    /// Runs frames until nothing moves and returns the darkness of each.
    fn play(&mut self) -> Vec<u8> {
        let mut inks = Vec::new();
        while self.window.app().is_animating() {
            assert!(inks.len() < 200, "the fade never ends");
            self.window.advance(FRAME);
            inks.push(self.ink());
        }
        inks
    }

    fn read(&mut self) -> bool {
        let nodes = self.window.app().semantics_nodes();
        nodes.iter().any(|node| node.role == Role::Button)
    }
}

#[test]
fn a_rule_fades_a_node_in_and_out_however_it_mounts() {
    for by in [By::Show, By::Overlay, By::List] {
        let mut scene = scene(by, FADE, None);
        scene.set(true);
        assert_eq!(scene.ink(), 0);
        assert!(scene.read(), "a reader hears of it at once");
        let inks = scene.play();
        assert!(inks.len() > 5 && inks.is_sorted(), "{inks:?}");
        assert_eq!(inks.last(), Some(&255));

        scene.set(false);
        assert!(!scene.read(), "it is gone for a reader at once");
        let inks = scene.play();
        assert!(inks.len() > 5 && inks.is_sorted_by(|a, b| a >= b));
        assert_eq!(inks.last(), Some(&0));
        scene.window.settle();
        assert_eq!(scene.window.app().next_deadline(), None);
        scene.window.assert_matches_full_repaint();
    }
}

#[test]
fn a_node_that_a_rule_fades_out_is_built_again_and_goes_on_from_its_opacity() {
    for by in [By::Show, By::Overlay, By::List] {
        let mut scene = scene(by, FADE, None);
        scene.set(true);
        scene.play();
        scene.set(false);
        while scene.ink() > 128 {
            scene.window.advance(FRAME);
        }
        let before = scene.ink();
        assert!(before > 60);
        scene.set(true);
        let after = scene.ink();
        assert!(
            after <= before && before - after < 25,
            "{before} and then {after} is one more frame of the fade"
        );
        assert!(scene.read());
        assert_eq!(scene.built.get(), 2, "it opens as without the fade");
        let inks = scene.play();
        assert!(inks.is_sorted(), "{inks:?}");
        assert_eq!(inks.last(), Some(&255));
    }
}

#[test]
fn an_exit_of_the_element_goes_before_the_rule_and_brings_the_node_back() {
    let mut scene = scene(By::Show, FADE, Some(Spring::SNAPPY));
    scene.set(true);
    scene.play();
    scene.set(false);
    scene.window.advance(FRAME);
    scene.set(true);
    assert_eq!(scene.built.get(), 1, "the same node comes back");
}

#[test]
fn the_rule_that_holds_when_a_node_goes_decides() {
    let mut scene = scene(By::Overlay, "", None);
    scene.set(true);
    assert_eq!(scene.ink(), 255);
    assert!(!scene.window.app().is_animating());
    scene.css.set(FADE.to_owned());
    scene.window.settle();
    assert_eq!(scene.ink(), 255, "a node that shows does not fade in");
    scene.set(false);
    assert!(scene.play().len() > 5);

    scene.set(true);
    scene.play();
    scene.css.set("square { fade: none; }".to_owned());
    scene.window.settle();
    scene.set(false);
    assert_eq!(scene.ink(), 0);
    assert!(!scene.window.app().is_animating());
}

#[test]
fn reduced_motion_skips_the_fade_of_a_rule() {
    let mut scene = scene(By::Overlay, FADE, None);
    scene.window.app().set_reduced_motion(true);
    scene.window.settle();
    scene.set(true);
    assert_eq!(scene.ink(), 255);
    scene.window.settle();
    scene.set(false);
    assert_eq!(scene.ink(), 0);
    scene.window.settle();
}

#[test]
fn a_node_that_fades_out_lets_the_pointer_through() {
    let presses = Rc::new(Cell::new(0));
    let open = RwSignal::new(true);
    let (count, read) = (Rc::clone(&presses), open.clone());
    let mut window = Harness::new(40.0, 40.0, 1.0, move || {
        let count = Rc::clone(&count);
        panel()
            .on_press(move || count.set(count.get() + 1))
            .overlay(read.clone(), Placement::Cover, || {
                panel().style_name("square").background(Color::BLACK)
            })
    });
    window
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", FADE));
    for _ in 0..60 {
        window.advance(FRAME);
    }
    let middle = Point { x: 20.0, y: 20.0 };
    window.click(middle);
    assert_eq!(presses.get(), 0, "the open one takes the press");
    open.set(false);
    window.advance(FRAME);
    window.click(middle);
    assert_eq!(presses.get(), 1);
    assert!(
        window.app().is_animating(),
        "the press came during the fade"
    );
}

/// Rows 20 pixels tall in a column 60 pixels tall, a darker one for a higher
/// key, which fade out for a stylesheet or with a spring of their own.
fn rows(items: &RwSignal<Vec<u8>>, own: Option<Spring>) -> Harness {
    let read = items.clone();
    let mut window = Harness::new(40.0, 60.0, 1.0, move || {
        let read = read.clone();
        let row = move |key: u8| {
            let row = panel()
                .style_name("square")
                .width(px(40.0))
                .height(px(20.0))
                .background(shade(key));
            match own {
                Some(spring) => row.exit(spring),
                None => row,
            }
        };
        panel().child(for_each(move || read.get(), |key| *key, row).column())
    });
    window
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", FADE));
    settle(&mut window);
    window
}

fn shade(key: u8) -> Color {
    Color::rgb(0, 40 * key, 0)
}

fn settle(window: &mut Harness) {
    for _ in 0..60 {
        window.advance(FRAME);
    }
    assert!(!window.app().is_animating());
}

#[test]
fn rows_that_return_while_others_fade_keep_their_order() {
    for own in [None, Some(Spring::SMOOTH)] {
        for (left, back) in [
            (vec![], vec![1]),
            (vec![], vec![2]),
            (vec![], vec![1, 3]),
            (vec![2], vec![1, 2]),
            (vec![1, 3], vec![1, 2, 3]),
        ] {
            let case = format!("{left:?} and then {back:?}, own spring: {}", own.is_some());
            let items = RwSignal::new(vec![1, 2, 3]);
            let mut window = rows(&items, own);
            items.set(left);
            window.advance(FRAME);
            items.set(back.clone());
            for _ in 0..8 {
                window.advance(FRAME);
            }
            let red = |key: u8| window.pixel(20, u32::from(key) * 20 - 10).expect("inside")[0];
            for gone in (1..=3).filter(|key| !back.contains(key)) {
                for &key in &back {
                    assert!(red(key) < red(gone), "{case}: row {key} left its place");
                }
            }
            settle(&mut window);
            for (at, &key) in back.iter().enumerate() {
                let pixel = window.pixel(20, at as u32 * 20 + 10).expect("inside");
                assert_eq!(pixel, [0, 40 * key, 0, 255], "{case}");
            }
            window.assert_matches_full_repaint();
        }
    }
}

#[test]
fn a_fade_out_that_swings_past_nothing_ends_there() {
    let rule = "square { fade: spring(bouncy); }";
    for by in [By::Show, By::Overlay, By::List] {
        for (css, own) in [(rule, None), ("", Some(Spring::BOUNCY))] {
            let mut scene = scene(by, css, own);
            scene.set(true);
            scene.play();
            scene.set(false);
            let inks = scene.play();
            assert!(inks.is_sorted_by(|a, b| a >= b), "{inks:?}");
            let gone = inks.iter().filter(|ink| **ink == 0).count();
            assert!(gone <= 2, "it leaves once it shows nothing: {inks:?}");
            assert_eq!(scene.ink(), 0);
            scene.window.assert_matches_full_repaint();
        }
    }
}
