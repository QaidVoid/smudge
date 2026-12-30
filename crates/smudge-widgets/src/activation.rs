//! What a table and a tree do on Enter and on a double click of a row.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::geometry::Point;
use smudge_core::input::{ButtonEvent, PointerButton};
use smudge_core::timer;
use web_time::Instant;

/// How long after a click on a row a second one makes a double click, and how
/// far apart the two are at most, in logical pixels.
const TIME: Duration = Duration::from_millis(400);
const DISTANCE: f32 = 4.0;

/// What a press of the pointer on a row was.
#[derive(Clone, Copy)]
struct Press {
    at: Point,
    time: Instant,
    /// Whether a modifier changes what the press does.
    modified: bool,
}

type Run<K> = Rc<dyn Fn(&K)>;

/// What the app does with a row that the person opens. The rows share it.
pub(crate) struct Activation<K> {
    run: RefCell<Option<Run<K>>>,
    /// The row on which the last button went down, until the press arrives.
    pressed: RefCell<Option<(K, Press)>>,
    /// The row that was clicked last.
    clicked: RefCell<Option<(K, Press)>>,
}

impl<K: Clone + PartialEq> Activation<K> {
    pub(crate) fn new() -> Activation<K> {
        Activation {
            run: RefCell::new(None),
            pressed: RefCell::new(None),
            clicked: RefCell::new(None),
        }
    }

    pub(crate) fn set(&self, run: impl Fn(&K) + 'static) {
        self.run.replace(Some(Rc::new(run)));
    }

    pub(crate) fn is_set(&self) -> bool {
        self.run.borrow().is_some()
    }

    /// Runs what the app does with the row `key`.
    pub(crate) fn run(&self, key: &K) {
        let run = self.run.borrow().clone();
        if let Some(run) = run {
            run(key);
        }
    }

    /// Notes that a button went down on the row `key`.
    pub(crate) fn press(&self, key: &K, event: &ButtonEvent) {
        if event.button == PointerButton::Primary {
            let press = Press {
                at: event.position,
                time: timer::now(),
                modified: event.modifiers.shift || event.modifiers.command(),
            };
            self.pressed.replace(Some((key.clone(), press)));
        }
    }

    /// Takes the press that the row `key` just got, and returns whether it was
    /// a pointer. The second click on the row runs what the app does with it.
    pub(crate) fn release(&self, key: &K) -> bool {
        let pressed = self.pressed.take().filter(|(row, _)| row == key);
        let Some((_, press)) = pressed else {
            return false;
        };
        let first = self.clicked.take();
        let is_double = !press.modified
            && first.is_some_and(|(row, first)| {
                let (x, y) = (press.at.x - first.at.x, press.at.y - first.at.y);
                row == *key
                    && !first.modified
                    && press.time.saturating_duration_since(first.time) <= TIME
                    && x.hypot(y) <= DISTANCE
            });
        if is_double {
            self.run(key);
        } else {
            self.clicked.replace(Some((key.clone(), press)));
        }
        true
    }
}
