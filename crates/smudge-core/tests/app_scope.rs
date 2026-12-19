//! App services across nested readers, owners and mounted callbacks.
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use smudge_core::channel::{Closed, channel};
use smudge_core::clipboard::{self, Clipboard, MemoryClipboard};
use smudge_core::element::{Element, IntoElement, Placement, show};
use smudge_core::geometry::Size;
use smudge_core::input::{Handled, Key};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Memo, Owner, RenderEffect, RwSignal, flush, prelude::*};
use smudge_core::semantics::{Role, Semantics};
use smudge_core::style::{WritingDirection, px};
use smudge_core::timer;
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Panel, Widget, panel};
use smudge_core::window::scale;
use smudge_test::Harness;

const DELAY: Duration = Duration::from_secs(1);

fn scene<E: IntoElement>(scale: f32, build: impl FnOnce() -> E) -> Harness {
    Harness::new(40.0, 20.0, scale, build)
}

fn root(app: &mut Harness) -> Owner {
    let mut result = None;
    app.app().configure(|_| result = Owner::app_root());
    result.expect("configure supplies the app root")
}

/// Queues one run after the initial synchronous subscription.
fn next_flush(run: impl FnOnce() + 'static) -> RenderEffect {
    let (ready, start) = signal_local(false);
    let mut run = Some(run);
    let effect = RenderEffect::new(move || {
        if ready.get()
            && let Some(run) = run.take()
        {
            run();
        }
    });
    start.set(true);
    effect
}

#[test]
fn a_reader_uses_its_creation_app_or_the_current_app_when_unowned() {
    for (owned, fail, retire_request) in [
        (false, false, false),
        (true, false, false),
        (true, true, false),
        (true, false, true),
    ] {
        let mut a = scene(1.0, panel);
        let mut b = scene(2.0, panel);
        b.advance(DELAY);
        let mut c = scene(3.0, panel);
        c.advance(DELAY * 2);
        let c_root = root(&mut c);
        let (observed, clock) = mpsc::channel();
        for (app, text) in [(&mut a, "A"), (&mut b, "B")] {
            let mut clip = MemoryClipboard::default();
            clip.set(text.into());
            app.app().set_clipboard(Box::new(clip));
        }
        let (message, record) = signal_local(None);
        let (fired, fire) = signal_local(false);
        let (patched, patch) = signal_local(false);
        let (input, update) = signal_local(0);
        let (child_run, runs) = mpsc::channel();
        let subscribe = || {
            next_flush(move || {
                let text = clipboard::with(|c| c.get()).flatten();
                channel(move |value| record.set(Some(value)))
                    .send((timer::now(), text))
                    .unwrap();
                timer::after(DELAY, move || fire.set(true));
                smudge_core::hot::on_hot_patch(move || patch.set(true));
                RenderEffect::new(move || child_run.send(input.get()).unwrap());
                c_root.set();
                observed.send(timer::now()).unwrap();
                assert!(!fail, "reader failed");
            })
        };
        let request = root(&mut a).child();
        let _effect = if owned {
            request.with(subscribe)
        } else {
            subscribe()
        };
        let (delivered, record) = signal_local(false);
        b.app().configure(|_| {
            assert_eq!(catch_unwind(flush).is_err(), fail);
            assert_eq!(clock.try_recv(), Ok(c.app().now()));
            assert_eq!(clipboard::with(|c| c.get()).flatten().as_deref(), Some("B"));
            channel(move |()| record.set(true)).send(()).unwrap();
        });
        b.frame();
        assert!(delivered.get());
        assert_eq!(runs.try_recv(), Ok(0));
        update.set(1);
        flush();
        assert_eq!(runs.try_recv(), Ok(1));
        let (mut app, text) = if owned {
            assert_eq!(message.get(), None);
            drop(b);
            (a, "A")
        } else {
            drop(a);
            (b, "B")
        };
        if retire_request {
            request.cleanup();
        }
        update.set(2);
        app.frame();
        assert_eq!(runs.try_recv().ok(), (!owned).then_some(2));
        let expected = (!retire_request).then(|| (app.app().now(), Some(text.into())));
        assert_eq!(message.get(), expected);
        assert!(!fired.get());
        app.advance(DELAY);
        assert_eq!(fired.get(), !retire_request);
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        app.app().run_hot_patch_hooks();
        assert_eq!(
            patched.get(),
            !retire_request && cfg!(all(feature = "hot-reload", target_os = "linux"))
        );
    }
}

#[test]
fn selecting_an_owner_and_remounting_keep_reads_in_the_enclosing_effect() {
    for overlay in [false, true] {
        let mut caller = scene(1.0, panel);
        let mut target = scene(2.0, panel);
        let selected = Owner::root();
        let (after_set, change_owner_read) = signal_local(0);
        let (in_builder, change_builder_read) = signal_local(0);
        let (record, runs) = mpsc::channel();
        let checks = Rc::new(Cell::new(0));
        let binding_checks = checks.clone();
        let mut mounted = false;
        let reader = root(&mut caller).child();
        reader.with(|| {
            RenderEffect::new(move || {
                selected.set();
                record.send(after_set.get()).unwrap();
                if mounted {
                    return;
                }
                mounted = true;
                let checks = binding_checks.clone();
                let check = move || checks.set(checks.get() + 1);
                let in_builder = in_builder.clone();
                let build = move || {
                    in_builder.get();
                    panel()
                };
                target.app().remount(|| {
                    if overlay {
                        panel().overlay(
                            RwSignal::new(true),
                            move || {
                                check();
                                Placement::Cover
                            },
                            build,
                        )
                    } else {
                        panel().child(show(
                            move || {
                                check();
                                true
                            },
                            build,
                        ))
                    }
                });
            });
        });
        assert_eq!(runs.try_recv(), Ok(0));
        flush();
        assert!(runs.try_recv().is_err());
        let initial_checks = checks.get();
        assert!(initial_checks > 0);
        change_builder_read.set(1);
        flush();
        assert_eq!(runs.try_recv(), Ok(0));
        assert_eq!(checks.get(), initial_checks);
        change_owner_read.set(1);
        flush();
        assert_eq!(runs.try_recv(), Ok(1));
        reader.cleanup();
        change_owner_read.set(2);
        flush();
        assert!(runs.try_recv().is_err());
    }
}

#[test]
fn a_failed_build_and_a_failed_memo_restore_their_callers() {
    let mut a = scene(1.0, panel);
    let b = scene(2.0, panel);
    let (invalid, invalidate) = signal_local(false);
    let memo = root(&mut a).with(|| Memo::new(move || assert!(!invalid.get())));
    let (out, delivered) = mpsc::channel();
    let b = Rc::new(RefCell::new(b));
    let target = Rc::clone(&b);
    let caller = root(&mut a).child();
    let (save, saved) = mpsc::channel();
    caller.with(|| {
        next_flush(move || {
            assert!(
                catch_unwind(|| scene(3.0, || -> Element<Panel> { panic!("build failed") }))
                    .is_err()
            );
            let from_a = out.clone();
            let tx = channel(move |v| from_a.send(v).unwrap());
            tx.send("A").unwrap();
            save.send(tx).unwrap();
            invalidate.set(true);
            target.borrow_mut().app().configure(|_| {
                assert!(catch_unwind(AssertUnwindSafe(|| memo.get())).is_err());
                channel(move |v| out.send(v).unwrap()).send("B").unwrap();
            });
        })
    });
    flush();
    b.borrow_mut().frame();
    assert_eq!(delivered.try_recv().unwrap(), "B");
    a.frame();
    assert_eq!(delivered.try_recv().unwrap(), "A");
    caller.cleanup();
    assert!(matches!(
        saved.try_recv().unwrap().send("late"),
        Err(Closed { .. })
    ));
}

#[test]
fn a_builder_cannot_reparent_the_apps_root_widget_by_selecting_an_owner() {
    for remount in [false, true] {
        let mut a = scene(1.0, panel);
        a.advance(DELAY);
        let other = root(&mut a);
        let (revision, advance) = signal_local(0);
        let (out, reads) = mpsc::channel();
        let build = move || {
            other.set();
            panel().width(move || {
                out.send((timer::now(), revision.get())).unwrap();
                px(10.0)
            })
        };
        let mut b = if remount {
            let mut b = scene(2.0, panel);
            b.app().remount(build);
            b
        } else {
            scene(2.0, build)
        };
        assert_eq!(reads.try_recv().unwrap(), (b.app().now(), 0));
        drop(a);
        advance.set(1);
        b.frame();
        assert_eq!(reads.try_recv().unwrap(), (b.app().now(), 1));
        b.app().remount(panel);
        advance.set(2);
        b.frame();
        assert!(reads.try_recv().is_err());
    }
}

#[derive(Clone)]
struct Probe(mpsc::Sender<(&'static str, web_time::Instant)>, f32);

impl Probe {
    fn record(&self, event: &'static str) {
        self.0
            .send((event, timer::now()))
            .expect("the test receives widget events");
    }
}

impl Widget for Probe {
    fn composing(&self) -> bool {
        scale() == 2.0
    }
    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        assert_eq!(smudge_core::window::writing_direction(), direction);
        let event = match direction {
            WritingDirection::LeftToRight => "initial direction",
            WritingDirection::RightToLeft => "new direction",
        };
        let notify = self.clone();
        timer::after(DELAY, move || notify.record(event));
    }
    fn measure(&mut self, _: MeasureInput) -> Option<Size> {
        Some(Size {
            width: scale() * 10.0,
            height: 8.0,
        })
    }
    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
        assert_eq!(scale(), 2.0);
        Owner::root().set();
    }
    fn paint_inside(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
        self.record("paint inside");
        assert_eq!(scale(), 2.0);
    }
    fn role(&self) -> Option<Role> {
        assert_eq!(scale(), self.1);
        (self.1 == 2.0).then_some(Role::Label)
    }
    fn semantics(&self) -> Option<Semantics> {
        let mut data = Semantics::new(Role::Label);
        assert_eq!(scale(), self.1);
        data.label = Some(self.1.to_string());
        Some(data)
    }
}

#[test]
fn remount_selects_the_caller_the_child_builder_and_the_widget_in_turn() {
    let mut a = scene(1.0, panel);
    a.advance(3 * DELAY);
    let caller_time = a.app().now();
    let mut b = scene(2.0, || {
        panel()
            .row()
            .child(show(|| true, || panel().focusable().autofocus()))
    });
    b.advance(DELAY);
    let widget_time = b.app().now();
    assert!(b.app().focused().is_some());
    let (visible, hide) = signal_local(true);
    let (out, received) = mpsc::channel();
    let (save, sender) = mpsc::channel();
    let (capture, captured) = mpsc::channel();
    let build_child = move || {
        let delivered = out.clone();
        let tx = channel(move |n| delivered.send(n).unwrap());
        tx.send(("build", timer::now())).unwrap();
        save.send(tx).unwrap();
        struct Scale;
        let probe = Probe(out.clone(), scale());
        let focus = probe.clone();
        let press = probe.clone();
        let apply = |widget: &mut Probe, ()| {
            widget.record("apply");
            Dirty::Clean
        };
        Element::new(probe)
            .bind(Scale, scale, |widget, value| {
                widget.1 = value;
                Dirty::Paint
            })
            .focusable()
            .bind((), || (), apply)
            .on_focus(move |focused| {
                if focused {
                    focus.record("focus");
                }
            })
            .on_press(move || {
                press.record("press");
                let fire = press.clone();
                timer::after(DELAY, move || fire.record("timer"));
            })
    };
    let b = Rc::new(RefCell::new(b));
    let target = Rc::clone(&b);
    root(&mut a).with(|| {
        next_flush(move || {
            let mut b = target.borrow_mut();
            let result = b.app().remount(|| {
                panel()
                    .row()
                    .on_key_capture(move |event| {
                        if event.pressed && event.key == Key::Escape {
                            capture.send(()).unwrap();
                            return Handled::Yes;
                        }
                        Handled::No
                    })
                    .child(show(move || visible.get(), build_child))
            });
            assert!(result.focus_restored);
            let focused = b.app().focused().unwrap();
            b.press_key(Key::Escape);
            assert!(b.app().press(focused));
            b.app().set_writing_direction(WritingDirection::RightToLeft);
            b.frame();
            let node = b.app().semantics_node(focused).unwrap();
            assert_eq!(node.label.as_deref(), Some("2"));
            assert_eq!(node.bounds.width(), 20.0);
            assert_eq!(timer::now(), caller_time);
        })
    });
    flush();
    assert_eq!(captured.try_recv(), Err(mpsc::TryRecvError::Empty));
    drop(a);
    let mut b = b.borrow_mut();
    b.advance(DELAY);
    let events: std::collections::HashMap<_, _> = received.try_iter().collect();
    assert_eq!(events["apply"], caller_time);
    for key in ["focus", "press", "build", "paint inside"] {
        assert_eq!(events[key], widget_time, "{key}");
    }
    for key in ["timer", "initial direction", "new direction"] {
        assert_eq!(events[key], b.app().now(), "{key}");
    }
    b.app().set_writing_direction(WritingDirection::LeftToRight);
    let focused = b.app().focused().unwrap();
    assert!(b.app().press(focused));
    assert_eq!(b.app().next_deadline(), Some(b.app().now() + DELAY));
    hide.set(false);
    b.frame();
    b.press_key(Key::Escape);
    assert_eq!(captured.try_recv(), Ok(()));
    hide.set(true);
    b.frame();
    assert_eq!(b.app().next_deadline(), Some(b.app().now() + DELAY));
    hide.set(false);
    b.frame();
    b.advance(DELAY);
    assert!(
        !received
            .try_iter()
            .any(|(event, _)| matches!(event, "initial direction" | "timer"))
    );
    assert!(matches!(
        sender.try_recv().unwrap().send(("closed", widget_time)),
        Err(Closed { .. })
    ));
}
