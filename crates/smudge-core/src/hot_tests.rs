//! Tests for the closure lookup, the layout guard and the patch hooks.
//!
//! The lookup tests run against tables made by hand, which map one function
//! of the test binary to another, and no library is loaded. The fakes stand
//! in for a patched shim: they never touch the environment pointer, they
//! answer from their own constants, so a test can tell that the mapped
//! version ran and that a reported mismatch falls back. The guard tests
//! call the real shims of the feature, through helpers of the `imp` module,
//! with the type id of the closure and with a deliberately wrong one.

#[cfg(all(feature = "hot-reload", target_os = "linux"))]
mod hot {
    use std::any::TypeId;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use subsecond::JumpTable;

    use super::super::imp::{
        call_shared, call_synced, call1_mut, call2_ref_shared, find, guard_runs, guard1_mut_runs,
        guard2_ref, shim_key_shared, shim_key1_mut, shim_key2_ref,
    };
    use super::super::{HotPatchBook, on_hot_patch, run_hot_patch_hooks};
    use crate::reactive::Owner;

    /// A table that maps each pair's first address to its second, with the
    /// other fields of a loaded library left at their zero values.
    fn table(entries: &[(usize, usize)]) -> JumpTable {
        JumpTable {
            lib: std::path::PathBuf::new(),
            map: entries
                .iter()
                .map(|&(from, to)| (from as u64, to as u64))
                .collect(),
            aslr_reference: 0,
            new_base_address: 0,
            ifunc_count: 0,
        }
    }

    /// A patched shim that answers on its own and never touches the
    /// environment: the mapped version ran, the test sees `11` where the
    /// closure itself returns `10`.
    fn always_patched(_env: *const (), _id: TypeId) -> Result<u32, ()> {
        Ok(11)
    }

    /// A patched shim that reports a mismatch whatever it is handed, which
    /// sends the call back to the code the wrapper holds.
    fn never_patched(_env: *const (), _id: TypeId) -> Result<u32, ()> {
        Err(())
    }

    /// A patched shim of the one-argument shape, which doubles what it
    /// receives and adds one, so a test can tell that the argument reached
    /// the mapped version.
    fn always1_patched(_env: *mut (), _id: TypeId, arg: u32) -> Result<u32, u32> {
        Ok(arg * 2 + 1)
    }

    /// A patched shim of the one-argument shape that reports a mismatch and
    /// hands the argument back, which is what the fallback runs on.
    fn never1_patched(_env: *mut (), _id: TypeId, arg: u32) -> Result<u32, u32> {
        Err(arg)
    }

    fn always2_ref_patched(
        _env: *const (),
        _id: TypeId,
        first: &str,
        mut second: String,
    ) -> Result<String, String> {
        second.push_str(first);
        Ok(second)
    }

    /// The type id of `f`'s closure type, which a caller passes its shim.
    fn type_id_of<F: 'static>(_f: &F) -> TypeId {
        TypeId::of::<F>()
    }

    /// The address the no-argument lookup goes by for `f`'s type, and `to`,
    /// a function with the shim's signature, to map it to.
    fn shared_pair<F: Fn() -> u32 + 'static>(
        _f: &F,
        to: fn(*const (), TypeId) -> Result<u32, ()>,
    ) -> (usize, usize) {
        (shim_key_shared(_f), to as usize)
    }

    /// The same for a one-argument handler.
    fn handler_pair<F: FnMut(u32) -> u32 + 'static>(
        _f: &F,
        to: fn(*mut (), TypeId, u32) -> Result<u32, u32>,
    ) -> (usize, usize) {
        (shim_key1_mut(_f), to as usize)
    }

    #[test]
    fn a_mapped_shim_runs_the_patched_version() {
        let closure = || 10_u32;
        let (from, to) = shared_pair(&closure, always_patched);
        let mapped = table(&[(from, to)]);

        let ran = call_shared(Some(&mapped), &closure);

        assert_eq!(ran, 11, "the mapped shim ran and answered on its own");
    }

    #[test]
    fn a_shim_the_table_does_not_map_runs_the_original() {
        let closure = || 10_u32;

        let ran = call_shared(None, &closure);
        assert_eq!(ran, 10, "no patch ran the closure as it is");

        let ran = call_shared(Some(&table(&[])), &closure);
        assert_eq!(ran, 10, "an empty table ran the closure as it is");
    }

    #[test]
    fn a_shim_that_reports_a_mismatch_runs_the_original() {
        let closure = || 10_u32;
        let (from, to) = shared_pair(&closure, never_patched);
        let mapped = table(&[(from, to)]);

        let ran = call_shared(Some(&mapped), &closure);

        assert_eq!(ran, 10, "the reported mismatch fell back to the original");
    }

    #[test]
    fn the_guard_runs_a_closure_of_its_own_type() {
        let runs = Rc::new(Cell::new(0_u32));
        let count = Rc::clone(&runs);
        let closure = move || count.set(count.get() + 1);

        let ran = guard_runs(&closure, type_id_of(&closure));

        assert!(ran, "the guard accepted the closure's own type");
        assert_eq!(runs.get(), 1, "the shim ran the closure once");
    }

    #[test]
    fn the_guard_rejects_a_closure_whose_capture_changed_its_type() {
        // Two closures of one size and alignment whose captures differ in
        // type: a shim compiled for one must not read the other.
        let runs = Rc::new(Cell::new(0_u32));
        let count = Rc::clone(&runs);
        let bits = 7_u64;
        let closure = move || count.set(count.get() + u32::from(bits != 0));
        let float = 7.0_f64;
        let other = Rc::new(Cell::new(0_u32));
        let changed = move || other.set(u32::from(float != 0.0));
        assert_eq!(
            std::mem::size_of_val(&closure),
            std::mem::size_of_val(&changed)
        );

        let ran = guard_runs(&closure, type_id_of(&changed));

        assert!(!ran, "the guard rejected the other closure type");
        assert_eq!(runs.get(), 0, "the mismatched shim ran nothing");
    }

    #[test]
    fn a_mapped_shared_handler_receives_the_borrowed_and_owned_arguments() {
        let closure = |first: &str, second: String| format!("{first}{second}");
        let from = shim_key2_ref(&closure);
        let mapped = table(&[(from, always2_ref_patched as *const () as usize)]);
        let first = String::from("first");

        assert_eq!(
            call2_ref_shared(Some(&mapped), &closure, first.as_str(), "second".into()),
            "secondfirst"
        );
    }

    #[test]
    fn a_mismatched_shared_handler_falls_back_with_the_owned_argument() {
        let closure = |first: &str, second: String| format!("{first}{second}");
        let changed = |_: &str, _: String| -> String { panic!("mismatched closure ran") };
        let mapped = table(&[(shim_key2_ref(&closure), shim_key2_ref(&changed))]);
        let first = String::from("first");

        assert_eq!(
            call2_ref_shared(Some(&mapped), &closure, first.as_str(), "second".into()),
            "firstsecond"
        );
    }

    #[test]
    fn the_shared_two_argument_guard_runs_a_closure_of_its_own_type() {
        let separator = String::from(" ");
        let closure = move |first: &str, second: String| format!("{first}{separator}{second}");
        let first = String::from("first");

        assert_eq!(
            guard2_ref(
                &closure,
                type_id_of(&closure),
                first.as_str(),
                "second".into()
            ),
            Ok(String::from("first second"))
        );
    }

    #[test]
    fn a_mapped_handler_runs_the_patched_version() {
        let mut handler = |arg: u32| arg * 2;
        let (from, to) = handler_pair(&handler, always1_patched);
        let mapped = table(&[(from, to)]);

        let ran = call1_mut(Some(&mapped), &mut handler, 20);

        assert_eq!(ran, 41, "the mapped shim doubled the argument it received");
    }

    #[test]
    fn a_handler_the_table_does_not_map_runs_the_original() {
        let mut handler = |arg: u32| arg * 2;

        let ran = call1_mut(None, &mut handler, 20);

        assert_eq!(ran, 40, "no patch ran the handler as it is");
    }

    #[test]
    fn a_handler_that_reports_a_mismatch_keeps_its_argument() {
        let seen = Rc::new(Cell::new(0_u32));
        let record = Rc::clone(&seen);
        let mut handler = move |arg: u32| {
            record.set(arg);
            arg * 2
        };
        let (from, to) = handler_pair(&handler, never1_patched);
        let mapped = table(&[(from, to)]);

        let ran = call1_mut(Some(&mapped), &mut handler, 20);

        assert_eq!(ran, 40, "the mismatch fell back to the original handler");
        assert_eq!(
            seen.get(),
            20,
            "the fallback received the handed-back argument"
        );
    }

    #[test]
    fn the_guard_of_a_handler_runs_it_and_keeps_it_mutable() {
        let mut handler = |arg: u32| arg * 2;
        let id = type_id_of(&handler);
        let ran = guard1_mut_runs(&mut handler, id, 20);
        assert!(ran, "the guard accepted the handler's own type");

        let ran = guard1_mut_runs(&mut handler, TypeId::of::<u64>(), 20);
        assert!(!ran, "the guard rejected another type");

        let ran = guard1_mut_runs(&mut handler, id, 20);
        assert!(ran, "the handler still runs after a rejected round");
    }

    #[test]
    fn the_synced_lookup_runs_the_original_while_no_patch_is_installed() {
        let mut body = || 6_u32;

        let ran = call_synced(&mut body);

        assert_eq!(ran, 6, "no table was published, so the body ran as it is");
    }

    #[test]
    fn a_null_address_in_the_table_maps_to_nothing() {
        let key = 0x1000;

        assert_eq!(find(Some(&table(&[(key, 0)])), key), None);
        assert_eq!(find(Some(&table(&[(key, 0x2000)])), key), Some(0x2000));
    }

    fn hook_app() -> (crate::App, Owner, Rc<RefCell<HotPatchBook>>) {
        let config = crate::app::AppConfig {
            viewport: Default::default(),
            scale: 1.0,
            clear_color: crate::geometry::Color::WHITE.into(),
            repaint: crate::app::RepaintMode::Damage,
        };
        let app = crate::App::new(config, crate::widget::panel);
        let root = app.root().clone();
        let (_, book) = root
            .with(|| crate::reactive::runtime::app_service(|root| &root.hot_patch_book))
            .expect("the app installed its hooks");
        (app, root, book)
    }

    #[test]
    fn a_hook_runs_once_per_round() {
        let (_app, root, book) = hook_app();
        let runs = Rc::new(Cell::new(0_u32));
        let count = Rc::clone(&runs);
        root.with(|| on_hot_patch(move || count.set(count.get() + 1)));

        run_hot_patch_hooks(&book);
        run_hot_patch_hooks(&book);

        assert_eq!(runs.get(), 2, "the hook ran once per round");
    }

    #[test]
    fn patch_hooks_stop_when_a_hook_releases_the_owner() {
        let (_app, root, book) = hook_app();
        let owner = root.child();
        let last = Rc::new(Cell::new(Some(owner.clone())));
        let seen = Rc::new(RefCell::new(Vec::new()));
        owner.with(|| {
            let cleaned = Rc::clone(&seen);
            Owner::on_cleanup(move || cleaned.borrow_mut().push("cleanup"));
            let calls = Rc::clone(&seen);
            let last = Rc::clone(&last);
            on_hot_patch(move || {
                calls.borrow_mut().push("first");
                let calls = Rc::clone(&calls);
                on_hot_patch(move || calls.borrow_mut().push("nested"));
                drop(last.take());
            });
            let calls = Rc::clone(&seen);
            on_hot_patch(move || calls.borrow_mut().push("second"));
        });
        run_hot_patch_hooks(&book);
        assert_eq!(*seen.borrow(), ["first", "second"]);
        run_hot_patch_hooks(&book);
        assert_eq!(&seen.borrow()[2..], ["first", "second", "nested"]);
        last.set(Some(owner));
        seen.borrow_mut().clear();
        run_hot_patch_hooks(&book);
        run_hot_patch_hooks(&book);
        assert_eq!(*seen.borrow(), ["first", "cleanup"]);
    }

    #[test]
    fn retiring_a_nested_hook_can_register_on_a_live_owner() {
        let (_app, root, book) = hook_app();
        let retired = Owner::root();
        let fired = Rc::new(Cell::new(false));
        retired.with(|| {
            let root = root.clone();
            let fired = Rc::clone(&fired);
            Owner::on_cleanup(move || root.with(|| on_hot_patch(move || fired.set(true))));
        });
        root.with(|| {
            let mut retired = Some(retired);
            on_hot_patch(move || {
                if let Some(owner) = retired.take() {
                    Owner::new().with(|| on_hot_patch(move || owner.cleanup()));
                }
            });
        });
        run_hot_patch_hooks(&book);
        assert!(!fired.get());
        run_hot_patch_hooks(&book);
        assert!(fired.get());
    }

    #[test]
    fn a_hook_released_by_pruning_retires_its_own_hooks_in_the_same_round() {
        let (_app, root, book) = hook_app();
        let marker = Rc::new(());
        let witness = Rc::downgrade(&marker);
        root.with(|| {
            let mut marker = Some(marker);
            on_hot_patch(move || {
                let first = Owner::new();
                let second = Owner::new();
                let marker = marker.take().unwrap();
                let held = second.clone();
                first.with(|| on_hot_patch(move || held.cleanup()));
                second.with(|| {
                    on_hot_patch(move || {
                        let _ = &marker;
                    })
                });
            });
        });
        run_hot_patch_hooks(&book);
        assert!(witness.upgrade().is_none());
    }

    #[test]
    fn unwinding_a_hook_restores_the_caller_before_releasing_the_callback() {
        let (_app, root, book) = hook_app();
        let caller = root.child();
        caller.with(|| crate::reactive::provide_context(42_u32));
        let observed = Rc::new(Cell::new(None));
        let capture = Owner::root();
        capture.with(|| {
            let observed = Rc::clone(&observed);
            Owner::on_cleanup(move || observed.set(crate::reactive::use_context::<u32>()));
        });
        let owner = root.child();
        owner.with(|| {
            on_hot_patch(move || {
                let _ = &capture;
                panic!("hook interrupted");
            });
        });
        let result = caller.with(|| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_hot_patch_hooks(&book)))
        });
        assert!(result.is_err());
        assert_eq!(observed.get(), Some(42));
    }

    #[test]
    fn a_hook_of_a_cleaned_owner_does_not_run() {
        let (_app, root, book) = hook_app();
        let ran = Rc::new(Cell::new(false));
        let flag = Rc::clone(&ran);
        let build = root.child();
        build.with(|| on_hot_patch(move || flag.set(true)));
        build.cleanup();

        run_hot_patch_hooks(&book);

        assert!(!ran.get(), "the build's hook went with the build");
        assert!(
            book.borrow().entries.is_empty(),
            "the dead hook was dropped after the round"
        );
    }

    #[test]
    fn a_hook_with_no_owner_is_dropped() {
        let capture = Rc::new(());
        let witness = Rc::downgrade(&capture);
        let ran = Rc::new(Cell::new(false));
        let called = Rc::clone(&ran);
        on_hot_patch(move || {
            let _ = &capture;
            called.set(true);
        });
        assert!(witness.upgrade().is_none());
        assert!(!ran.get());
    }
}

#[cfg(not(all(feature = "hot-reload", target_os = "linux")))]
mod plain {
    use std::mem::{align_of, size_of, size_of_val};

    /// Checks that wrapping keeps the closure's layout, with `F` the type
    /// of the closure the test passes in.
    fn check_size<F: Fn() + 'static>(closure: F) {
        let wrapped = super::super::wrap(closure);

        assert_eq!(
            size_of_val(&wrapped),
            size_of::<F>(),
            "the feature off, the wrapper is the closure"
        );
        assert_eq!(
            align_of_val(&wrapped),
            align_of::<F>(),
            "the feature off, the wrapper aligns like the closure"
        );
    }

    #[test]
    fn a_wrapped_closure_has_the_size_of_the_closure_itself() {
        let count = std::rc::Rc::new(std::cell::Cell::new(0_u32));
        let inner = std::rc::Rc::clone(&count);
        check_size(move || inner.set(inner.get() + 1));
    }
}
