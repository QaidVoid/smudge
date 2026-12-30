use std::cell::{Cell, RefCell};
use std::time::Duration;

use smudge_core::app::{App, RepaintMode};
use smudge_core::clipboard;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::timer;
use smudge_core::widget::panel;
use smudge_core::window::{self, WindowAttributes};
use x11rb::protocol::xproto::{ImageOrder, VisualClass};

use super::server::{Kind, Put, Refuses, Screenful, Server, Tells};
use super::*;
use crate::renderer::RendererChoice;
use crate::sealed::sealed;
use crate::window::WindowOptions;

/// The size of the window of a check.
const SIZE: (u32, u32) = (60, 44);

/// How many pictures the content has.
const STEPS: u32 = 8;

/// Runs an app whose content follows a signal, with `script` beside it, until the
/// script ends it, and returns how the run ended.
fn run(
    (server, connection): (Server, RustConnection),
    repaint: RepaintMode,
    script: impl FnOnce(RwSignal<u32>, Server) + 'static,
) -> Result<(), PlatformError> {
    let step = RwSignal::new(0_u32);
    let shown = step.clone();
    let options = WindowOptions {
        window: WindowAttributes::new().size(Size::new(SIZE.0 as f32, SIZE.1 as f32)),
        renderer: RendererChoice::Cpu,
        repaint,
        ..WindowOptions::default()
    };
    let content = move || content(&shown);
    let own = server.clone();
    let setup = Setup::new(options, content, move |_| script(step, own)).expect("a setup");
    let ended = Prepared::on(connection, 0, setup).and_then(Prepared::run);
    server.finish();
    ended
}

/// Two boxes over a background, of which one grows and one changes its color.
fn content(step: &RwSignal<u32>) -> impl IntoElement + use<> {
    let (grows, turns) = (step.clone(), step.clone());
    panel()
        .background(Color::rgb(16, 200, 99))
        .child(
            panel()
                .width(move || px(5.0 + 5.0 * grows.get() as f32))
                .height(px(9.0))
                .background(Color::rgb(210, 40, 60)),
        )
        .child(panel().width(px(7.0)).height(px(20.0)).background(move || {
            Color::rgb(turns.get() as u8 * 30, 90, 255 - turns.get() as u8 * 25).into()
        }))
}

/// Runs `act` once `ready` says so.
fn when(ready: impl Fn() -> bool + 'static, act: impl FnOnce() + 'static) {
    let mut both = Some((ready, act));
    timer::after(Duration::from_millis(1), move || {
        let Some((ready, act)) = both.take() else {
            return;
        };
        if ready() { act() } else { when(ready, act) }
    });
}

/// Runs `act` once the server got more than `count` pictures.
fn when_put(server: &Server, count: usize, act: impl FnOnce() + 'static) {
    let server = server.clone();
    when(move || server.kept().puts.len() > count, act);
}

/// Runs `act` once the server got a whole frame with more than `count` pictures.
fn when_drawn(server: &Server, count: usize, act: impl FnOnce() + 'static) {
    let server = server.clone();
    when(move || server.kept().drawn > count, act);
}

/// Shows one picture after the other, and then runs `then`.
fn play(step: RwSignal<u32>, server: Server, then: impl FnOnce() + 'static) {
    let count = server.kept().puts.len();
    if step.get() == STEPS {
        return then();
    }
    step.update(|step| *step += 1);
    when_drawn(&server.clone(), count, move || play(step, server, then));
}

/// Returns what the window showed last on a server of this `kind`, after all pictures
/// with another size and a part that the server lost between them.
fn last(kind: Kind, repaint: RepaintMode) -> (Screenful, Vec<Put>) {
    let started = Server::start(kind);
    let server = started.0.clone();
    run(started, repaint, |step, server| {
        // A server that refuses the memory shows the first frame after its end.
        let own = server.clone();
        let shows = move || {
            let kept = own.kept();
            kept.frames > 0 && !kept.puts.is_empty()
        };
        when(shows, move || {
            play(step.clone(), server.clone(), move || {
                let count = server.kept().puts.len();
                server.resize(47, 61);
                when_drawn(&server.clone(), count, move || {
                    let count = server.kept().puts.len();
                    server.cover_and_uncover(PixelRect {
                        x: 1,
                        y: 2,
                        width: 30,
                        height: 25,
                    });
                    when_put(&server.clone(), count, move || {
                        step.set(0);
                        play(step, server, window::close);
                    });
                });
            });
        });
    })
    .expect("the app runs to its end");
    let mut kept = server.kept();
    let picture = kept.gone.pop().expect("the window went");
    (picture, std::mem::take(&mut kept.puts))
}

fn repaints_alike(kind: Kind, shared: bool) -> Vec<Put> {
    let (damaged, puts) = last(kind.clone(), RepaintMode::Damage);
    let (full, _) = last(kind, RepaintMode::Full);
    assert_eq!((damaged.width, damaged.height), (47, 61));
    assert!(damaged == full, "the damage left something out");
    let colors: std::collections::HashSet<_> = damaged.pixels.iter().collect();
    assert_eq!(colors.len(), 3, "the content does not show");
    assert!(puts.iter().all(|put| put.shared == shared), "{puts:?}");
    puts
}

fn name(test: &str) -> String {
    format!("x11::tests::{test}")
}

/// Runs an app that draws frame after frame on a server of this `kind`, from `from` on
/// until it reached most of the `wanted` frames per second or had many attempts at it,
/// because a busy machine leaves some out. Fails when it draws more.
fn moves(kind: Kind, from: Duration, wanted: f64) {
    const ATTEMPT: Duration = Duration::from_millis(500);
    const MOST: f64 = 0.7;
    let (server, connection) = Server::start(kind);
    let options = WindowOptions {
        window: WindowAttributes::new().size(Size::new(SIZE.0 as f32, SIZE.1 as f32)),
        renderer: RendererChoice::Cpu,
        ..WindowOptions::default()
    };
    let step = RwSignal::new(0_u32);
    let shown = step.clone();
    let rates = Rc::new(RefCell::new(Vec::new()));
    let measured = Rc::clone(&rates);
    let script = move |app: &mut App| {
        let frames = Rc::new(Cell::new(0_u32));
        let counts = Rc::clone(&frames);
        app.set_tick(move |_| {
            counts.set(counts.get() + 1);
            step.update(|step| *step = (*step + 1) % STEPS);
        });
        let (begun, start) = (Instant::now(), Cell::new(Instant::now()));
        timer::every(ATTEMPT, move || {
            let took = start.replace(Instant::now()).elapsed();
            let rate = f64::from(frames.take()) / took.as_secs_f64();
            if begun.elapsed() < from + took {
                return;
            }
            measured.borrow_mut().push(rate);
            if rate > wanted * MOST || measured.borrow().len() == 40 {
                window::close();
            }
        })
        .detach();
    };
    let setup = Setup::new(options, move || content(&shown), script).expect("a setup");
    let ended = Prepared::on(connection, 0, setup).and_then(Prepared::run);
    server.finish();
    ended.expect("the app runs to its end");
    let rates = rates.borrow();
    let most = wanted * 1.06;
    assert!(rates.iter().all(|rate| *rate < most), "{rates:?}");
    let reached = rates.last().is_some_and(|rate| *rate > wanted * MOST);
    assert!(reached, "{rates:?}");
}

/// A server whose monitor has `rate` refreshes per second.
fn telling(tells: Tells, rate: u32) -> Kind {
    Kind {
        tells,
        rate: Some(rate),
        ..Kind::default()
    }
}

#[test]
fn an_app_hears_that_the_server_refused_its_copy() {
    let test = "an_app_hears_that_the_server_refused_its_copy";
    sealed(&name(test), || {
        // The scripted server names no owner of a selection, whoever asks for it.
        let copied = Rc::new(RefCell::new(Vec::new()));
        let told = Rc::clone(&copied);
        let script = move |_, _| {
            timer::after(Duration::ZERO, move || {
                clipboard::with(|slot| {
                    let text = String::from("text");
                    told.borrow_mut().push(slot.try_set(text.clone()));
                    let selected = slot.selection().expect("the server has a selection");
                    told.borrow_mut().push(selected.try_set(text));
                });
                window::close();
            });
        };
        run(Server::start(Kind::default()), RepaintMode::Damage, script)
            .expect("the app runs to its end");
        assert_eq!(*copied.borrow(), [false, false]);
    });
}

#[test]
fn a_server_that_answers_at_once_gets_a_frame_per_refresh() {
    let test = "a_server_that_answers_at_once_gets_a_frame_per_refresh";
    sealed(&name(test), || {
        moves(telling(Tells::AtOnce, 60), Duration::ZERO, 60.0);
        moves(telling(Tells::AtOnce, 144), Duration::ZERO, 144.0);
        moves(Kind::default(), Duration::ZERO, 60.0);
    });
}

#[test]
fn a_server_that_tells_of_the_refreshes_gets_a_frame_for_each() {
    let test = "a_server_that_tells_of_the_refreshes_gets_a_frame_for_each";
    sealed(&name(test), || {
        let late = Duration::from_millis(4);
        for tells in [
            Tells::After(Duration::ZERO),
            Tells::After(late),
            Tells::Ahead,
        ] {
            moves(telling(tells, 60), Duration::ZERO, 60.0);
            moves(telling(tells, 144), Duration::ZERO, 144.0);
        }
    });
}

#[test]
fn a_server_that_never_answers_gets_frames_after_a_while() {
    let test = "a_server_that_never_answers_gets_frames_after_a_while";
    sealed(&name(test), || {
        let kind = telling(Tells::Never, 144);
        moves(kind, Duration::from_secs(2), 144.0);
    });
}

#[test]
fn a_server_without_the_extension_gets_a_frame_per_refresh() {
    let test = "a_server_without_the_extension_gets_a_frame_per_refresh";
    sealed(&name(test), || {
        for (rate, wanted) in [(Some(144), 144.0), (None, 60.0)] {
            let kind = Kind {
                paces: false,
                rate,
                ..Kind::default()
            };
            moves(kind, Duration::ZERO, wanted);
        }
    });
}

#[test]
fn damage_through_shared_memory_repaints_like_a_whole_frame() {
    sealed(
        &name("damage_through_shared_memory_repaints_like_a_whole_frame"),
        || {
            let puts = repaints_alike(Kind::default(), true);
            let small = puts.iter().filter(|put| put.rect.area() < 600).count();
            assert!(small > 0, "every picture was a whole one");
        },
    );
}

#[test]
fn damage_in_requests_repaints_like_a_whole_frame() {
    sealed(
        &name("damage_in_requests_repaints_like_a_whole_frame"),
        || {
            for shm in [None, Some((1, 1))] {
                repaints_alike(
                    Kind {
                        shm,
                        ..Kind::default()
                    },
                    false,
                );
            }
        },
    );
}

/// Checks that an app on a server of this `kind` shows all its frames, although the
/// server does not show those in shared memory.
fn sends_the_pixels(kind: Kind) {
    let (damaged, puts) = last(kind.clone(), RepaintMode::Damage);
    let (full, _) = last(kind, RepaintMode::Full);
    assert!(damaged == full, "the damage left something out");
    assert!(!puts.last().expect("a picture").shared);
}

#[test]
fn a_server_that_cannot_read_the_memory_gets_the_pixels_in_requests() {
    sealed(
        &name("a_server_that_cannot_read_the_memory_gets_the_pixels_in_requests"),
        || {
            for refuses in [
                Refuses::Memory,
                Refuses::MemoryAfterAFrame,
                Refuses::Pictures,
            ] {
                sends_the_pixels(Kind {
                    refuses: Some(refuses),
                    ..Kind::default()
                });
            }
        },
    );
}

#[test]
fn a_server_that_never_ends_reading_gets_the_pixels_in_requests() {
    sealed(
        &name("a_server_that_never_ends_reading_gets_the_pixels_in_requests"),
        || {
            sends_the_pixels(Kind {
                holds_answers: true,
                ..Kind::default()
            });
        },
    );
}

#[test]
fn a_part_longer_than_a_request_goes_out_in_strips() {
    sealed(
        &name("a_part_longer_than_a_request_goes_out_in_strips"),
        || {
            for longest in [30, 200] {
                let puts = repaints_alike(
                    Kind {
                        shm: None,
                        longest,
                        ..Kind::default()
                    },
                    false,
                );
                assert!(puts.len() > 50, "the pictures were not split");
            }
        },
    );
}

#[test]
fn other_colors_and_orders_show_the_same_picture() {
    sealed(
        &name("other_colors_and_orders_show_the_same_picture"),
        || {
            let deep = [0xf800, 0x7e0, 0x1f];
            for (bits, depth, masks, order) in [
                (16, 16, deep, ImageOrder::LSB_FIRST),
                (16, 16, deep, ImageOrder::MSB_FIRST),
                (24, 24, [0xff_0000, 0xff00, 0xff], ImageOrder::LSB_FIRST),
                (32, 24, [0xff, 0xff00, 0xff_0000], ImageOrder::LSB_FIRST),
                (32, 24, [0xff_0000, 0xff00, 0xff], ImageOrder::MSB_FIRST),
            ] {
                let kind = Kind {
                    bits,
                    depth,
                    masks,
                    order,
                    ..Kind::default()
                };
                repaints_alike(kind, false);
            }
        },
    );
}

#[test]
fn memory_stays_as_it_is_until_the_server_has_read_it() {
    sealed(
        &name("memory_stays_as_it_is_until_the_server_has_read_it"),
        || {
            let kind = Kind {
                holds_answers: true,
                ..Kind::default()
            };
            let started = Server::start(kind);
            let server = started.0.clone();
            run(started, RepaintMode::Damage, |step, server| {
                let changes = Cell::new(0);
                timer::every(Duration::from_millis(2), move || {
                    changes.set(changes.get() + 1);
                    step.set(changes.get() % STEPS);
                    if changes.get() % 9 == 0 {
                        server.finish_reading();
                    }
                    if server.kept().puts.len() > 12 {
                        window::close();
                    }
                })
                .detach();
            })
            .expect("the app runs to its end");
            assert!(
                !server.kept().torn,
                "memory changed while the server read it"
            );
        },
    );
}

#[test]
fn a_part_that_the_server_lost_shows_again_without_a_frame() {
    sealed(
        &name("a_part_that_the_server_lost_shows_again_without_a_frame"),
        || {
            for shm in [Some((1, 2)), None] {
                let started = Server::start(Kind {
                    shm,
                    ..Kind::default()
                });
                let server = started.0.clone();
                let lost = PixelRect {
                    x: 3,
                    y: 4,
                    width: 20,
                    height: 10,
                };
                run(started, RepaintMode::Damage, move |_, server| {
                    when_put(&server.clone(), 0, move || {
                        let before = server.kept().windows[0].1.clone();
                        server.cover_and_uncover(lost);
                        let server = server.clone();
                        when_put(&server.clone(), 1, move || {
                            let after = server.kept().windows[0].1.clone();
                            assert!(before == after, "the lost part differs");
                            window::close();
                        });
                    });
                })
                .expect("the app runs to its end");
                assert_eq!(server.kept().puts[1].rect, lost, "a frame was drawn");
            }
        },
    );
}

#[test]
fn a_small_change_sends_a_small_part() {
    sealed(&name("a_small_change_sends_a_small_part"), || {
        let started = Server::start(Kind::default());
        let server = started.0.clone();
        run(started, RepaintMode::Damage, |step, server| {
            when_put(&server.clone(), 0, move || {
                step.set(1);
                when_put(&server, 1, window::close);
            });
        })
        .expect("the app runs to its end");
        let kept = server.kept();
        let area = kept.puts[1..].iter().map(|put| put.rect.area());
        let area = area.sum::<u64>();
        let whole = u64::from(SIZE.0 * SIZE.1);
        assert!((1..whole / 4).contains(&area), "{area} pixels were sent");
    });
}

#[test]
fn a_killed_server_ends_the_run_after_the_cleanup() {
    sealed(
        &name("a_killed_server_ends_the_run_after_the_cleanup"),
        || {
            let cleanups = Rc::new(Cell::new(0));
            let counted = Rc::clone(&cleanups);
            let ended = run(
                Server::start(Kind::default()),
                RepaintMode::Damage,
                move |_, server| {
                    Owner::on_cleanup(move || counted.set(counted.get() + 1));
                    when_put(&server.clone(), 0, move || server.kill());
                },
            );
            assert!(
                matches!(ended, Err(PlatformError::Disconnected)),
                "{ended:?}"
            );
            assert_eq!(cleanups.get(), 1);
        },
    );
}

#[test]
fn a_screen_with_a_palette_is_not_supported() {
    sealed(&name("a_screen_with_a_palette_is_not_supported"), || {
        let kind = Kind {
            bits: 8,
            depth: 8,
            class: VisualClass::PSEUDO_COLOR,
            masks: [0; 3],
            ..Kind::default()
        };
        let ended = run(Server::start(kind), RepaintMode::Damage, |_, _| {});
        assert!(matches!(
            ended,
            Err(PlatformError::Unsupported(Capability::Toplevel))
        ));
    });
}

#[test]
fn the_window_has_the_scale_of_the_text() {
    sealed(&name("the_window_has_the_scale_of_the_text"), || {
        let kind = Kind {
            resources: b"*color: red\nXft.dpi:\t144\nXft.dpi: 96\n".to_vec(),
            ..Kind::default()
        };
        let started = Server::start(kind);
        let server = started.0.clone();
        run(started, RepaintMode::Damage, |_, server| {
            when_put(&server, 0, window::close);
        })
        .expect("the app runs to its end");
        let kept = server.kept();
        assert_eq!((kept.gone[0].width, kept.gone[0].height), (90, 66));
    });
}
