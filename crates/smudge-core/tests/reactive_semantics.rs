//! Behavior tests for the frame-driven reactive runtime.
//!
//! Each test states one behavior that the frame loop or the widget tree
//! depends on. Tests that changed with the in-house core, because the old
//! behavior pinned a workaround, say so in a comment.

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::{self, Memo, Owner, RenderEffect, RwSignal, prelude::*, signal_local};
use smudge_core::widget::panel;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Installs the runtime on this test thread and makes a new owner current.
///
/// The returned owner must stay alive for the test, because the signals and
/// memos it owns are disposed when it is cleaned up.
fn setup() -> Owner {
    reactive::init();
    let owner = Owner::new();
    owner.set();
    owner
}

#[test]
fn render_effect_runs_once_when_created() {
    let _owner = setup();
    let runs = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&runs);

    let effect = RenderEffect::new(move || recorder.borrow_mut().push(1u32));

    assert_eq!(*runs.borrow(), vec![1], "the first run is synchronous");

    reactive::flush();
    assert_eq!(*runs.borrow(), vec![1], "a flush does not repeat the run");

    drop(effect);
}

#[test]
fn signal_write_waits_for_the_next_flush() {
    let _owner = setup();
    let (count, set_count) = signal_local(0u32);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);
    let _effect = RenderEffect::new(move || recorder.borrow_mut().push(count.get()));

    assert_eq!(*seen.borrow(), vec![0]);

    set_count.set(1);
    assert_eq!(*seen.borrow(), vec![0], "the write does not run the effect");

    reactive::flush();
    assert_eq!(*seen.borrow(), vec![0, 1]);
}

#[test]
fn two_writes_in_one_frame_run_the_effect_once() {
    let _owner = setup();
    let (first, set_first) = signal_local(0u32);
    let (second, set_second) = signal_local(0u32);
    let sums = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&sums);
    let _effect = RenderEffect::new(move || recorder.borrow_mut().push(first.get() + second.get()));

    set_first.set(1);
    set_second.set(2);
    reactive::flush();

    assert_eq!(*sums.borrow(), vec![0, 3]);
}

#[test]
fn unchanged_memo_stops_propagation() {
    let _owner = setup();
    let count = RwSignal::new(0i32);
    let source = count.clone();
    let parity = Memo::new(move || source.get() % 2);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);
    let _effect = RenderEffect::new(move || recorder.borrow_mut().push(parity.get()));

    assert_eq!(*seen.borrow(), vec![0]);

    count.set(2);
    reactive::flush();
    assert_eq!(
        *seen.borrow(),
        vec![0],
        "a memo with an unchanged value does not rerun the effect"
    );

    count.set(3);
    reactive::flush();
    assert_eq!(*seen.borrow(), vec![0, 1]);
}

#[test]
fn memo_with_an_equal_value_does_not_rerun_its_dependents() {
    let _owner = setup();
    let (count, set_count) = signal_local(0u32);
    let source = count.clone();
    // The memo saturates at 5, so some writes move the source but leave the
    // memo's value where it was.
    let level = Memo::new(move || if source.get() >= 5 { 1u32 } else { 0 });
    let runs = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&runs);
    let _effect = RenderEffect::new(move || {
        counter.set(counter.get() + 1);
        level.get();
    });
    assert_eq!(runs.get(), 1, "the first run happens at creation");

    set_count.set(7);
    reactive::flush();
    assert_eq!(runs.get(), 2, "a real change reaches the effect");

    set_count.set(8);
    reactive::flush();
    assert_eq!(
        runs.get(),
        2,
        "a write that leaves the memo's value equal reruns nothing"
    );
}

#[test]
fn owner_cleanup_stops_its_effects() {
    // This replaces two tests that pinned the old library's behavior, where
    // owner cleanup left a render effect running and only the handle could
    // stop it. Cleanup stopping effects is the documented behavior now.
    let _owner = setup();
    let (count, set_count) = signal_local(0u32);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);

    let owner = Owner::new();
    owner.with(|| {
        RenderEffect::new(move || recorder.borrow_mut().push(count.get()));
    });
    reactive::flush();
    assert_eq!(*seen.borrow(), vec![0]);

    owner.cleanup();
    set_count.set(1);
    reactive::flush();

    assert_eq!(
        *seen.borrow(),
        vec![0],
        "cleanup stops the effects the owner holds"
    );
}

#[test]
fn cleanup_stops_local_observers_before_callbacks() {
    let _root = setup();
    let source = RwSignal::new(0);
    let parent = Owner::new();
    let child = parent.child();
    let events = Rc::new(RefCell::new(Vec::new()));
    for (owner, run, cleanup, value) in [
        (&parent, "parent effect", "parent cleanup", 3),
        (&child, "child effect", "child cleanup", 2),
    ] {
        let events = events.clone();
        let input = source.clone();
        owner.with(|| {
            let runs = events.clone();
            let read = input.clone();
            drop(RenderEffect::new(move || {
                runs.borrow_mut().push((run, read.get()));
            }));
            let local = RwSignal::new(0);
            let memo = Memo::new(move || local.get() + input.get());
            let write = source.clone();
            Owner::on_cleanup(move || {
                events.borrow_mut().push((cleanup, value));
                write.set(value);
                reactive::flush();
                assert_eq!(memo.get(), 0);
            });
        });
    }
    source.set(1);
    parent.cleanup();
    parent.cleanup();
    source.set(4);
    assert!(!reactive::flush());
    assert_eq!(
        *events.borrow(),
        [
            ("parent effect", 0),
            ("child effect", 0),
            ("child cleanup", 2),
            ("parent effect", 2),
            ("parent cleanup", 3),
        ]
    );
}

#[test]
fn a_cleanup_panic_releases_the_tree_and_reaches_the_caller() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let _root = setup();
    let source = RwSignal::new(0);
    for failing in ["child", "parent", "both"] {
        let parent = Owner::new();
        let child = parent.child();
        let sibling = parent.child();
        let events = Rc::new(RefCell::new(Vec::new()));
        let runs = Rc::new(Cell::new(0));
        for (owner, name) in [
            (&parent, "parent"),
            (&child, "child"),
            (&sibling, "sibling"),
        ] {
            let events = events.clone();
            let runs = runs.clone();
            let read = source.clone();
            let write = source.clone();
            owner.with(|| {
                drop(RenderEffect::new(move || {
                    read.get();
                    runs.set(runs.get() + 1);
                }));
                let later = events.clone();
                Owner::on_cleanup(move || {
                    events.borrow_mut().push(name);
                    if name == "parent" {
                        write.set(2);
                        reactive::flush();
                    }
                    if name == failing || (failing == "both" && name != "sibling") {
                        std::panic::panic_any(name);
                    }
                });
                let again = owner.clone();
                Owner::on_cleanup(move || {
                    again.cleanup();
                    later.borrow_mut().push("later");
                });
            });
        }
        let panic = catch_unwind(AssertUnwindSafe(|| parent.cleanup())).unwrap_err();
        let first = if failing == "both" { "child" } else { failing };
        assert_eq!(panic.downcast_ref::<&str>(), Some(&first));
        parent.cleanup();
        source.set(1);
        assert!(!reactive::flush());
        assert_eq!(runs.get(), 3);
        assert_eq!(Rc::strong_count(&runs), 1);
        assert_eq!(Rc::strong_count(&events), 1);
        assert_eq!(
            *events.borrow(),
            ["child", "later", "sibling", "later", "parent", "later"]
        );
    }
}

#[test]
fn effects_created_after_cleanup_live_only_with_their_handles() {
    let source = RwSignal::new(0);
    let subscribe = |runs: &Rc<Cell<u32>>| {
        let read = source.clone();
        let runs = runs.clone();
        RenderEffect::new(move || {
            read.get();
            runs.set(runs.get() + 1);
        })
    };
    let live = Owner::new();
    let controls = Rc::new(Cell::new(0));
    let unowned = subscribe(&controls);
    live.with(|| drop(subscribe(&controls)));
    let stale = live.child();
    let runs = Rc::new(Cell::new(0));
    let first = stale.with(|| {
        stale.cleanup();
        subscribe(&runs)
    });
    let second = live.with(|| stale.with(|| subscribe(&runs)));
    source.set(1);
    assert!(reactive::flush());
    assert_eq!(runs.get(), 4);
    assert_eq!(controls.get(), 4);
    drop((first, second, stale));
    source.set(2);
    assert!(reactive::flush());
    assert_eq!(controls.get(), 6);
    assert_eq!(runs.get(), 4);
    assert_eq!(Rc::strong_count(&runs), 1);
    drop(unowned);
    live.cleanup();
    source.set(3);
    assert!(!reactive::flush());
}

#[test]
fn a_cleaned_owner_masks_the_outer_owner_and_discards_registrations() {
    let live = setup();
    let stale = live.child();
    let capture = Rc::new(());
    stale.with(|| {
        stale.cleanup();
        assert!(Owner::current().is_none());
        let held = capture.clone();
        Owner::on_cleanup(move || drop(held));
        reactive::provide_context(capture.clone());
        assert_eq!(Rc::strong_count(&capture), 1);
    });
    assert!(Owner::current().is_some());
    stale.with(|| assert!(Owner::current().is_none()));
    stale.set();
    assert!(Owner::current().is_none());
}

#[test]
fn a_cleanup_callback_cannot_reopen_its_owner() {
    let owner = setup();
    let source = RwSignal::new(0);
    let read = source.clone();
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    Owner::on_cleanup(move || {
        drop(RenderEffect::new(move || {
            read.get();
            seen.set(seen.get() + 1);
        }));
    });
    owner.cleanup();
    source.set(1);
    assert!(!reactive::flush());
    assert_eq!(runs.get(), 1);
    assert_eq!(Rc::strong_count(&runs), 1);
}

#[test]
fn children_created_after_cleanup_have_independent_wakes() {
    let owner = setup();
    let wakes = Rc::new(RefCell::new(Vec::new()));
    owner.cleanup();
    let first = owner.child();
    let second = owner.with(Owner::new);
    let bind = |child: &Owner, name| {
        let log = wakes.clone();
        child.set_wake_callback(move || log.borrow_mut().push(name));
        child.with(|| {
            let (input, write) = signal_local(0);
            drop(RenderEffect::new(move || input.get()));
            write
        })
    };
    let write_first = bind(&first, "first");
    let write_second = bind(&second, "second");
    let log = wakes.clone();
    owner.set_wake_callback(move || log.borrow_mut().push("cleaned"));
    write_first.set(1);
    assert_eq!(*wakes.borrow(), ["first"]);
    write_second.set(1);
    assert_eq!(*wakes.borrow(), ["first", "second"]);
    assert!(reactive::flush());
}

#[test]
fn releasing_a_parent_handle_in_a_child_effect_keeps_cleanup_child_first() {
    let parent = Owner::new();
    let child = parent.child();
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    parent.with(|| Owner::on_cleanup(move || log.borrow_mut().push("parent")));
    let log = events.clone();
    child.with(|| {
        drop(RenderEffect::new(move || parent.local_context::<u32>()));
        Owner::on_cleanup(move || log.borrow_mut().push("child"));
    });
    child.cleanup();
    assert_eq!(*events.borrow(), ["child", "parent"]);
}

#[test]
fn parent_callbacks_run_after_child_effect_captures_are_released() {
    let (input, write) = signal_local(0);
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    let unowned = RenderEffect::new(move || {
        input.get();
        seen.set(seen.get() + 1);
    });
    let parent = Owner::new();
    let child = parent.child();
    child.with(|| {
        drop(RenderEffect::new(move || {
            let _keep = &unowned;
        }));
    });
    parent.with(|| {
        Owner::on_cleanup(move || {
            write.set(1);
            reactive::flush();
        });
    });
    parent.cleanup();
    assert_eq!(runs.get(), 1);
}

#[test]
fn dropping_the_last_parent_does_not_wake_a_closing_child() {
    let (input, write) = signal_local(0);
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    let parent = Owner::new();
    let child = parent.child();
    parent.with(|| {
        Owner::on_cleanup(move || {
            write.set(1);
            reactive::flush();
        });
    });
    child.with(|| {
        drop(RenderEffect::new(move || parent.local_context::<u32>()));
        drop(RenderEffect::new(move || {
            input.get();
            seen.set(seen.get() + 1);
        }));
    });
    child.cleanup();
    assert_eq!(runs.get(), 1);
}

#[test]
fn dropping_the_last_root_in_a_grandchild_respects_each_cleanup() {
    let root = Owner::new();
    let middle = root.child();
    let leaf = middle.child();
    let events = Rc::new(RefCell::new(Vec::new()));
    for (owner, name) in [(&root, "root"), (&middle, "middle"), (&leaf, "leaf")] {
        let log = events.clone();
        owner.with(|| Owner::on_cleanup(move || log.borrow_mut().push(name)));
    }
    leaf.with(|| drop(RenderEffect::new(move || root.local_context::<u32>())));
    middle.cleanup();
    assert_eq!(*events.borrow(), ["leaf", "middle", "root"]);
}

#[test]
fn a_sibling_cleanup_triggered_by_an_effect_drop_can_unwind() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let parent = Owner::new();
    let first = parent.child();
    let sibling = parent.child();
    sibling.with(|| Owner::on_cleanup(|| panic!("sibling cleanup")));
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    first.with(|| {
        drop(RenderEffect::new(move || sibling.local_context::<u32>()));
        drop(RenderEffect::new(move || seen.set(seen.get() + 1)));
    });
    let panic = catch_unwind(AssertUnwindSafe(|| parent.cleanup())).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"sibling cleanup"));
    assert_eq!(Rc::strong_count(&runs), 1);
}

#[test]
fn replacing_context_can_release_a_child_and_its_last_parent_handle() {
    let (input, write) = signal_local(0);
    let parent = setup();
    let child = parent.child();
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    drop(RenderEffect::new(move || {
        input.get();
        log.borrow_mut().push("run");
    }));
    let log = events.clone();
    Owner::on_cleanup(move || log.borrow_mut().push("parent"));
    let log = events.clone();
    child.with(|| {
        Owner::on_cleanup(move || {
            log.borrow_mut().push("child");
            drop(parent);
            assert!(matches!(use_context::<Option<Owner>>(), Some(None)));
            provide_context(1u32);
        });
    });
    provide_context(Some(child));
    provide_context(None::<Owner>);
    write.set(1);
    assert!(!reactive::flush());
    assert_eq!(*events.borrow(), ["run", "child", "parent"]);
    assert_eq!(Rc::strong_count(&events), 1);
}

#[test]
fn cloning_context_can_release_the_last_owner_handle() {
    struct Release(RefCell<Option<Owner>>);

    impl Clone for Release {
        fn clone(&self) -> Self {
            self.0.take();
            Self(RefCell::new(None))
        }
    }

    let owner = setup();
    let cleaned = Rc::new(Cell::new(false));
    let done = cleaned.clone();
    Owner::on_cleanup(move || done.set(true));
    provide_context(Release(RefCell::new(Some(owner))));
    assert!(use_context::<Release>().is_some());
    assert!(cleaned.get());
}

fn check_in_subprocess(name: &str, check: fn()) {
    const CHILD: &str = "SMUDGE_CLEANUP_CHILD";
    if std::env::var(CHILD).as_deref() == Ok(name) {
        check();
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, name)
        .output()
        .expect("run child process");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
fn thread_exit_releases_an_effect_held_by_an_unowned_memo() {
    check_in_subprocess(
        "thread_exit_releases_an_effect_held_by_an_unowned_memo",
        || {
            use std::sync::Arc;
            use std::sync::atomic::{AtomicUsize, Ordering};

            let (effect_releases, memo_releases) = std::thread::spawn(|| {
                let effect_releases = Arc::new(AtomicUsize::new(0));
                let memo_releases = Arc::new(AtomicUsize::new(0));
                let marker = |count: &Arc<AtomicUsize>| {
                    let count = count.clone();
                    OnDrop(Some(move || {
                        count.fetch_add(1, Ordering::Relaxed);
                    }))
                };

                let owner = Owner::new();
                owner.cleanup();
                owner.with(|| {
                    let effect_marker = marker(&effect_releases);
                    let effect = RenderEffect::new(move || {
                        let _held = &effect_marker;
                    });
                    let memo_marker = marker(&memo_releases);
                    drop(Memo::new(move || {
                        let _held = (&effect, &memo_marker);
                    }));
                });
                assert_eq!(effect_releases.load(Ordering::Relaxed), 0);
                assert_eq!(memo_releases.load(Ordering::Relaxed), 0);
                (effect_releases, memo_releases)
            })
            .join()
            .expect("reactive thread exited normally");
            assert_eq!(effect_releases.load(Ordering::Relaxed), 1);
            assert_eq!(memo_releases.load(Ordering::Relaxed), 1);
        },
    );
}

#[test]
fn a_retired_wake_callback_releases_its_effect_without_reentering_flush() {
    let (source, write) = signal_local(0);
    let stale = Owner::new();
    stale.cleanup();
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    let effect = stale.with(|| {
        RenderEffect::new(move || {
            source.get();
            seen.set(seen.get() + 1);
        })
    });
    let root = Owner::root();
    root.set_wake_callback(move || {
        let _held = &effect;
    });
    root.with(|| {
        let (input, wake) = signal_local(0);
        drop(RenderEffect::new(move || input.get()));
        wake.set(1);
    });
    drop(root);
    reactive::flush();
    write.set(1);
    assert!(!reactive::flush());
    assert_eq!(runs.get(), 1);
    assert_eq!(Rc::strong_count(&runs), 1);
}

#[test]
fn an_automatic_cleanup_panic_during_unwind_preserves_the_first_panic() {
    check_in_subprocess(
        "an_automatic_cleanup_panic_during_unwind_preserves_the_first_panic",
        || {
            use std::panic::{AssertUnwindSafe, catch_unwind};

            let parent = Owner::new();
            let first = parent.child();
            let sibling = parent.child();
            let events = Rc::new(RefCell::new(Vec::new()));
            let log = events.clone();
            sibling.with(|| {
                Owner::on_cleanup(move || {
                    log.borrow_mut().push("sibling");
                    panic!("second");
                });
            });
            first.with(|| {
                Owner::on_cleanup(move || {
                    let _held = sibling;
                    panic!("first");
                });
            });
            let log = events.clone();
            parent.with(|| Owner::on_cleanup(move || log.borrow_mut().push("parent")));
            let panic = catch_unwind(AssertUnwindSafe(|| parent.cleanup())).unwrap_err();
            assert_eq!(panic.downcast_ref::<&str>(), Some(&"first"));
            assert_eq!(*events.borrow(), ["sibling", "parent"]);
        },
    );
}

struct OnDrop<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        if let Some(action) = self.0.take() {
            action();
        }
    }
}

#[test]
fn releasing_an_effect_body_can_flush_after_all_local_nodes_disconnect() {
    let owner = Owner::root();
    let (read, write) = signal_local(0);
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    let events = Rc::new(RefCell::new(Vec::new()));
    owner.with(|| {
        let log = events.clone();
        let release = OnDrop(Some(move || {
            log.borrow_mut().push("first");
            write.set(1);
            reactive::flush();
        }));
        drop(RenderEffect::new(move || {
            let _held = &release;
        }));
        let log = events.clone();
        let second = OnDrop(Some(move || log.borrow_mut().push("second")));
        drop(RenderEffect::new(move || {
            let _held = &second;
            read.get();
            seen.set(seen.get() + 1);
        }));
        let log = events.clone();
        Owner::on_cleanup(move || log.borrow_mut().push("cleanup"));
    });
    owner.cleanup();
    assert_eq!(runs.get(), 1);
    assert_eq!(*events.borrow(), ["first", "second", "cleanup"]);
}

#[test]
fn independent_context_drops_finish_and_propagate_the_first_panic() {
    check_in_subprocess(
        "independent_context_drops_finish_and_propagate_the_first_panic",
        || {
            let owner = setup();
            let events = Rc::new(RefCell::new(Vec::new()));
            let log = events.clone();
            provide_context(OnDrop(Some(move || {
                log.borrow_mut().push(1);
                panic!("first");
            })));
            let log = events.clone();
            provide_context(OnDrop(Some(move || {
                log.borrow_mut().push(2);
                panic!("second");
            })));
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| owner.cleanup()))
                .unwrap_err();
            assert_eq!(panic.downcast_ref::<&str>(), Some(&"first"));
            assert_eq!(*events.borrow(), [1, 2]);
        },
    );
}

#[test]
fn retaining_an_ancestor_after_its_last_drop_does_not_cancel_cleanup() {
    let (read, write) = signal_local(0);
    let parent = setup();
    let child = parent.child();
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    drop(RenderEffect::new(move || {
        read.get();
        seen.set(seen.get() + 1);
    }));
    let saved = Rc::new(RefCell::new(None));
    let save = saved.clone();
    child.with(|| {
        drop(RenderEffect::new(move || parent.local_context::<u32>()));
        Owner::on_cleanup(move || {
            save.replace(Owner::current());
        });
    });
    child.cleanup();
    assert!(saved.borrow().is_some());
    write.set(1);
    reactive::flush();
    assert_eq!(runs.get(), 1);
}

#[test]
fn releasing_a_memo_in_a_read_callback_tracks_reads_in_the_enclosing_effect() {
    let owner = Owner::root();
    let (source, write) = signal_local(0);
    let memo = owner.with(|| {
        let capture = OnDrop(Some(move || {
            source.get();
        }));
        Memo::new(move || {
            let _held = &capture;
        })
    });
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    let _effect = RenderEffect::new(move || {
        memo.read(|_| owner.cleanup());
        seen.set(seen.get() + 1);
    });
    write.set(1);
    assert!(reactive::flush());
    assert_eq!(runs.get(), 2);
}

#[test]
fn automatic_root_cleanup_waits_even_if_a_callback_cleans_the_middle_owner() {
    let root = Owner::root();
    let middle = root.child();
    let leaf = middle.child();
    let events = Rc::new(RefCell::new(Vec::new()));
    for (owner, name) in [(&root, "root"), (&middle, "middle")] {
        let log = events.clone();
        owner.with(|| Owner::on_cleanup(move || log.borrow_mut().push(name)));
    }
    let log = events.clone();
    leaf.with(|| {
        Owner::on_cleanup(move || {
            middle.cleanup();
            drop(middle);
            drop(root);
        });
        Owner::on_cleanup(move || log.borrow_mut().push("leaf"));
    });
    leaf.cleanup();
    assert_eq!(*events.borrow(), ["leaf", "middle", "root"]);
}

#[test]
fn reentrant_cleanup_drains_requests_across_roots_in_order_after_a_panic() {
    let outer = Owner::root();
    let first = Owner::root();
    let second = Owner::root();
    let third = Owner::root();
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    third.with(|| Owner::on_cleanup(move || log.borrow_mut().push("third")));
    let log = events.clone();
    first.with(|| {
        Owner::on_cleanup(move || {
            log.borrow_mut().push("first");
            drop(third);
            panic!("queued");
        })
    });
    let log = events.clone();
    second.with(|| Owner::on_cleanup(move || log.borrow_mut().push("second")));
    let log = events.clone();
    outer.with(|| {
        Owner::on_cleanup(move || {
            first.cleanup();
            first.cleanup();
            drop(second);
            log.borrow_mut().push("outer");
            panic!("outer");
        })
    });
    let panic =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| outer.cleanup())).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"outer"));
    assert_eq!(*events.borrow(), ["outer", "first", "second", "third"]);
}

#[derive(Clone)]
struct Published {
    value: i32,
    fail_on_drop: Rc<Cell<bool>>,
}

impl PartialEq for Published {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Drop for Published {
    fn drop(&mut self) {
        if self.value == 0 && self.fail_on_drop.replace(false) {
            panic!("old value");
        }
    }
}

#[test]
fn replacement_publishes_a_signal_before_its_old_value_drops() {
    let fail = Rc::new(Cell::new(false));
    let value = |value| Published {
        value,
        fail_on_drop: fail.clone(),
    };
    let signal = RwSignal::new(value(0));
    let read = signal.clone();
    let seen = Rc::new(Cell::new(0));
    let latest = seen.clone();
    let _effect = RenderEffect::new(move || latest.set(read.with(|v| v.value)));
    fail.set(true);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| signal.set(value(1)))).is_err()
    );
    reactive::flush();
    assert_eq!(seen.get(), 1);
}

#[test]
fn replacement_publishes_a_memo_before_its_old_value_drops() {
    let (read, write) = signal_local(0);
    let fail = Rc::new(Cell::new(false));
    let armed = fail.clone();
    let memo = Memo::new(move || Published {
        value: read.get(),
        fail_on_drop: armed.clone(),
    });
    let seen = Rc::new(Cell::new(0));
    let latest = seen.clone();
    let _effect = RenderEffect::new(move || latest.set(memo.with(|v| v.value)));
    fail.set(true);
    write.set(1);
    assert!(std::panic::catch_unwind(reactive::flush).is_err());
    reactive::flush();
    assert_eq!(seen.get(), 1);
}

#[test]
fn a_retired_wake_panic_still_delivers_the_next_roots_redraw() {
    let first = Owner::root();
    let second = Owner::root();
    let write = RwSignal::new(0);
    let wakes = Rc::new(Cell::new(0));
    for owner in [&first, &second] {
        let read = write.clone();
        owner.with(|| drop(RenderEffect::new(move || read.get())));
    }
    let captured = OnDrop(Some(|| panic!("retired wake")));
    let replace = first.clone();
    first.set_wake_callback(move || {
        let _held = &captured;
        replace.set_wake_callback(|| ());
    });
    let seen = wakes.clone();
    second.set_wake_callback(move || seen.set(seen.get() + 1));
    let panic =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write.set(1))).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"retired wake"));
    assert_eq!(wakes.get(), 1);
}

#[test]
fn propagating_the_first_cleanup_panic_releases_a_later_payload() {
    let root = Owner::root();
    let child = root.child();
    let captured = std::sync::Arc::new(());
    let released = std::sync::Arc::downgrade(&captured);
    child.with(|| Owner::on_cleanup(|| panic!("child")));
    root.with(|| Owner::on_cleanup(move || std::panic::panic_any(captured)));
    let panic =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| root.cleanup())).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"child"));
    assert!(released.upgrade().is_none());
}

#[test]
fn cleanup_that_flushes_an_active_effect_preserves_its_pending_run() {
    let (read, write) = signal_local(0);
    let owner = Owner::root();
    let change = write.clone();
    owner.with(|| {
        Owner::on_cleanup(move || {
            change.set(1);
            reactive::flush();
        })
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let effect = RenderEffect::new(move || {
        log.borrow_mut().push(read.get());
        owner.cleanup();
    });
    assert!(reactive::flush());
    write.set(2);
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), [0, 1, 2]);
    drop(effect);
}

#[test]
fn catching_a_callback_panic_during_unwind_leaves_the_cleanup_queue_usable() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let parent = Owner::root();
    let child = parent.child();
    child.with(|| Owner::on_cleanup(|| panic!("child")));
    let log = events.clone();
    parent.with(|| Owner::on_cleanup(move || log.borrow_mut().push("parent")));
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = OnDrop(Some(|| {
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parent.cleanup()))
                .unwrap_err();
            assert_eq!(panic.downcast_ref::<&str>(), Some(&"child"));
        }));
        panic!("outer");
    }))
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"outer"));
    let fresh = Owner::root();
    let log = events.clone();
    fresh.with(|| Owner::on_cleanup(move || log.borrow_mut().push("fresh")));
    fresh.cleanup();
    assert_eq!(*events.borrow(), ["parent", "fresh"]);
}

#[test]
fn a_memo_read_can_finish_using_its_value_after_a_nested_cleanup() {
    let owner = Owner::root();
    let (input, write) = signal_local(0);
    owner.with(|| {
        Owner::on_cleanup(move || {
            write.set(1);
            reactive::flush();
        })
    });
    let memo = Memo::new(move || input.get());
    let seen = Rc::new(Cell::new(0));
    let log = seen.clone();
    let read = memo.clone();
    let _effect = RenderEffect::new(move || log.set(read.get()));
    let original = memo.read(|value| {
        owner.cleanup();
        *value
    });
    assert_eq!(original, 0);
    assert_eq!(seen.get(), 1);
    assert_eq!(memo.get(), 1);
}

#[test]
fn a_nested_flush_in_a_wake_still_requests_the_other_roots_frame() {
    let first = Owner::root();
    let second = Owner::root();
    let signal = RwSignal::new(0);
    for root in [&first, &second] {
        let read = signal.clone();
        root.with(|| drop(RenderEffect::new(move || read.get())));
    }
    let redraws = Rc::new(Cell::new(0));
    let seen = redraws.clone();
    first.set_wake_callback(|| {
        reactive::flush();
    });
    second.set_wake_callback(move || seen.set(seen.get() + 1));
    signal.set(1);
    assert_eq!(redraws.get(), 1);
}

#[test]
fn a_failed_initial_effect_does_not_reschedule_itself_before_disposal() {
    let (read, write) = signal_local(false);
    reactive::set_wake_callback(|| {
        reactive::flush();
    });
    let runs = Rc::new(Cell::new(0));
    let seen = runs.clone();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        drop(RenderEffect::new(move || {
            seen.set(seen.get() + 1);
            if !read.get() {
                write.set(true);
                panic!("initial");
            }
        }));
    }))
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"initial"));
    assert_eq!(runs.get(), 1);
}

#[test]
fn a_memo_clone_panic_retries_delivery_on_an_equal_result() {
    struct Parity(i32, Rc<Cell<bool>>);
    impl PartialEq for Parity {
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    impl Clone for Parity {
        fn clone(&self) -> Self {
            if self.1.replace(false) {
                panic!("clone");
            }
            Self(self.0, self.1.clone())
        }
    }
    let fail = Rc::new(Cell::new(false));
    let arm = fail.clone();
    let (read, write) = signal_local(0);
    let memo = Memo::new(move || Parity(read.get() % 2, arm.clone()));
    let display = Rc::new(Cell::new(0));
    let seen = display.clone();
    let _effect = RenderEffect::new(move || seen.set(memo.get().0));
    fail.set(true);
    write.set(1);
    assert!(std::panic::catch_unwind(reactive::flush).is_err());
    write.set(3);
    reactive::flush();
    assert_eq!(display.get(), 1);
}

#[test]
fn a_signal_clone_panic_retries_delivery_on_an_equal_memo_wake() {
    struct Value(i32, Rc<Cell<bool>>);
    impl Clone for Value {
        fn clone(&self) -> Self {
            if self.1.replace(false) {
                panic!("clone");
            }
            Self(self.0, self.1.clone())
        }
    }
    let (parity, wake) = signal_local(0);
    let parity = Memo::new(move || parity.get() % 2);
    let fail = Rc::new(Cell::new(false));
    let (read, write) = signal_local(Value(0, fail.clone()));
    let display = Rc::new(Cell::new(0));
    let seen = display.clone();
    let _effect = RenderEffect::new(move || {
        parity.get();
        seen.set(read.get().0)
    });
    fail.set(true);
    write.set(Value(1, fail));
    assert!(std::panic::catch_unwind(reactive::flush).is_err());
    wake.set(2);
    reactive::flush();
    assert_eq!(display.get(), 1);
}

#[test]
fn an_interrupted_update_publishes_the_current_value_before_propagating() {
    let owner = Owner::root();
    let input = RwSignal::new(Some(OnDrop(Some(|| panic!("mutated")))));
    let read = input.clone();
    let present = Memo::new(move || read.with(Option::is_some));
    let display = Rc::new(Cell::new(true));
    let seen = display.clone();
    let memo = present.clone();
    owner.with(|| drop(RenderEffect::new(move || seen.set(memo.get()))));
    owner.set_wake_callback(|| panic!("wake"));
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        input.update(|value| drop(value.take()));
    }))
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"mutated"));
    assert!(!present.get());
    reactive::flush();
    assert!(!display.get());
}

#[test]
fn disposing_a_source_during_an_interrupted_read_preserves_the_readers_retry() {
    let source = Owner::root();
    let value = source.with(|| RwSignal::new(0));
    let (parity, wake) = signal_local(0);
    let parity = Memo::new(move || parity.get() % 2);
    let display = Rc::new(Cell::new(0));
    let seen = display.clone();
    let fail = Cell::new(true);
    let _effect = RenderEffect::new(move || {
        let current = parity.get();
        value.with(|_| {
            if current == 1 && fail.replace(false) {
                source.cleanup();
                panic!("delivery");
            }
        });
        seen.set(current);
    });
    wake.set(1);
    assert!(std::panic::catch_unwind(reactive::flush).is_err());
    wake.set(3);
    reactive::flush();
    assert_eq!(display.get(), 1);
}

#[test]
fn an_effect_that_recovers_a_read_does_not_repeat_on_an_equal_wake() {
    struct Value(Cell<bool>);
    impl Clone for Value {
        fn clone(&self) -> Self {
            if self.0.replace(false) {
                panic!("clone");
            }
            Self(Cell::new(false))
        }
    }
    let value = RwSignal::new(Value(Cell::new(true)));
    let (input, write) = signal_local(0);
    let parity = Memo::new(move || input.get() % 2);
    let deliveries = Rc::new(Cell::new(0));
    let count = deliveries.clone();
    let _effect = RenderEffect::new(move || {
        parity.get();
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| value.get())).is_err() {
            value.get();
        }
        count.set(count.get() + 1);
    });
    write.set(2);
    reactive::flush();
    assert_eq!(deliveries.get(), 1);
}

#[test]
fn dropping_the_owner_stops_its_effects() {
    let _owner = setup();
    let (count, set_count) = signal_local(0u32);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);

    let owner = Owner::new();
    owner.with(|| {
        RenderEffect::new(move || recorder.borrow_mut().push(count.get()));
    });
    reactive::flush();
    assert_eq!(*seen.borrow(), vec![0]);

    drop(owner);
    set_count.set(1);
    reactive::flush();

    assert_eq!(
        *seen.borrow(),
        vec![0],
        "dropping the last owner handle cleans the owner up"
    );
}

#[test]
fn dropping_the_handle_disposes_an_unowned_effect() {
    // An effect created with no current owner is owned by its handle, which
    // is the behavior the old handle-dropping workaround provided.
    reactive::init();
    let (count, set_count) = signal_local(0u32);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);
    let effect = RenderEffect::new(move || recorder.borrow_mut().push(count.get()));
    assert_eq!(*seen.borrow(), vec![0]);

    drop(effect);
    set_count.set(1);
    reactive::flush();

    assert_eq!(
        *seen.borrow(),
        vec![0],
        "dropping the handle of an unowned effect disposes it"
    );
}

#[test]
fn signal_local_holds_a_non_send_value() {
    let _owner = setup();
    let (shared, set_shared) = signal_local(Rc::new(RefCell::new(0u32)));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);
    let _effect = RenderEffect::new(move || recorder.borrow_mut().push(*shared.get().borrow()));

    set_shared.update(|value| *value.borrow_mut() += 1);
    reactive::flush();

    assert_eq!(*seen.borrow(), vec![0, 1]);
}

#[test]
fn write_from_effect_is_flushed_in_the_same_call() {
    let _owner = setup();
    let (trigger, set_trigger) = signal_local(0u32);
    let (target, set_target) = signal_local(0u32);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);

    let _downstream = RenderEffect::new(move || recorder.borrow_mut().push(target.get()));
    let _upstream = RenderEffect::new(move || {
        if trigger.get() == 1 {
            set_target.set(7);
        }
    });

    set_trigger.set(1);
    reactive::flush();

    assert_eq!(
        *seen.borrow(),
        vec![0, 7],
        "the write made during the flush is picked up by the same call"
    );
}

#[test]
fn threads_run_independent_runtimes() {
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..2u32)
            .map(|index| {
                scope.spawn(move || {
                    reactive::init();
                    let owner = Owner::new();
                    owner.set();

                    let (value, set_value) = signal_local(0u32);
                    let seen = Rc::new(RefCell::new(Vec::new()));
                    let recorder = Rc::clone(&seen);
                    let _effect =
                        RenderEffect::new(move || recorder.borrow_mut().push(value.get()));

                    set_value.set(index + 1);
                    reactive::flush();

                    seen.borrow().clone()
                })
            })
            .collect();

        handles
            .into_iter()
            .map(|handle| handle.join().expect("worker thread finishes"))
            .collect::<Vec<_>>()
    });

    assert_eq!(results, vec![vec![0, 1], vec![0, 2]]);
}

#[test]
fn write_outside_flush_requests_one_redraw() {
    let _owner = setup();
    let redraws = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&redraws);
    reactive::set_wake_callback(move || counter.set(counter.get() + 1));

    let (first, set_first) = signal_local(0u32);
    let (second, set_second) = signal_local(0u32);
    let _first_effect = RenderEffect::new(move || first.get());
    let _second_effect = RenderEffect::new(move || second.get());
    reactive::flush();
    assert_eq!(redraws.get(), 0, "a flush is not a wake");

    set_first.set(1);
    assert_eq!(
        redraws.get(),
        1,
        "the first write after a flush asks for one"
    );

    set_second.set(1);
    assert_eq!(
        redraws.get(),
        1,
        "a second effect woken in the same frame asks for nothing"
    );

    reactive::flush();
    set_first.set(2);
    assert_eq!(
        redraws.get(),
        2,
        "the next write after a flush asks for a redraw again"
    );
}

#[test]
fn flush_reports_no_work_when_nothing_was_woken() {
    let _owner = setup();
    let (count, _set_count) = signal_local(0u32);
    let _effect = RenderEffect::new(move || count.get());

    // The first run of an effect happens at creation, so the first flush has
    // nothing woken. The old runtime deferred the first run to the flush.
    assert!(!reactive::flush(), "the creation run is not a flush");
    assert!(
        !reactive::flush(),
        "a flush with nothing woken runs no effect"
    );
}

#[test]
fn flush_inside_a_running_flush_does_nothing() {
    let _owner = setup();
    let (trigger, set_trigger) = signal_local(0u32);
    let nested = Rc::new(Cell::new(None));
    let runs = Rc::new(Cell::new(0u32));
    let recorder = Rc::clone(&nested);
    let counter = Rc::clone(&runs);

    let _effect = RenderEffect::new(move || {
        trigger.get();
        counter.set(counter.get() + 1);
        recorder.set(Some(reactive::flush()));
    });
    assert_eq!(runs.get(), 1, "the creation run happens outside any flush");

    set_trigger.set(1);
    reactive::flush();

    assert_eq!(runs.get(), 2, "the write ran the effect inside the flush");
    assert_eq!(
        nested.get(),
        Some(false),
        "a flush called from inside a running flush does nothing"
    );
}

#[test]
fn a_memo_panic_keeps_the_effect_and_later_work_queued() {
    let _owner = setup();
    let wakes = Rc::new(Cell::new(0));
    let counter = Rc::clone(&wakes);
    reactive::set_wake_callback(move || counter.set(counter.get() + 1));

    let (input, write) = signal_local(0);
    let limited = Memo::new(move || match input.get() {
        1 => panic!("invalid input"),
        n => n.min(2),
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);
    let _effect = RenderEffect::new(move || recorder.borrow_mut().push(limited.get()));

    let (other, set_other) = signal_local(0);
    let siblings = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&siblings);
    let _sibling = RenderEffect::new(move || recorder.borrow_mut().push(other.get()));

    write.set(1);
    set_other.set(9);
    let panic = std::panic::catch_unwind(reactive::flush).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"invalid input"));
    assert_eq!(*seen.borrow(), [0]);
    assert_eq!(*siblings.borrow(), [0]);
    assert_eq!(wakes.get(), 1);

    write.set(2);
    write.set(2);
    assert_eq!(wakes.get(), 2);
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), [0, 2]);
    assert_eq!(*siblings.borrow(), [0, 9]);
    assert!(!reactive::flush());

    write.set(1);
    let panic = std::panic::catch_unwind(reactive::flush).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"invalid input"));
    write.set(3);
    assert_eq!(wakes.get(), 4);
    assert!(!reactive::flush());
    assert_eq!(*seen.borrow(), [0, 2]);
}

#[test]
fn nested_memo_panics_allow_fresh_wakes_and_branch_changes() {
    let _owner = setup();
    let wakes = Rc::new(Cell::new(0));
    let counter = Rc::clone(&wakes);
    reactive::set_wake_callback(move || counter.set(counter.get() + 1));

    let (input, write) = signal_local(0);
    let checked = Memo::new(move || match input.get() {
        1 => panic!("invalid input"),
        n => n,
    });
    let doubled = Memo::new(move || checked.get() * 2);
    let (active, set_active) = signal_local(true);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);
    let _effect = RenderEffect::new(move || {
        let value = active.get().then(|| doubled.get());
        recorder.borrow_mut().push(value);
    });

    for expected in 1..=2 {
        write.set(1);
        assert_eq!(wakes.get(), expected);
        let panic = std::panic::catch_unwind(reactive::flush).unwrap_err();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"invalid input"));
    }
    write.set(2);
    assert_eq!(wakes.get(), 3);
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), [Some(0), Some(4)]);

    write.set(1);
    assert!(std::panic::catch_unwind(reactive::flush).is_err());
    set_active.set(false);
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), [Some(0), Some(4), None]);
    write.set(3);
    assert_eq!(wakes.get(), 5);
    assert!(!reactive::flush());
    set_active.set(true);
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), [Some(0), Some(4), None, Some(6)]);
    assert!(!reactive::flush());
}

#[test]
fn a_memo_panic_in_a_new_branch_keeps_the_nested_read_tracked() {
    let _owner = setup();
    let wakes = Rc::new(Cell::new(0));
    let counter = wakes.clone();
    reactive::set_wake_callback(move || counter.set(counter.get() + 1));
    let (active, select) = signal_local(false);
    let (input, write) = signal_local(0);
    let checked = Memo::new(move || match input.get() {
        1 => panic!("invalid input"),
        n => n,
    });
    let selected = Memo::new(move || active.get().then(|| checked.get()));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);
    let _effect = RenderEffect::new(move || recorder.borrow_mut().push(selected.get()));

    write.set(1);
    select.set(true);
    let panic = std::panic::catch_unwind(reactive::flush).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"invalid input"));
    assert_eq!(wakes.get(), 1);
    write.set(0);
    assert_eq!(wakes.get(), 2);
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), [None, Some(0)]);
    select.set(false);
    assert!(reactive::flush());
    write.set(1);
    assert!(!reactive::flush());
    assert_eq!(*seen.borrow(), [None, Some(0), None]);
}

#[test]
fn a_memo_panic_in_an_effect_body_preserves_only_tracked_reads() {
    for tracked in [false, true] {
        let _owner = setup();
        let (active, select) = signal_local(false);
        let (input, write) = signal_local(0);
        let checked = Memo::new(move || match input.get() {
            1 => panic!("invalid input"),
            n => n,
        });
        let seen = Rc::new(Cell::new(None));
        let recorder = Rc::clone(&seen);
        let _effect = RenderEffect::new(move || {
            if active.get() {
                let value = if tracked {
                    checked.get()
                } else {
                    checked.read(|n| *n)
                };
                recorder.set(Some(value));
            }
        });

        write.set(1);
        select.set(true);
        let panic = std::panic::catch_unwind(reactive::flush).unwrap_err();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"invalid input"));
        assert!(!reactive::flush());
        write.set(0);
        assert_eq!(reactive::flush(), tracked);
        assert_eq!(seen.get(), tracked.then_some(0));
        assert!(!reactive::flush());
    }
}

#[test]
fn a_failed_first_memo_computation_releases_its_captures() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    for owned in [false, true] {
        let _owner = owned.then(setup);
        let (input, write) = signal_local(0);
        let checked = Memo::new(move || match input.get() {
            1 => panic!("invalid input"),
            n => n,
        });
        let captures = Rc::new(());
        for _ in 0..8 {
            write.set(1);
            let captured = captures.clone();
            let read = checked.clone();
            let failed = catch_unwind(AssertUnwindSafe(|| {
                Memo::new(move || (Rc::clone(&captured), read.get()))
            }));
            assert!(failed.is_err());
            write.set(0);
            assert_eq!(checked.get(), 0);
            assert_eq!(Rc::strong_count(&captures), 1);
        }
    }
}

#[test]
fn an_interrupted_check_waits_behind_other_work_and_retries_the_invalid_memo() {
    let _owner = setup();
    let (input, write) = signal_local(0);
    let checked = Memo::new(move || match input.get() {
        1 => panic!("invalid input"),
        n => n,
    });
    let (extra, add) = signal_local(0);
    let sum = Rc::new(Cell::new(0));
    let record = sum.clone();
    let _first = RenderEffect::new(move || record.set(checked.get() + extra.get()));
    let (other, update) = signal_local(0);
    let sibling = Rc::new(Cell::new(0));
    let record = sibling.clone();
    let _second = RenderEffect::new(move || record.set(other.get()));

    write.set(1);
    add.set(7);
    update.set(9);
    for expected in [0, 9] {
        let panic = std::panic::catch_unwind(reactive::flush).unwrap_err();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"invalid input"));
        assert_eq!(sibling.get(), expected);
        assert_eq!(sum.get(), 0);
    }
    write.set(0);
    assert!(reactive::flush());
    assert_eq!(sum.get(), 7);
    assert!(!reactive::flush());
}

#[test]
fn an_effect_panic_keeps_a_wake_from_its_own_write() {
    let _owner = setup();
    let (input, write) = signal_local(0);
    let set = write.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    let _effect = RenderEffect::new(move || {
        let value = input.get();
        record.borrow_mut().push(value);
        if value == 1 {
            set.set(2);
            panic!("after write");
        }
    });

    write.set(1);
    let panic = std::panic::catch_unwind(reactive::flush).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"after write"));
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), [0, 1, 2]);
    assert!(!reactive::flush());
}

#[test]
fn panicking_effect_does_not_stop_later_redraw_requests() {
    let _owner = setup();
    let redraws = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&redraws);
    reactive::set_wake_callback(move || counter.set(counter.get() + 1));

    let (failing, set_failing) = signal_local(0u32);
    let _failing_effect = RenderEffect::new(move || {
        assert_eq!(failing.get(), 0, "the effect fails once its value changes");
    });
    let (healthy, set_healthy) = signal_local(0u32);
    let _healthy_effect = RenderEffect::new(move || healthy.get());
    reactive::flush();

    set_failing.set(1);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(reactive::flush));
    assert!(
        unwound.is_err(),
        "the failing effect panics inside the flush"
    );
    let before = redraws.get();

    set_healthy.set(1);
    assert_eq!(
        redraws.get(),
        before + 1,
        "a write after the unwound flush asks for a redraw"
    );
}

#[test]
fn effects_queued_behind_a_panicking_effect_run_in_the_next_flush() {
    let _owner = setup();
    let redraws = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&redraws);
    reactive::set_wake_callback(move || counter.set(counter.get() + 1));

    let (trigger, set_trigger) = signal_local(0u32);
    let (relay, set_relay) = signal_local(0u32);
    let set_in_effect = set_relay.clone();
    let _failing = RenderEffect::new(move || {
        if trigger.get() > 0 {
            set_in_effect.set(1);
            panic!("the effect fails after its write");
        }
    });
    let seen = Rc::new(Cell::new(0u32));
    let recorder = Rc::clone(&seen);
    let _reader = RenderEffect::new(move || recorder.set(relay.get()));

    set_trigger.set(1);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(reactive::flush));
    assert!(unwound.is_err(), "the first effect panics inside the flush");
    assert_eq!(seen.get(), 0, "the panic came before the reader ran");
    reactive::flush();
    assert_eq!(seen.get(), 1, "the reader ran in the next flush");

    set_trigger.set(2);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(reactive::flush));
    assert!(unwound.is_err(), "the first effect panics again");
    let before = redraws.get();
    set_relay.set(2);
    assert_eq!(
        redraws.get(),
        before + 1,
        "a write to an effect the unwound flush left queued asks for a redraw"
    );
    reactive::flush();
    assert_eq!(seen.get(), 2);
}

#[test]
fn panicking_effect_runs_again_on_the_next_write() {
    let _owner = setup();
    let (count, set_count) = signal_local(0u32);
    let runs = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&runs);
    let _effect = RenderEffect::new(move || {
        counter.set(counter.get() + 1);
        let value = count.get();
        assert_eq!(value, 0, "the effect fails once its value changes");
    });
    assert_eq!(runs.get(), 1, "the creation run happens");

    set_count.set(1);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(reactive::flush));
    assert!(unwound.is_err(), "the effect panics inside the flush");
    assert_eq!(runs.get(), 2, "the write reached the effect");

    set_count.set(2);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(reactive::flush));
    assert!(
        unwound.is_err(),
        "the effect stays subscribed, so the next write runs it again"
    );
    assert_eq!(runs.get(), 3);
}

#[test]
fn wake_during_flush_does_not_request_a_redraw() {
    let _owner = setup();
    let redraws = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&redraws);
    reactive::set_wake_callback(move || counter.set(counter.get() + 1));

    let (armed, set_armed) = signal_local(false);
    let (target, set_target) = signal_local(0u32);
    let set_in_effect = set_target.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Rc::clone(&seen);
    let _downstream = RenderEffect::new(move || recorder.borrow_mut().push(target.get()));
    let _upstream = RenderEffect::new(move || {
        if armed.get() {
            set_in_effect.set(1);
        }
    });
    reactive::flush();
    assert_eq!(redraws.get(), 0, "a flush is not a wake");

    // The write that arms the effect asks for the redraw. The write the effect
    // makes while that flush runs asks for nothing, because the flush applies
    // it itself.
    set_armed.set(true);
    assert_eq!(redraws.get(), 1, "the write outside the flush asks for one");
    reactive::flush();

    assert_eq!(*seen.borrow(), vec![0, 1], "the write was applied");
    assert_eq!(
        redraws.get(),
        1,
        "a wake that a running flush applies asks for no redraw"
    );

    set_target.set(2);
    assert_eq!(
        redraws.get(),
        2,
        "a write after the flush asks for a redraw again"
    );
}

#[test]
fn an_effect_that_wakes_itself_is_stopped_at_the_run_limit() {
    let _owner = setup();
    let (count, set_count) = signal_local(0u32);
    let runs = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&runs);
    let _effect = RenderEffect::new(move || {
        counter.set(counter.get() + 1);
        count.get();
        set_count.update(|value| *value += 1);
    });
    assert_eq!(runs.get(), 1, "the creation run happens once");

    // The creation run reads `count` before it writes it, so the write wakes
    // the effect and the flush enters the cycle. (A body that writes a signal
    // before it reads it does not wake itself: the run clears the effect's
    // source links first and the write then finds no subscriber.)
    //
    // Debug builds panic at the run limit inside the flush, and release builds
    // skip the effect for the rest of the flush. Either way the body runs a
    // fixed number of times and then the flush ends.
    let _unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(reactive::flush));
    let runs_in_flush = runs.get() - 1;
    assert_eq!(
        runs_in_flush, 16,
        "the body runs 16 times in the flush, then the limit stops it"
    );
}

#[test]
fn an_effect_that_reads_a_memo_counts_each_run_once_against_the_limit() {
    let _owner = setup();
    let (forwarded, set_forwarded) = signal_local(0u32);
    let (step, set_step) = signal_local(0u32);
    let current = Memo::new(move || forwarded.get());
    let _forward = RenderEffect::new(move || set_forwarded.set(step.get()));
    let runs = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&runs);
    let _advance = RenderEffect::new(move || {
        let value = current.get();
        counter.set(counter.get() + 1);
        if value < 10 {
            set_step.set(value + 1);
        }
    });

    // The two effects take turns ten times. Each run of the second one pulls
    // the memo, whose change notifies the running effect. That notification
    // must not queue it again, or every run would count twice against the
    // limit of 16 and the chain would be stopped as a cycle.
    let before = runs.get();
    reactive::flush();
    assert_eq!(runs.get() - before, 10, "the chain runs to its end");
}

#[test]
fn an_effect_does_not_compute_a_memo_only_its_old_branch_read() {
    let _owner = setup();
    let (value, set_value) = signal_local(Some(1u32));
    let reader = value.clone();
    let doubled = Memo::new(move || reader.get().expect("read only while some") * 2);
    let _effect = RenderEffect::new(move || {
        if value.get().is_some() {
            doubled.get();
        }
    });

    // The effect's first source moved, so it reruns without bringing the memo
    // up to date, and the new run takes the branch that does not read it.
    set_value.set(None);
    reactive::flush();
}

#[test]
fn cleaning_up_an_owner_drops_effect_bodies_that_hold_effect_handles() {
    reactive::init();
    let unowned = RenderEffect::new(|| ());
    let owner = Owner::new();
    owner.with(|| {
        RenderEffect::new(move || {
            let _held = &unowned;
        });
    });

    // Dropping the body drops the unowned handle, which disposes its effect
    // and so enters the runtime while the cleanup is running.
    owner.cleanup();
}

#[test]
fn context_is_visible_to_descendants_and_not_to_siblings() {
    let _owner = setup();

    let parent = Owner::new();
    parent.with(|| provide_context(7u32));

    let child = parent.child();
    let from_child = child.with(use_context::<u32>);
    assert_eq!(from_child, Some(7), "a descendant reads the context");

    let sibling = Owner::new();
    let from_sibling = sibling.with(use_context::<u32>);
    assert_eq!(
        from_sibling, None,
        "a sibling of the provider reads nothing"
    );

    parent.with(|| provide_context(9u32));
    let updated = child.with(use_context::<u32>);
    assert_eq!(
        updated,
        Some(9),
        "a second value of the same type replaces the first"
    );
}

#[test]
fn local_context_reads_only_the_selected_owner() {
    let _owner = setup();
    let parent = Owner::new();
    parent.with(|| provide_context(7u32));
    let child = parent.child();

    assert_eq!(child.with(use_context::<u32>), Some(7));
    assert_eq!(child.local_context::<u32>(), None);

    child.with(|| provide_context(9u32));
    parent.with(|| assert_eq!(child.local_context::<u32>(), Some(9)));
}

/// The settings for a one-window app in these tests.
fn config() -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 100.0,
            height: 60.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

#[test]
fn a_second_app_does_not_take_the_first_app_s_redraw_requests() {
    reactive::init();
    let (dark, set_dark) = signal_local(false);

    let first_redraws = Rc::new(Cell::new(0u32));
    let second_redraws = Rc::new(Cell::new(0u32));

    let mut first = App::new(config(), panel);
    let counter = Rc::clone(&first_redraws);
    first.set_wake_callback(move || counter.set(counter.get() + 1));

    let mut second = App::new(config(), panel);
    let counter = Rc::clone(&second_redraws);
    second.set_wake_callback(move || counter.set(counter.get() + 1));

    // The theme binding belongs to the first app's owner, so its wake reports
    // to the first app's callback. In the old runtime one callback per thread
    // served every app, so the second app took the first one's redraws.
    first.bind_color_scheme(move || {
        dark.get();
        Some(smudge_core::theme::ColorScheme::Dark)
    });
    first.frame();
    second.frame();

    set_dark.set(true);
    assert_eq!(
        first_redraws.get(),
        1,
        "the first app's write reaches the first app's callback"
    );
    assert_eq!(
        second_redraws.get(),
        0,
        "the second app's callback stays out of it"
    );
}

#[test]
fn apps_created_under_one_owner_keep_their_own_wakes_and_lifetimes() {
    let ambient = Owner::root();
    let (a, set_a) = signal_local(false);
    let (b, set_b) = signal_local(false);
    let make_app = || {
        assert_eq!(use_context::<u32>(), None);
        panel()
    };
    let (mut first, mut second) = ambient.with(|| {
        provide_context(7u32);
        (App::new(config(), make_app), App::new(config(), make_app))
    });
    let wakes = [Rc::new(Cell::new(0)), Rc::new(Cell::new(0))];
    for ((app, input), count) in [(&mut first, a), (&mut second, b)].into_iter().zip(&wakes) {
        let count = Rc::clone(count);
        app.set_wake_callback(move || count.set(count.get() + 1));
        app.bind_color_scheme(move || {
            input.get();
            None
        });
        app.frame();
    }
    set_a.set(true);
    assert_eq!((wakes[0].get(), wakes[1].get()), (1, 0));
    first.frame();
    ambient.cleanup();
    set_a.set(false);
    assert_eq!((wakes[0].get(), wakes[1].get()), (2, 0));
    first.frame();
    drop(first);
    set_a.set(true);
    set_b.set(true);
    assert_eq!((wakes[0].get(), wakes[1].get()), (2, 1));
    second.frame();
}

#[test]
fn a_write_inside_a_flush_wakes_another_owner_tree() {
    reactive::init();
    let first = Owner::new();
    let second = Owner::new();
    let first_redraws = Rc::new(Cell::new(0u32));
    let second_redraws = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&first_redraws);
    first.set_wake_callback(move || counter.set(counter.get() + 1));
    let counter = Rc::clone(&second_redraws);
    second.set_wake_callback(move || counter.set(counter.get() + 1));

    let (trigger, set_trigger) = signal_local(0u32);
    let (relay, set_relay) = signal_local(0u32);
    first.with(|| {
        RenderEffect::new(move || {
            if trigger.get() > 0 {
                set_relay.set(1);
            }
        })
    });
    second.with(|| RenderEffect::new(move || relay.get()));
    reactive::flush();

    set_trigger.set(1);
    reactive::flush();
    assert_eq!(
        (first_redraws.get(), second_redraws.get()),
        (1, 1),
        "the second tree's app needs a frame to apply what its effect produced"
    );
}

#[test]
fn two_apps_woken_in_one_frame_each_request_a_redraw() {
    reactive::init();
    let (first_dark, set_first_dark) = signal_local(false);
    let (second_dark, set_second_dark) = signal_local(false);
    let (shared, set_shared) = signal_local(0u32);
    let shared_second = shared.clone();

    let first_redraws = Rc::new(Cell::new(0u32));
    let second_redraws = Rc::new(Cell::new(0u32));
    let mut first = App::new(config(), panel);
    let counter = Rc::clone(&first_redraws);
    first.set_wake_callback(move || counter.set(counter.get() + 1));
    let mut second = App::new(config(), panel);
    let counter = Rc::clone(&second_redraws);
    second.set_wake_callback(move || counter.set(counter.get() + 1));

    first.bind_color_scheme(move || {
        first_dark.get();
        shared.get();
        Some(smudge_core::theme::ColorScheme::Dark)
    });
    second.bind_color_scheme(move || {
        second_dark.get();
        shared_second.get();
        Some(smudge_core::theme::ColorScheme::Dark)
    });
    first.frame();
    second.frame();

    set_first_dark.set(true);
    set_second_dark.set(true);
    assert_eq!(
        (first_redraws.get(), second_redraws.get()),
        (1, 1),
        "the first app's pending redraw does not hide the second app's wake"
    );

    first.frame();
    second.frame();
    set_shared.set(1);
    assert_eq!(
        (first_redraws.get(), second_redraws.get()),
        (2, 2),
        "one write that reaches both apps wakes both"
    );
}

/// Returns how many times an inner effect runs for one write to the signal it
/// reads, after an owned outer effect has rerun `reruns` times, replacing the
/// handle of the inner effect it creates on every run.
fn inner_runs_after(reruns: u32) -> u32 {
    reactive::init();
    let owner = Owner::new();
    let (outer, set_outer) = signal_local(0u32);
    let (inner, set_inner) = signal_local(0u32);
    let runs = Rc::new(Cell::new(0u32));
    let held: Rc<RefCell<Option<RenderEffect>>> = Rc::new(RefCell::new(None));
    let counted = Rc::clone(&runs);
    let slot = Rc::clone(&held);
    owner.with(|| {
        RenderEffect::new(move || {
            outer.get();
            let counted = Rc::clone(&counted);
            let inner = inner.clone();
            slot.replace(Some(RenderEffect::new(move || {
                inner.get();
                counted.set(counted.get() + 1);
            })));
        });
    });
    for value in 1..=reruns {
        set_outer.set(value);
        reactive::flush();
    }
    runs.set(0);
    set_inner.set(1);
    reactive::flush();
    owner.cleanup();
    runs.get()
}

#[test]
fn effects_created_by_reruns_do_not_accumulate() {
    assert_eq!(
        inner_runs_after(1),
        inner_runs_after(5),
        "an effect a rerun creates and then replaces stops with its handle, \
         so more reruns leave no more effects behind"
    );
}

#[test]
fn a_rerunning_binding_can_find_its_apps_root_context() {
    let (trigger, set_trigger) = signal_local(false);
    let found = Rc::new(Cell::new(None::<u32>));
    let mut app = App::new(config(), panel);
    let mut held = None;
    app.configure(|_| {
        reactive::provide_context(42u32);
        let child = Owner::new();
        let found = Rc::clone(&found);
        let effect = child.with(|| {
            reactive::provide_context(7u32);
            RenderEffect::new(move || {
                if trigger.get() {
                    found.set(Owner::app_root().and_then(|root| root.with(reactive::use_context)));
                }
            })
        });
        held = Some((child, effect));
    });
    let _held = held.expect("the app created an effect with a child owner");
    assert_eq!(
        found.get(),
        None,
        "the binding has not looked up the root yet"
    );
    set_trigger.set(true);
    app.frame();
    assert_eq!(found.get(), Some(42), "the rerun reads the root's context");
}

#[test]
fn a_cleaned_up_owner_cannot_find_its_apps_root() {
    let mut app = App::new(config(), panel);
    app.configure(|_| {
        let child = Owner::new();
        child.with(|| assert!(Owner::app_root().is_some()));
        child.cleanup();
        child.with(|| {
            assert!(
                Owner::app_root().is_none(),
                "the cleaned-up owner cannot schedule work"
            );
        });
    });
}

#[test]
fn a_widget_binding_recovers_its_owner_after_nested_scopes() {
    struct Probe;

    let ran = Rc::new(Cell::new(false));
    let record = Rc::clone(&ran);
    let mut app = App::new(config(), || {
        panel().bind(
            Probe,
            move || {
                assert!(Owner::widget_binding().is_some());
                Owner::root().with(|| assert!(Owner::widget_binding().is_none()));
                let memo = Memo::new(|| Owner::widget_binding().is_some());
                assert!(!memo.get());
                assert!(Owner::widget_binding().is_some());
                record.set(true);
                false
            },
            |_, _| smudge_core::tree::Dirty::Clean,
        )
    });
    app.frame();
    assert!(ran.get());
    assert!(Owner::widget_binding().is_none());
}

#[test]
fn root_owner_values_outlive_the_owner_current_at_creation() {
    let current = setup();
    let root = Owner::root();
    let kept = root.with(|| RwSignal::new(0u32));
    let reader = Owner::root();
    let seen = Rc::new(Cell::new(0u32));
    let _effect = {
        let (seen, kept) = (Rc::clone(&seen), kept.clone());
        reader.with(|| RenderEffect::new(move || seen.set(kept.get())))
    };

    current.cleanup();
    kept.set(7);
    reactive::flush();

    assert_eq!(
        seen.get(),
        7,
        "the root's signal still notifies its readers"
    );
}

#[test]
fn a_flush_in_a_read_callback_switches_the_memos_tracked_branch() {
    let owner = setup();
    let (active, select) = signal_local(false);
    let (first, write_first) = signal_local(3);
    let (second, write_second) = signal_local(12);
    let memo = Memo::new(move || {
        if active.get() {
            second.get()
        } else {
            first.get()
        }
    });
    let read = memo.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = RenderEffect::new(move || log.borrow_mut().push(read.get()));

    memo.read(|previous| {
        select.set(true);
        assert!(reactive::flush());
        assert_eq!(*previous, 3);
        assert_eq!(*seen.borrow(), [3, 12]);
    });
    let wakes = Rc::new(Cell::new(0));
    let count = wakes.clone();
    owner.set_wake_callback(move || count.set(count.get() + 1));
    write_first.set(4);
    assert_eq!(wakes.get(), 0);
    assert!(!reactive::flush());
    write_second.set(13);
    assert_eq!(wakes.get(), 1);
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), [3, 12, 13]);
}

#[cfg(feature = "devtools")]
#[test]
fn an_inspected_frame_preserves_pending_reader_order_and_public_flush() {
    let mut app = App::new(config(), panel);
    let mut inspector = App::new(config(), panel);
    app.set_frame_inspector(&inspector);
    let mut other = App::new(config(), panel);
    let value = RwSignal::new(0);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let subscribe = |tree: &mut App, name| {
        let read = value.clone();
        let log = Rc::clone(&seen);
        tree.configure(|_| {
            RenderEffect::new(move || log.borrow_mut().push((name, read.get())));
        });
    };
    subscribe(&mut inspector, "panel one");
    subscribe(&mut app, "app");
    subscribe(&mut inspector, "panel two");
    subscribe(&mut other, "other");
    app.frame();
    inspector.frame();
    seen.borrow_mut().clear();

    value.set(1);
    app.frame();
    assert_eq!(*seen.borrow(), [("app", 1), ("other", 1)]);
    assert!(reactive::flush());
    assert_eq!(
        *seen.borrow(),
        [("app", 1), ("other", 1), ("panel one", 1), ("panel two", 1)]
    );
    assert!(!reactive::flush());

    value.set(2);
    app.frame();
    seen.borrow_mut().clear();
    other.set_frame_inspector(&app);
    other.frame();
    assert_eq!(*seen.borrow(), [("panel one", 2), ("panel two", 2)]);
}

#[cfg(feature = "devtools")]
#[test]
fn a_failed_app_flush_preserves_the_inspector_and_the_unread_tail() {
    let mut app = App::new(config(), panel);
    let mut inspector = App::new(config(), panel);
    app.set_frame_inspector(&inspector);
    let value = RwSignal::new(false);
    let seen = Rc::new(RefCell::new(Vec::new()));
    for (name, tree) in [("panel", &mut inspector), ("failing", &mut app)] {
        let read = value.clone();
        let log = Rc::clone(&seen);
        tree.configure(|_| {
            RenderEffect::new(move || {
                if read.get() {
                    log.borrow_mut().push(name);
                    assert_ne!(name, "failing");
                }
            });
        });
    }
    let read = value.clone();
    let log = Rc::clone(&seen);
    app.configure(|_| {
        RenderEffect::new(move || {
            if read.get() {
                log.borrow_mut().push("tail");
            }
        });
    });
    value.set(true);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.frame();
    }));
    assert!(result.is_err());
    assert!(reactive::flush());
    assert_eq!(*seen.borrow(), ["failing", "panel", "tail"]);
}

#[cfg(feature = "devtools")]
#[test]
fn hidden_inspector_work_does_not_request_an_app_frame_for_a_missing_clear_color() {
    use smudge_core::theme::{ColorScheme, ColorToken};
    const CLEAR: ColorToken = ColorToken("only-light");
    let missing = Color::rgb(255, 0, 255);
    let mut app = App::new(
        AppConfig {
            clear_color: CLEAR.into(),
            ..config()
        },
        panel,
    );
    app.add_stylesheet(smudge_core::stylesheet::Stylesheet::new().tokens_for(
        ColorScheme::Light,
        |tokens| {
            tokens.color(CLEAR, missing);
        },
    ));
    let mut inspector = App::new(config(), panel);
    app.set_frame_inspector(&inspector);
    let subscribe = |tree: &mut App| {
        let value = RwSignal::new(0);
        let read = value.clone();
        tree.configure(|_| {
            RenderEffect::new(move || read.get());
        });
        value
    };
    let hidden = subscribe(&mut inspector);
    let own = subscribe(&mut app);
    inspector.frame();
    assert_eq!(app.frame().clear_color, missing);
    app.set_system_color_scheme(Some(ColorScheme::Dark));
    assert!(!app.needs_frame(), "the settled app shows the same color");

    hidden.set(1);
    assert!(!app.needs_frame());
    own.set(1);
    assert!(app.needs_frame(), "its own effect may define the color");
    assert!(reactive::flush());
    assert!(!app.needs_frame());
}

#[cfg(feature = "devtools")]
#[test]
fn an_inspector_wake_stays_pending_until_its_readers_run() {
    for through_memo in [false, true] {
        let mut app = App::new(config(), panel);
        let mut inspector = App::new(config(), panel);
        app.set_frame_inspector(&inspector);
        let input = RwSignal::new(0);
        let read = input.clone();
        let seen = Rc::new(Cell::new(0));
        let log = Rc::clone(&seen);
        inspector.configure(|_| {
            if through_memo {
                let memo = Memo::new(move || read.get());
                RenderEffect::new(move || log.set(memo.get()));
            } else {
                RenderEffect::new(move || log.set(read.get()));
            }
        });
        app.frame();
        inspector.frame();
        let wakes = Rc::new(Cell::new(0));
        let count = Rc::clone(&wakes);
        inspector.set_wake_callback(move || count.set(count.get() + 1));
        input.set(1);
        app.frame();
        input.set(2);
        assert_eq!(wakes.get(), 1);
        assert_eq!(seen.get(), 0);
        inspector.frame();
        assert_eq!(seen.get(), 2);
        input.set(3);
        assert_eq!(wakes.get(), 2);
    }
}

#[cfg(feature = "devtools")]
#[test]
fn a_failed_flush_only_rearms_wakes_for_trees_it_served() {
    for panic_on_release in [false, true] {
        let mut app = App::new(config(), panel);
        let mut inspector = App::new(config(), panel);
        app.set_frame_inspector(&inspector);
        let panel = RwSignal::new(0);
        let read = panel.clone();
        let seen = Rc::new(Cell::new(0));
        let log = Rc::clone(&seen);
        inspector.configure(|_| {
            RenderEffect::new(move || log.set(read.get()));
        });
        let wakes = Rc::new(Cell::new(0));
        let count = Rc::clone(&wakes);
        inspector.set_wake_callback(move || count.set(count.get() + 1));

        let owner = Owner::root();
        let (trigger, write) = signal_local(false);
        owner.with(|| {
            RenderEffect::new(move || {
                if trigger.get() {
                    assert!(panic_on_release, "body");
                }
            });
        });
        let captured = OnDrop(Some(move || assert!(!panic_on_release, "release")));
        owner.set_wake_callback(move || {
            let _held = &captured;
        });
        panel.set(1);
        write.set(true);
        if panic_on_release {
            drop(owner);
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.frame();
        }));
        assert!(result.is_err());
        panel.set(2);
        assert_eq!(wakes.get(), 1);
        inspector.frame();
        assert_eq!(seen.get(), 2);
        panel.set(3);
        assert_eq!(wakes.get(), 2);
    }
}

#[test]
fn constructing_a_memo_tracks_its_inputs_on_the_memo() {
    let owner = Owner::root();
    owner.with(|| {
        let (source, write) = signal_local(4);
        let made = Rc::new(Cell::new(0));
        let computed = Rc::new(Cell::new(0));
        let slot = Rc::new(RefCell::new(None));
        let store = slot.clone();
        let constructors = made.clone();
        let computations = computed.clone();
        let _builder = RenderEffect::new(move || {
            constructors.set(constructors.get() + 1);
            let read = source.clone();
            let calls = computations.clone();
            store.replace(Some(Memo::new(move || {
                calls.set(calls.get() + 1);
                read.get()
            })));
        });
        assert_eq!((made.get(), computed.get()), (1, 1));
        let seen = Rc::new(Cell::new(0));
        let record = seen.clone();
        let memo = slot.borrow().as_ref().unwrap().clone();
        let _reader = RenderEffect::new(move || record.set(memo.get()));
        write.set(5);
        assert!(reactive::flush());
        assert_eq!((made.get(), computed.get(), seen.get()), (1, 2, 5));
    });
}

#[test]
fn a_later_siblings_effect_can_use_the_app_until_root_cleanup_starts() {
    for clean_root in [false, true] {
        let mut app = App::new(config(), panel);
        let (go, set_go) = signal_local(false);
        let (record, seen) = std::sync::mpsc::channel();
        app.configure(|_| {
            provide_context("app");
            let root = Owner::app_root().unwrap();
            let parent = if clean_root { root } else { root.child() };
            let first = parent.child();
            let later = parent.child();
            later.with(|| {
                provide_context("later");
                RenderEffect::new(move || {
                    if go.get() {
                        smudge_core::window::close();
                        let scope = Owner::app_scope().map(|(owner, root)| {
                            (owner.local_context::<&str>(), root.local_context::<&str>())
                        });
                        record.send(scope).unwrap();
                    }
                });
            });
            first.with(|| {
                Owner::on_cleanup(move || {
                    set_go.set(true);
                    reactive::flush();
                })
            });
            Owner::root().with(|| parent.cleanup());
        });
        let commands = app.take_window_commands();
        if clean_root {
            assert!(commands.is_empty());
        } else {
            assert_eq!(
                commands,
                [(
                    app.root_surface(),
                    smudge_core::window::WindowCommand::Close
                )]
            );
        }
        let expected = (!clean_root).then_some((Some("later"), Some("app")));
        assert_eq!(seen.try_recv().unwrap(), expected);
    }
}

/// A column header whose widget reports an ascending sort.
struct SortedHeader;

impl smudge_core::widget::Widget for SortedHeader {
    fn paint(
        &self,
        _cx: &smudge_core::widget::PaintCx<'_>,
        _out: &mut Vec<smudge_core::paint::PaintOp>,
    ) {
    }

    fn semantics(&self) -> Option<smudge_core::semantics::Semantics> {
        use smudge_core::semantics::{Role, Semantics, SortDirection};
        Some(Semantics {
            sort_direction: Some(SortDirection::Ascending),
            ..Semantics::new(Role::ColumnHeader)
        })
    }
}

#[test]
fn a_bound_sort_direction_replaces_the_widgets_even_when_it_is_none() {
    use smudge_core::element::Element;
    use smudge_core::semantics::SortDirection::{Ascending, Descending};

    let sort = RwSignal::new(None);
    let bound = sort.clone();
    let mut app = App::new(config(), move || {
        panel()
            .child(Element::new(SortedHeader))
            .child(Element::new(SortedHeader).accessible_sort_direction(|| None))
            .child(Element::new(SortedHeader).accessible_sort_direction(move || bound.get()))
    });
    for direction in [None, Some(Descending), None, Some(Ascending), None] {
        sort.set(direction);
        app.frame();
        let shown: Vec<_> = app
            .semantics_nodes()
            .into_iter()
            .map(|node| node.sort_direction)
            .collect();
        assert_eq!(shown, [Some(Ascending), None, direction]);
    }
}

#[test]
fn a_linked_signal_resets_once_for_each_change_of_its_source() {
    let _owner = setup();
    let (list, other) = (RwSignal::new(vec![1, 2]), RwSignal::new(0));
    let (source, unrelated) = (list.clone(), other.clone());
    let resets = Rc::new(Cell::new(0));
    let counted = Rc::clone(&resets);
    let selected = reactive::linked_signal(
        move || source.get(),
        move |list| {
            counted.set(counted.get() + 1);
            unrelated.get();
            list[0]
        },
    );
    assert_eq!((selected.get(), resets.get()), (1, 1));
    selected.set(2);
    other.set(1);
    reactive::flush();
    assert_eq!((selected.get(), resets.get()), (2, 1), "the edit sticks");

    list.set(vec![5]);
    list.set(vec![7, 8]);
    reactive::flush();
    assert_eq!((selected.get(), resets.get()), (7, 2));
    selected.set(8);
    reactive::flush();
    assert_eq!((selected.get(), resets.get()), (8, 2));
}

#[test]
fn a_linked_signal_wakes_its_readers_in_the_flush_that_resets_it() {
    let _owner = setup();
    let source = RwSignal::new(1);
    let from = source.clone();
    let linked = reactive::linked_signal(move || from.get(), |value| value * 10);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (read, log) = (linked, Rc::clone(&seen));
    let _effect = RenderEffect::new(move || log.borrow_mut().push(read.get()));
    source.set(2);
    reactive::flush();
    assert_eq!(*seen.borrow(), [10, 20]);
}
