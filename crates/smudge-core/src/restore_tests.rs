use std::cell::{Cell, RefCell};
use std::rc::Rc;

use proptest::prelude::*;

use super::{
    HEADER, Keeper, RestoreError, VERSION, came_back, hash, keep, record, without_elements,
};
use crate::app::{App, AppConfig, RepaintMode, on_save_state, restored_state};
use crate::element::{Element, show};
use crate::geometry::{Color, Size};
use crate::reactive::{Owner, RwSignal, prelude::*};
use crate::timer::Clock;
use crate::widget::{Panel, panel};

/// Starts an app from `record`, whose root `build` makes.
fn start(record: Option<&[u8]>, build: impl FnOnce() -> Element<Panel>) -> App {
    let config = AppConfig {
        viewport: Size {
            width: 100.0,
            height: 100.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let restore = |app: &mut App| {
        if let Some(record) = record {
            app.restore_state(record).expect("a whole record");
        }
    };
    let mut app = App::prepared(config, Clock::system(), restore, build);
    app.frame();
    app
}

/// Saves `app` when nobody shares a key.
fn save(app: &mut App) -> Option<Vec<u8>> {
    app.save_state(true, |line| panic!("{line}"))
}

/// Keeps `state` under `key` and returns what was kept there before.
fn keep_bytes(key: &str, state: &'static [u8]) -> Option<Vec<u8>> {
    keep(key, move || Some(state.to_vec()))
}

#[test]
fn an_app_finds_its_bytes_and_the_state_under_each_key() {
    let mut app = start(None, || {
        assert_eq!(restored_state(), None);
        assert_eq!(keep_bytes("one", b"first"), None);
        assert_eq!(keep_bytes("two", b""), None);
        assert_eq!(keep("secret", || None), None);
        on_save_state(|| b"page 4".to_vec());
        panel()
    });
    let record = save(&mut app).expect("a record");
    drop(app);
    start(Some(&record), || {
        assert_eq!(restored_state().as_deref(), Some(&b"page 4"[..]));
        assert_eq!(keep_bytes("two", b"").as_deref(), Some(&b""[..]));
        assert_eq!(keep_bytes("one", b"").as_deref(), Some(&b"first"[..]));
        assert_eq!(keep_bytes("secret", b""), None);
        panel()
    });
}

#[test]
fn an_app_that_keeps_nothing_has_no_record() {
    assert_eq!(save(&mut start(None, panel)), None);
    let mut app = start(None, || {
        keep("secret", || None);
        panel()
    });
    assert_eq!(save(&mut app), None);
}

#[test]
fn the_bytes_of_an_app_can_be_empty() {
    let mut app = start(None, || {
        on_save_state(Vec::new);
        panel()
    });
    let record = save(&mut app).expect("a record");
    start(Some(&record), || {
        assert_eq!(restored_state(), Some(Vec::new()));
        panel()
    });
}

#[test]
fn state_waits_for_its_element_until_the_second_save() {
    for claimed_after in 0..=3 {
        for ends in [false, true] {
            let mut app = start(None, || {
                keep_bytes("note", b"draft");
                panel()
            });
            let mut record = save(&mut app).expect("a record");
            let found = Rc::new(Cell::new(None));
            let open = |shown: RwSignal<bool>| {
                let found = Rc::clone(&found);
                move || {
                    panel().child(show(
                        move || shown.get(),
                        move || {
                            found.set(keep_bytes("note", b"next"));
                            panel()
                        },
                    ))
                }
            };
            let mut shown = RwSignal::new(false);
            app = start(Some(&record), open(shown.clone()));
            for _ in 0..claimed_after {
                let saved = save(&mut app);
                if ends {
                    record = saved.unwrap_or_default();
                    shown = RwSignal::new(false);
                    let record = (!record.is_empty()).then_some(&*record);
                    app = start(record, open(shown.clone()));
                }
            }
            shown.set(true);
            app.frame();
            let expected = (claimed_after < 2).then(|| b"draft".to_vec());
            assert_eq!(found.take(), expected, "after {claimed_after}, {ends}");
        }
    }
}

#[test]
fn state_is_given_out_once() {
    let mut app = start(None, || {
        keep_bytes("note", b"draft");
        panel()
    });
    let record = save(&mut app).expect("a record");
    let mut app = start(Some(&record), || {
        assert!(keep("note", || None).is_some());
        assert!(keep("other", || None).is_none());
        assert!(keep("note", || None).is_none());
        panel()
    });
    assert_eq!(app.save_state(true, |_| {}), None);
}

#[test]
fn of_two_with_one_key_the_first_is_saved_for_as_long_as_it_lives() {
    let shown = RwSignal::new(true);
    let first = shown.clone();
    let mut app = start(None, move || {
        let page = |state| move || panel().accessible_label(kept(state));
        panel()
            .child(show(move || first.get(), page(b"first")))
            .child(show(|| true, page(b"second")))
    });
    let state = |app: &mut App| {
        let mut warnings = Vec::new();
        let record = app.save_state(true, |line| warnings.push(line.to_owned()));
        let mut found = None;
        start(record.as_deref(), || {
            found = keep("note", || None);
            assert_eq!(keep("note", || None), None, "it was not saved");
            panel()
        });
        (found.expect("state"), warnings)
    };
    let (found, warnings) = state(&mut app);
    assert_eq!(found, b"first");
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("\"note\""), "{warnings:?}");
    shown.set(false);
    app.frame();
    assert_eq!(state(&mut app), (b"second".to_vec(), Vec::new()));
}

/// Keeps `state` under the key of a note, and names an element after it.
fn kept(state: &'static [u8]) -> String {
    keep_bytes("note", state);
    String::from_utf8_lossy(state).into_owned()
}

#[test]
fn the_newest_handler_that_still_lives_is_asked() {
    let shown = [RwSignal::new(true), RwSignal::new(true)];
    let [page, dialog] = shown.clone();
    let mut app = start(None, move || {
        on_save_state(|| b"app".to_vec());
        let part = |state: &'static [u8]| {
            move || {
                on_save_state(|| state.to_vec());
                panel()
            }
        };
        panel()
            .child(show(move || page.get(), part(b"page")))
            .child(show(move || dialog.get(), part(b"dialog")))
    });
    let mut says = |wanted: &[u8]| {
        app.frame();
        let record = save(&mut app).expect("a record");
        start(Some(&record), || {
            assert_eq!(restored_state().as_deref(), Some(wanted));
            panel()
        });
    };
    says(b"dialog");
    shown[0].set(false);
    says(b"dialog");
    shown[1].set(false);
    says(b"app");
    shown[0].set(true);
    says(b"page");
}

#[test]
fn a_handler_ends_with_its_scope() {
    let shown = RwSignal::new(true);
    let open = shown.clone();
    let page = || {
        on_save_state(Vec::new);
        panel()
    };
    let mut app = start(None, move || panel().child(show(move || open.get(), page)));
    assert!(save(&mut app).is_some());
    shown.set(false);
    app.frame();
    assert_eq!(save(&mut app), None);
}

#[test]
fn the_bytes_of_the_app_are_given_out_once() {
    let mut app = start(None, || {
        on_save_state(|| b"page 4".to_vec());
        panel()
    });
    let record = save(&mut app).expect("a record");
    start(Some(&record), || {
        assert!(restored_state().is_some());
        assert_eq!(restored_state(), None);
        panel()
    });
}

#[test]
fn a_save_that_does_not_count_keeps_what_waits() {
    let mut app = start(None, || {
        keep_bytes("note", b"draft");
        panel()
    });
    let record = save(&mut app).expect("a record");
    let mut app = start(Some(&record), panel);
    for _ in 0..3 {
        assert_eq!(app.save_state(false, |_| {}).as_ref(), Some(&record));
    }
    assert!(save(&mut app).is_some());
    assert_eq!(save(&mut app), None);
}

#[test]
fn an_app_can_ask_what_came_back() {
    let mut app = start(None, || {
        keep_bytes("note", b"draft");
        keep_bytes("later", b"draft");
        panel()
    });
    let record = save(&mut app).expect("a record");
    let shown = RwSignal::new(true);
    let open = shown.clone();
    let scope = Rc::new(RefCell::new(None));
    let own = Rc::clone(&scope);
    let mut app = start(Some(&record), move || {
        own.replace(Owner::current());
        keep_bytes("other", b"");
        let page = || {
            keep_bytes("note", b"");
            panel()
        };
        panel().child(show(move || open.get(), page))
    });
    let asks = || {
        let scope = scope.borrow();
        let scope = scope.as_ref().expect("the app runs");
        scope.with(|| ["note", "later", "other", "none"].map(came_back))
    };
    assert_eq!(asks(), [true, true, false, false]);
    for open in [false, true] {
        shown.set(open);
        app.frame();
        assert_eq!(asks(), [false, true, false, false], "a page opened anew");
    }
    assert!(!came_back("note"), "outside of the app");
}

#[test]
fn a_second_key_of_one_element_takes_the_place_of_the_first() {
    let mut app = start(None, || {
        keep_bytes("one", b"first");
        keep_bytes("two", b"second");
        panel()
    });
    let record = save(&mut app).expect("a record");
    let mut app = start(Some(&record), || {
        let keeper = Keeper::default();
        let state = || Some(b"first".to_vec());
        assert_eq!(keeper.keep("one", state), state());
        assert_eq!(keeper.keep("two", || None).as_deref(), Some(&b"second"[..]));
        assert!(came_back("one"), "it waits for another element");
        assert_eq!(keep_bytes("one", b"other").as_deref(), Some(&b"first"[..]));
        panel()
    });
    let record = save(&mut app).expect("one element for each key");
    start(Some(&record), || {
        assert_eq!(keep_bytes("one", b"").as_deref(), Some(&b"other"[..]));
        assert_eq!(keep_bytes("two", b""), None);
        panel()
    });
}

#[test]
fn a_record_can_do_without_its_elements() {
    let mut app = start(None, || {
        keep_bytes("note", b"draft");
        on_save_state(|| b"page 4".to_vec());
        panel()
    });
    let record = save(&mut app).expect("a record");
    let less = without_elements(&record).expect("the bytes of the app");
    start(Some(&less), || {
        assert!(!came_back("note"));
        assert_eq!(restored_state().as_deref(), Some(&b"page 4"[..]));
        panel()
    });
    assert_eq!(without_elements(&record[1..]), None);
    let mut app = start(None, || {
        keep_bytes("note", b"draft");
        panel()
    });
    assert_eq!(without_elements(&save(&mut app).expect("a record")), None);
}

#[test]
fn a_handler_lets_go_of_what_it_holds_with_its_scope() {
    let shown = RwSignal::new(true);
    let open = shown.clone();
    let held = Rc::new(());
    let holds = Rc::downgrade(&held);
    let mut app = start(None, move || {
        let page = move || {
            let held = holds.upgrade();
            on_save_state(move || vec![held.is_some().into()]);
            panel()
        };
        panel().child(show(move || open.get(), page))
    });
    assert_eq!(Rc::strong_count(&held), 2);
    shown.set(false);
    app.frame();
    assert_eq!(Rc::strong_count(&held), 1);
}

#[test]
fn without_an_app_nothing_is_kept() {
    on_save_state(|| panic!("nobody asks"));
    assert_eq!(restored_state(), None);
    assert_eq!(keep_bytes("note", b""), None);
}

#[test]
fn a_damaged_record_restores_nothing() {
    let mut app = start(None, || {
        keep_bytes("note", b"draft");
        on_save_state(|| b"page".to_vec());
        panel()
    });
    let whole = save(&mut app).expect("a record");
    let refused = |record: &[u8]| {
        let mut refused = None;
        let mut app = App::prepared(
            AppConfig {
                viewport: Size::default(),
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            Clock::system(),
            |app| refused = app.restore_state(record).err(),
            || {
                assert_eq!(restored_state(), None);
                panel()
            },
        );
        assert_eq!(save(&mut app), None);
        refused.expect("it is refused")
    };
    for length in 0..whole.len() {
        assert_eq!(refused(&whole[..length]), RestoreError::Damaged);
    }
    for at in 0..whole.len() {
        let mut changed = whole.clone();
        changed[at] ^= 1;
        let expected = match at {
            0 => RestoreError::Version(VERSION ^ 1),
            1 => RestoreError::Version(VERSION ^ 0x100),
            _ => RestoreError::Damaged,
        };
        assert_eq!(refused(&changed), expected, "byte {at}");
    }
}

proptest! {
    #[test]
    fn what_no_save_writes_is_refused(
        has_app in 0_u8..3,
        app in prop::collection::vec(any::<u8>(), 0..3),
        states in prop::collection::vec(
            (any::<u8>(), prop::collection::vec(any::<u8>(), 0..3), any::<u64>()),
            0..3,
        ),
        noise in prop::collection::vec(any::<u8>(), 0..3),
    ) {
        let mut content = vec![has_app];
        super::put(&mut content, &app);
        for (saves, key, length) in states {
            content.push(saves);
            super::put(&mut content, &key);
            content.extend((length % 4).to_le_bytes());
            content.extend(vec![7; (length % 3) as usize]);
        }
        content.extend(noise);
        let mut made = record(None, &[])[..HEADER].to_vec();
        made[2..].copy_from_slice(&hash(&content).to_le_bytes());
        made.extend(content);
        match super::read(&made) {
            Ok((app, states)) => prop_assert_eq!(record(app.as_deref(), &states), made),
            Err(error) => prop_assert_eq!(error, RestoreError::Damaged),
        }
    }
}
