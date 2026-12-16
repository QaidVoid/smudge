/// The devtools promise to cost nothing with their feature off, so a field
/// they add to trace a signal or an effect must sit behind the feature. This
/// bound catches one that lands outside it. A field the node needs anyway
/// raises it on purpose.
#[cfg(target_pointer_width = "64")]
#[test]
fn a_reactive_node_keeps_its_size() {
    assert!(std::mem::size_of::<super::Node>() <= 80);
}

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
