/// The devtools promise to cost nothing with their feature off, so a field
/// they add to trace a signal or an effect must sit behind the feature. This
/// bound catches one that lands outside it. A field the node needs anyway
/// raises it on purpose.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    size_of::<super::Node>() <= 80,
    "a node of the reactive graph has grown"
);

#[test]
fn hover_feedback_survives_effects_and_memos() {
    use crate::reactive::{Memo, RenderEffect, prelude::*, signal_local};
    use std::cell::RefCell;
    use std::rc::Rc;

    let (input, set_input) = signal_local(0u32);
    let (derived, set_derived) = signal_local(0u32);
    let _effect = RenderEffect::new_unwrapped(move || set_derived.set(input.get()));
    let inner = Memo::new(move || derived.get() + 1);
    let outer = Memo::new(move || inner.get() * 2);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _reader = RenderEffect::new_unwrapped(move || {
        log.borrow_mut().push((
            outer.get(),
            super::current_trigger() == super::Trigger::HoverFeedback,
        ))
    });

    super::with_trigger(super::Trigger::HoverFeedback, || set_input.set(3));
    assert!(super::flush());
    set_input.set(5);
    assert!(super::flush());
    assert_eq!(*seen.borrow(), [(2, false), (8, true), (12, false)]);
}

#[test]
fn an_external_source_wins_when_a_memo_already_has_pending_hover_feedback() {
    use crate::reactive::{Memo, RenderEffect, prelude::*, signal_local};
    use std::cell::RefCell;
    use std::rc::Rc;

    let (hover, set_hover) = signal_local(0u32);
    let (external, set_external) = signal_local(0u32);
    let inner = Memo::new(move || hover.get() + external.get());
    let outer = Memo::new(move || inner.get() * 2);
    let read = outer.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _reader = RenderEffect::new_unwrapped(move || {
        log.borrow_mut().push((
            outer.get(),
            super::current_trigger() == super::Trigger::HoverFeedback,
        ))
    });

    super::with_trigger(super::Trigger::HoverFeedback, || set_hover.set(1));
    assert_eq!(read.get(), 2);
    assert!(super::flush());
    super::with_trigger(super::Trigger::HoverFeedback, || set_hover.set(2));
    set_external.set(1);
    assert!(super::flush());
    set_external.set(2);
    super::with_trigger(super::Trigger::HoverFeedback, || set_hover.set(3));
    assert!(super::flush());
    assert_eq!(
        *seen.borrow(),
        [(0, false), (2, true), (6, false), (10, false)]
    );
}

#[test]
fn a_skipped_memo_cannot_upgrade_a_mixed_hover_wake() {
    use crate::reactive::{Memo, RenderEffect, prelude::*, signal_local};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    let (selected, select) = signal_local(true);
    let (external, set_external) = signal_local(1u32);
    let runs = Rc::new(Cell::new(0));
    let count_runs = runs.clone();
    let memo = Memo::new(move || {
        count_runs.set(count_runs.get() + 1);
        external.get()
    });
    let observed = Rc::new(RefCell::new(Vec::new()));
    let log = observed.clone();
    let _effect = RenderEffect::new_unwrapped(move || {
        let result = if selected.get() { memo.get() } else { 0 };
        log.borrow_mut().push((
            result,
            super::current_trigger() == super::Trigger::HoverFeedback,
        ));
    });
    assert_eq!(runs.get(), 1);

    super::with_trigger(super::Trigger::HoverFeedback, || select.set(false));
    set_external.set(2);
    assert!(super::flush());
    assert_eq!(runs.get(), 1);
    assert_eq!(*observed.borrow(), [(1, false), (0, true)]);
}

#[test]
fn an_actually_read_changed_memo_can_upgrade_a_mixed_hover_wake() {
    use crate::reactive::{Memo, RenderEffect, prelude::*, signal_local};
    use std::cell::RefCell;
    use std::rc::Rc;

    let (hovered, hover) = signal_local(false);
    let (external, set_external) = signal_local(1u32);
    let memo = Memo::new(move || external.get() + 2);
    let observed = Rc::new(RefCell::new(Vec::new()));
    let log = observed.clone();
    let _effect = RenderEffect::new_unwrapped(move || {
        let result = (hovered.get(), memo.get());
        log.borrow_mut().push((
            result,
            super::current_trigger() == super::Trigger::HoverFeedback,
        ));
    });

    super::with_trigger(super::Trigger::HoverFeedback, || hover.set(true));
    set_external.set(2);
    assert!(super::flush());
    assert_eq!(
        *observed.borrow(),
        [((false, 3), false), ((true, 4), false)]
    );
}

#[test]
fn an_unchecked_memo_wakes_again_without_losing_the_pending_external_change() {
    use crate::reactive::{Memo, RenderEffect, prelude::*, set_wake_callback, signal_local};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    let wakes = Rc::new(Cell::new(0));
    let count = wakes.clone();
    set_wake_callback(move || count.set(count.get() + 1));
    let (bad, invalidate) = signal_local(false);
    let checked = Memo::new(move || assert!(!bad.get(), "invalid input"));
    let _first = RenderEffect::new_unwrapped(move || checked.get());
    let (external, update) = signal_local(0);
    let (hover, feedback) = signal_local(0);
    let pending = Memo::new(move || external.get() + hover.get());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _second = RenderEffect::new_unwrapped(move || {
        log.borrow_mut()
            .push((pending.get(), super::current_trigger()));
    });

    invalidate.set(true);
    update.set(1);
    super::with_trigger(super::Trigger::HoverFeedback, || feedback.set(1));
    let panic = std::panic::catch_unwind(super::flush).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"invalid input"));
    assert_eq!(wakes.get(), 1);
    super::with_trigger(super::Trigger::HoverFeedback, || feedback.set(2));
    assert_eq!(wakes.get(), 2);
    invalidate.set(false);
    assert!(super::flush());
    assert_eq!(seen.borrow().len(), 2);
    assert_eq!(seen.borrow()[1].0, 3);
    assert!(seen.borrow()[1].1 == super::Trigger::External);
    assert!(!super::flush());
}

#[test]
fn failed_memo_construction_keeps_owner_cleanup_bounded() {
    use crate::reactive::{Memo, Owner};

    let owner = Owner::new();
    owner.with(|| {
        let sibling = Memo::new(|| 1);
        for _ in 0..32 {
            assert!(
                std::panic::catch_unwind(|| Memo::<()>::new(|| panic!("invalid input"))).is_err()
            );
        }
        assert_eq!(owner.data().state.borrow().nodes.len(), 1);
        drop(sibling);
    });
}
#[test]
fn an_interrupted_reader_runs_as_external_once_even_after_an_equal_check() {
    use super::{Trigger, current_trigger, flush, with_trigger};
    use crate::reactive::{Memo, RenderEffect, prelude::*, signal_local};
    use std::cell::RefCell;
    use std::rc::Rc;

    let (input, write) = signal_local(0);
    let inner = Memo::new(move || {
        let n = input.get();
        assert_ne!(n, 1, "invalid input");
        (n, current_trigger() == Trigger::External)
    });
    let outer = Memo::new(move || (inner.get(), current_trigger() == Trigger::External));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = RenderEffect::new_unwrapped(move || {
        let ((n, inner_external), outer_external) = outer.get();
        log.borrow_mut().push((
            n,
            inner_external,
            outer_external,
            current_trigger() == Trigger::External,
        ));
    });

    write.set(1);
    assert!(std::panic::catch_unwind(flush).is_err());
    with_trigger(Trigger::HoverFeedback, || write.set(0));
    assert!(!flush());
    with_trigger(Trigger::HoverEligibility, || write.set(12));
    assert!(flush());
    with_trigger(Trigger::HoverResting, || write.set(13));
    assert!(flush());
    assert_eq!(
        *seen.borrow(),
        [
            (0, true, true, true),
            (12, false, true, true),
            (13, false, false, false)
        ]
    );
}

#[test]
fn an_effect_body_that_unwinds_publishes_the_next_change_as_external() {
    use super::{Trigger, current_trigger, flush, with_trigger};
    use crate::reactive::{RenderEffect, prelude::*, signal_local};
    use std::cell::RefCell;
    use std::rc::Rc;

    let (input, write) = signal_local(0);
    let (hover, feedback) = signal_local(false);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _effect = RenderEffect::new_unwrapped(move || {
        let n = input.get();
        assert!(n == 0 || hover.get(), "invalid input");
        log.borrow_mut()
            .push((n, current_trigger() == Trigger::External));
    });

    write.set(12);
    assert!(std::panic::catch_unwind(flush).is_err());
    assert!(!flush());
    with_trigger(Trigger::HoverFeedback, || feedback.set(true));
    assert!(flush());
    with_trigger(Trigger::HoverFeedback, || write.set(13));
    assert!(flush());
    assert_eq!(*seen.borrow(), [(0, true), (12, true), (13, false)]);
}

#[test]
fn a_waiting_binding_observes_external_recovery_only_on_the_branch_it_reads() {
    use super::{Trigger, current_trigger, flush, with_trigger};
    use crate::reactive::{Memo, RenderEffect, prelude::*, signal_local};
    use std::cell::RefCell;
    use std::rc::Rc;

    for (first, nested, skip) in [
        (true, false, false),
        (false, false, false),
        (true, true, false),
        (true, false, true),
        (true, true, true),
    ] {
        let (hover, feedback) = signal_local(0);
        let (input, write) = signal_local(0);
        let gate = hover.clone();
        let radius = Memo::new(move || {
            assert_ne!(gate.get(), 1, "invalid input");
            input.get()
        });
        let checked = radius.clone();
        let _first = RenderEffect::new_unwrapped(move || checked.get());
        let value = move || {
            if first && hover.get() == 2 && skip {
                return 7;
            }
            let value = radius.get();
            if !first {
                hover.get();
            }
            value
        };
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let record = move |n| {
            log.borrow_mut()
                .push((n, current_trigger() == Trigger::External))
        };
        let _waiting = if nested {
            let outer = Memo::new(value);
            RenderEffect::new_unwrapped(move || record(outer.get()))
        } else {
            RenderEffect::new_unwrapped(move || record(value()))
        };

        with_trigger(Trigger::HoverFeedback, || feedback.set(1));
        assert!(std::panic::catch_unwind(flush).is_err());
        write.set(12);
        with_trigger(Trigger::HoverFeedback, || feedback.set(2));
        assert!(flush());
        assert_eq!(
            *seen.borrow(),
            [(0, true), (if skip { 7 } else { 12 }, !skip)]
        );
        assert!(!flush());
    }
}

#[test]
fn an_equal_check_keeps_external_recovery_visible_to_a_later_reader() {
    use super::{Trigger, current_trigger, flush, with_trigger};
    use crate::reactive::{Memo, RenderEffect, prelude::*, signal_local};
    use std::cell::RefCell;
    use std::rc::Rc;

    for (skip, prefix_first) in [(false, true), (true, true), (false, false), (true, false)] {
        let (input, write) = signal_local(0);
        let inner = Memo::new(move || match input.get() {
            1 => panic!("invalid input"),
            n => n,
        });
        let outer = Memo::new(move || inner.get());
        let checked = outer.clone();
        let _first = RenderEffect::new_unwrapped(move || checked.get());
        let (prefix, set_prefix) = signal_local(false);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let _second = RenderEffect::new_unwrapped(move || {
            let result = if prefix.get() && skip { 7 } else { outer.get() };
            log.borrow_mut()
                .push((result, current_trigger() == Trigger::External));
        });

        write.set(1);
        assert!(std::panic::catch_unwind(flush).is_err());
        write.set(0);
        assert!(!flush());
        with_trigger(Trigger::HoverFeedback, || {
            if prefix_first {
                set_prefix.set(true);
            }
            write.set(12);
            if !prefix_first {
                set_prefix.set(true);
            }
        });
        assert!(flush());
        assert_eq!(
            *seen.borrow(),
            [(0, true), (if skip { 7 } else { 12 }, !skip)]
        );
    }
}

#[test]
fn a_self_disposed_effect_releases_its_captures_under_the_enclosing_trigger() {
    use crate::reactive::{Owner, RenderEffect, WriteSignal, prelude::*, signal_local};
    use std::{cell::Cell, rc::Rc};

    struct Publish(WriteSignal<bool>);
    impl Drop for Publish {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    let owner = Owner::root();
    let close = owner.clone();
    let (active, activate) = signal_local(false);
    let (ready, publish) = signal_local(false);
    let capture = Publish(publish);
    owner.with(|| {
        drop(RenderEffect::new_unwrapped(move || {
            let _held = &capture;
            if active.get() {
                close.cleanup();
            }
        }))
    });
    let external = Rc::new(Cell::new(false));
    let seen = external.clone();
    let _reader = RenderEffect::new_unwrapped(move || {
        if ready.get() {
            seen.set(super::current_trigger() == super::Trigger::External);
        }
    });
    super::with_trigger(super::Trigger::HoverFeedback, || activate.set(true));
    assert!(super::flush());
    assert!(external.get());
}

#[cfg(all(feature = "hot-reload", target_os = "linux"))]
#[test]
fn a_panicking_row_key_still_allows_dead_child_links_to_be_swept() {
    use crate::reactive::{
        Owner,
        carry::{RowIdentity, RowKey, name_owner},
    };
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };

    #[derive(Clone, PartialEq)]
    struct Key(Rc<Cell<bool>>);
    impl Drop for Key {
        fn drop(&mut self) {
            if self.0.get() {
                panic!("released row key");
            }
        }
    }

    let root = Owner::root();
    for _ in 0..super::MIN_SWEEP {
        let child = root.child();
        let armed = Rc::new(Cell::new(false));
        name_owner(
            child.data(),
            &RowKey::Hashed(7, RowIdentity::of(&Key(armed.clone()))),
            false,
        );
        armed.set(true);
        assert!(catch_unwind(AssertUnwindSafe(|| drop(child))).is_err());
    }
    let _live = root.child();
    assert_eq!(root.data().state.borrow().children.len(), 1);
}

#[test]
fn a_failed_effect_constructor_removes_only_its_own_pending_run() {
    use crate::reactive::{RenderEffect, prelude::*, signal_local};
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };

    let (input, write) = signal_local(0);
    let fail = || {
        let read = input.clone();
        let write = write.clone();
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                RenderEffect::new(move || {
                    let current = read.get();
                    write.set(current + 1);
                    panic!("constructor");
                });
            }))
            .is_err()
        );
    };
    fail();
    assert!(super::with_runtime(|runtime| runtime.queue.is_empty()));
    assert!(!super::has_pending_effects());
    let (live, change) = signal_local(0);
    let seen = Rc::new(Cell::new(0));
    let update = seen.clone();
    let _effect = RenderEffect::new(move || update.set(live.get()));
    change.set(1);
    fail();
    assert!(super::flush());
    assert_eq!(seen.get(), 1);
}

#[cfg(feature = "devtools")]
#[test]
fn a_failed_effect_constructor_retires_its_deferred_run() {
    use crate::reactive::{Owner, RenderEffect, prelude::*, signal_local};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let inspector = Owner::new();
    let scope = inspector.data().scope.clone();
    let (read, write) = signal_local(0);
    let result = catch_unwind(AssertUnwindSafe(|| {
        inspector.with(|| {
            RenderEffect::new(move || {
                write.set(read.get() + 1);
                super::flush_except(&scope);
                assert_eq!(super::with_runtime(|runtime| runtime.deferred.len()), 1);
                panic!("constructor");
            });
        });
    }));
    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"constructor")
    );
    assert!(super::with_runtime(|runtime| runtime.deferred.is_empty()));
}

#[test]
fn repeated_cleanup_requests_keep_one_reference_and_the_first_position() {
    use crate::reactive::Owner;
    use std::{cell::RefCell, rc::Rc};

    let outer = Owner::root();
    let first = Owner::root();
    let second = Owner::root();
    let order = Rc::new(RefCell::new(Vec::new()));
    let log = order.clone();
    second.with(|| Owner::on_cleanup(move || log.borrow_mut().push(2)));
    let log = order.clone();
    outer.with(|| {
        Owner::on_cleanup(move || {
            let refs = Rc::strong_count(first.data());
            first.cleanup();
            assert_eq!(Rc::strong_count(first.data()), refs + 1);
            second.cleanup();
            for _ in 0..128 {
                first.cleanup();
            }
            assert_eq!(Rc::strong_count(first.data()), refs + 1);
            first.with(|| Owner::on_cleanup(move || log.borrow_mut().push(1)));
        });
    });
    outer.cleanup();
    assert_eq!(*order.borrow(), [1, 2]);
}

#[test]
fn dropping_queued_effects_bounds_storage_and_preserves_wake_order() {
    use crate::reactive::{Owner, RenderEffect, prelude::*, signal_local};
    use std::{cell::RefCell, rc::Rc};

    let stale = Owner::root();
    stale.cleanup();
    let (input, write) = signal_local(0);
    let churn = || {
        for value in 1..=128 {
            let read = input.clone();
            let effect = stale.with(|| RenderEffect::new(move || read.get()));
            write.set(value);
            drop(effect);
        }
    };
    churn();
    assert!(!super::has_pending_effects());

    let order = Rc::new(RefCell::new(Vec::new()));
    let queue_live = |label| {
        let (read, write) = signal_local(false);
        let log = order.clone();
        let effect = RenderEffect::new(move || {
            if read.get() {
                log.borrow_mut().push(label);
            }
        });
        write.set(true);
        effect
    };
    let retired = queue_live(0);
    let _first = queue_live(1);
    churn();
    let _second = queue_live(2);
    churn();
    let capacity = super::with_runtime(|runtime| runtime.queue.capacity());
    for _ in 0..8 {
        churn();
    }
    assert_eq!(
        super::with_runtime(|runtime| runtime.queue.capacity()),
        capacity
    );
    drop(retired);
    assert!(super::has_pending_effects());
    assert!(super::flush());
    assert_eq!(*order.borrow(), [1, 2]);
    assert!(!super::has_pending_effects());
}

#[cfg(feature = "devtools")]
#[test]
fn disposing_deferred_inspector_effects_bounds_storage_and_preserves_wake_order() {
    use crate::reactive::{Owner, RenderEffect, prelude::*, signal_local};
    use std::{cell::RefCell, rc::Rc};

    let inspector = Owner::root();
    let scope = &inspector.data().scope;
    let order = Rc::new(RefCell::new(Vec::new()));
    let queue_live = |owner: &Owner, label| {
        owner.with(|| {
            let (read, write) = signal_local(false);
            let log = order.clone();
            drop(RenderEffect::new(move || {
                if read.get() {
                    log.borrow_mut().push(label);
                }
            }));
            write.set(true);
        });
    };
    let (source, write) = signal_local(0);
    let churn = |count| {
        for value in 1..=count {
            let child = inspector.child();
            let read = source.clone();
            child.with(|| drop(RenderEffect::new(move || read.get())));
            write.set(value);
            assert!(!super::flush_except(scope));
            child.cleanup();
        }
    };
    churn(1);
    assert!(!super::has_pending_effects());
    let retired = inspector.child();
    queue_live(&retired, 0);
    queue_live(&inspector, 1);
    churn(32);
    queue_live(&inspector, 2);
    churn(32);
    let capacity = super::with_runtime(|runtime| runtime.deferred.capacity());
    churn(512);
    assert_eq!(
        super::with_runtime(|runtime| runtime.deferred.capacity()),
        capacity
    );
    retired.cleanup();
    assert!(super::has_pending_effects());
    assert!(super::flush());
    assert_eq!(*order.borrow(), [1, 2]);
    assert!(!super::has_pending_effects());
}

#[test]
fn a_handle_that_keeps_nothing_alive_returns_to_the_owner_until_its_cleanup() {
    use crate::reactive::{Owner, provide_context, use_context};
    use std::{cell::Cell, rc::Rc};

    let owner = Owner::root();
    let cleaned = Rc::new(Cell::new(false));
    let seen = cleaned.clone();
    owner.with(|| {
        provide_context(7_u32);
        Owner::on_cleanup(move || seen.set(true));
    });
    let handle = owner.downgrade();

    let last = handle.with(|| {
        drop(owner);
        (use_context::<u32>(), cleaned.get())
    });
    assert_eq!(last, Some((Some(7), false)), "it lives through the call");
    assert!(cleaned.get(), "the handle keeps nothing alive");
    assert_eq!(handle.with(|| ()), None);

    let owner = Owner::root();
    let handle = owner.downgrade();
    owner.cleanup();
    assert_eq!(handle.with(|| ()), None, "a held owner is over as well");
}

/// Runs an effect that reads a signal at two places and writes it once for
/// each change of `tick`.
#[cfg(debug_assertions)]
#[test]
fn an_effect_that_writes_what_it_reads_is_named_once_for_each_pair_of_places() {
    use crate::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
    use std::cell::Cell;

    let owner = Owner::new();
    owner.set();
    let (tick, total) = (RwSignal::new(0u32), RwSignal::new(0u32));
    let (ticked, sum) = (tick.clone(), total.clone());
    let seen = Cell::new(0);
    let _effect = RenderEffect::new(move || {
        let first = sum.get();
        let second = sum.with(|sum| *sum);
        let now = ticked.get();
        if seen.replace(now) != now {
            sum.set(first.max(second) + 1);
        }
    });
    for frame in 1..=100 {
        tick.set(frame);
        super::flush();
    }
    assert_eq!(total.get(), 100);
    let warnings = super::loops::take_warnings();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    for warning in &warnings {
        assert_eq!(warning.matches(file!()).count(), 2, "{warning}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn reads_that_wake_nothing_and_writes_elsewhere_give_no_warning() {
    use crate::reactive::{Memo, Owner, RenderEffect, RwSignal, prelude::*};

    let owner = Owner::new();
    owner.set();
    let (from, to) = (RwSignal::new(0u32), RwSignal::new(0u32));
    let (input, output) = (from.clone(), to.clone());
    let once = RwSignal::new(0u32);
    let _copy = RenderEffect::new(move || {
        let (read, written) = (output.clone(), once.clone());
        once.get();
        let _inner = RenderEffect::new(move || {
            if read.get() == 0 {
                written.set(1);
            }
        });
        output.set(output.read(|value| *value) + 1);
        input.get();
        output.set(3);
    });
    let doubled = Memo::new(move || to.get() * 2);
    from.set(doubled.get());
    from.set(from.get() + 1);
    super::flush();
    assert_eq!(super::loops::take_warnings(), Vec::<String>::new());
}

#[cfg(debug_assertions)]
#[test]
fn a_write_back_gives_no_warning_and_still_runs_the_effect_again() {
    use crate::reactive::{Owner, RenderEffect, RwSignal, prelude::*, write_back};
    use std::cell::Cell;
    use std::rc::Rc;

    let owner = Owner::new();
    owner.set();
    let request = RwSignal::new(Some(1));
    let runs = Rc::new(Cell::new(0));
    let (taken, counted) = (request.clone(), Rc::clone(&runs));
    let _effect = RenderEffect::new(move || {
        counted.set(counted.get() + 1);
        if taken.get().is_some() {
            write_back(|| taken.set(None));
        }
    });
    super::flush();
    assert_eq!((request.get(), runs.get()), (None, 2));
    assert_eq!(super::loops::take_warnings(), Vec::<String>::new());
}

#[cfg(debug_assertions)]
#[test]
fn a_cycle_warns_once_and_still_panics() {
    use crate::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
    use std::cell::Cell;
    use std::rc::Rc;

    let owner = Owner::new();
    owner.set();
    let count = RwSignal::new(0u32);
    let runs = Rc::new(Cell::new(0));
    let (own, counted) = (count.clone(), Rc::clone(&runs));
    let _effect = RenderEffect::new(move || {
        counted.set(counted.get() + 1);
        let next = own.get() + 1;
        own.set(next);
    });
    runs.set(0);
    let flushed = std::panic::catch_unwind(super::flush);
    assert!(flushed.is_err());
    assert_eq!(runs.get(), super::MAX_RUNS_PER_FLUSH);
    assert_eq!(super::loops::take_warnings().len(), 1);
}
