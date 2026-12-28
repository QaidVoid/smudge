//! Mirrors docs/guide/signals.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]
#![allow(clippy::unnecessary_map_or)] // samples stay as the page shows them

use smudge::prelude::*;


#[test]
fn basics() {
    use smudge::prelude::*;
    
    let count = RwSignal::new(0_u32);
    
    count.set(5);                       // replace the value
    count.update(|n| *n += 1);          // change it in place
    let now = count.get();              // read a copy (needs Clone)
    let len = count.with(|n| n.to_string().len()); // read by reference
}

#[test]
fn binds() {
    let count = RwSignal::new(0_u32);
    let press = count.clone();
    let shown = count.clone();
    
    let ui = column()
        .child(button("Add").on_press(move || press.update(|n| *n += 1)))
        .child(label(move || format!("{}", shown.get())));
}

#[test]
fn chip() {
    let selected = RwSignal::new(false);
    let shown = selected.clone();
    
    let chip = panel()
        .size(Size::new(80.0, 28.0))
        .corner_radius(8.0)
        .background(move || {
            if shown.get() { Color::rgb(212, 255, 63) } else { Color::rgb(42, 46, 55) }.into()
        })
        .on_press(move || selected.update(|on| *on = !*on));
}

#[test]
fn set_both() {
    let first = RwSignal::new(String::new());
    let last = RwSignal::new(String::new());
    first.set(String::from("Ada"));
    last.set(String::from("Lovelace"));
    // One frame later, a label that reads both shows "Ada Lovelace" once.
}

#[test]
fn memo() {
    let filter = RwSignal::new(String::new());
    let needle = filter.clone();
    let matches = Memo::new(move || {
        let needle = needle.get();
        (0..100_000)
            .filter(|index| format!("Item {index:05}").contains(needle.as_str()))
            .count()
    });
    let counted = matches.clone();
    let summary = label(move || format!("{} matches", counted.get()));
}

#[test]
fn state_struct() {
    use smudge::prelude::*;

    #[derive(Clone)]
    struct ContactForm {
        name: RwSignal<String>,
        email: RwSignal<String>,
    }

    impl ContactForm {
        fn preview(&self) -> String {
            format!("{} <{}>", self.name.get(), self.email.get())
        }

        fn clear(&self) {
            self.name.update(String::clear);
            self.email.update(String::clear);
        }
    }

    let state = ContactForm {
        name: RwSignal::new(String::new()),
        email: RwSignal::new(String::new()),
    };
    let preview = state.clone();
    let clear = state.clone();

    let form = column()
        .child(text_input(state.name).accessible_label("Name"))
        .child(text_input(state.email).accessible_label("Email"))
        .child(label(move || preview.preview()))
        .child(button("Clear").on_press(move || clear.clear()));
}

#[test]
fn effect() {
    let count = RwSignal::new(0_u32);
    let saved = count.clone();
    let _effect = RenderEffect::new(move || {
        println!("count is now {}", saved.get());
    });
}

#[test]
fn context() {
    use smudge::core::reactive::{provide_context, use_context};

    #[derive(Clone)]
    struct Settings { compact: bool }

    provide_context(Settings { compact: true });
    // Further down the tree:
    let compact = use_context::<Settings>().map_or(false, |s| s.compact);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_task_counts_lines() {
    use smudge::core::task::{spawn, spawn_blocking};
    
    let lines = RwSignal::new(None::<usize>);
    let shown = lines.clone();
    
    let build = move || {
        column()
            .child(button("Count the lines").on_press(move || {
                let lines = lines.clone();
                spawn(async move {
                    let text = spawn_blocking(|| std::fs::read_to_string("notes.txt")).await;
                    lines.set(text.ok().map(|text| text.lines().count()));
                })
                .detach();
            }))
            .child(label(move || match shown.get() {
                Some(count) => format!("{count} lines"),
                None => String::from("Not counted yet"),
            }))
    };
}

fn a_task_sleeps() {
    use std::time::Duration;
    
    use smudge::core::task::{sleep, spawn};
    
    let status = RwSignal::new("Copied");
    let hide = status.clone();
    spawn(async move {
        sleep(Duration::from_secs(2)).await;
        hide.set("");
    })
    .detach();
}

#[cfg(target_arch = "wasm32")]
fn a_task_awaits_a_promise() {
    use smudge::core::task::spawn;
    use web_sys::js_sys::futures::JsFuture;
    
    let status = RwSignal::new(String::from("Loading"));
    let shown = status.clone();
    spawn(async move {
        let Some(window) = web_sys::window() else { return };
        let reply = JsFuture::from(window.fetch_with_str("/news.json")).await;
        shown.set(String::from(if reply.is_ok() { "Loaded" } else { "Offline" }));
    })
    .detach();
}

fn load_lines() -> Vec<String> { Vec::new() }
fn log_view() -> Element<Panel> { panel() }
#[test]
fn messages() {
    use smudge::core::channel::channel;
    
    let lines = RwSignal::new(Vec::<String>::new());
    
    let build = move || {
        let apply = channel(move |incoming: Vec<String>| {
            lines.update(|all| all.extend(incoming));
        });
        std::thread::spawn(move || {
            let _ = apply.send(load_lines());
        });
        log_view()
    };
}

mod a_plain_struct_in_one_signal {
    use smudge::prelude::*;

    use std::rc::Rc;

    struct Item {
        id: u32,
        name: String,
    }

    enum Message {
        Record,
        Rename { id: u32, name: String },
    }

    struct State {
        count: u32,
        second: u64,
        items: Rc<[Item]>,
    }

    impl State {
        /// Applies one message of the worker thread.
        fn apply(&mut self, message: Message) {
            match message {
                Message::Record => self.count += 1,
                Message::Rename { id, name } => {
                    self.items = self
                        .items
                        .iter()
                        .map(|item| Item {
                            id: item.id,
                            name: if item.id == id { name.clone() } else { item.name.clone() },
                        })
                        .collect();
                }
            }
        }

        /// Sets the second the clock shows.
        fn set_second(&mut self, second: u64) {
            self.second = second;
        }
    }

    /// The name of the item `id`, or nothing when no item has that id.
    fn name_of(items: &[Item], id: u32) -> String {
        items
            .iter()
            .find(|item| item.id == id)
            .map_or_else(String::new, |item| item.name.clone())
    }

    /// What the worker thread receives, as a port of the application's
    /// socket.
    fn listen() -> impl Iterator<Item = Message> {
        std::iter::empty()
    }

    /// The page's signal and view, so the web build compiles them too. The
    /// test below runs the same code.
    fn view() {

        let state = RwSignal::new(State {
            count: 0,
            second: 0,
            items: Rc::from([
                Item { id: 1, name: "One".to_owned() },
                Item { id: 2, name: "Two".to_owned() },
                Item { id: 3, name: "Three".to_owned() },
            ]),
        });

        use std::time::Duration;

        use smudge::core::channel::channel;
        use smudge::core::timer;
        use smudge::widgets::virtual_list_keyed;

        let build = move || {
            let updated = state.clone();
            let apply = channel(move |message| updated.update(|state| state.apply(message)));
            let _worker = std::thread::spawn(move || {
                for message in listen() {
                    if apply.send(message).is_err() {
                        break;
                    }
                }
            });

            let started = timer::now();
            let ticking = state.clone();
            timer::every(Duration::from_millis(100), move || {
                let second = (timer::now() - started).as_secs();
                if second != ticking.with(|state| state.second) {
                    ticking.update(|state| state.set_second(second));
                }
            })
            .detach();

            let (counted, timed, items) = (state.clone(), state.clone(), state.clone());
            column()
                .child(label(move || format!("{} recorded", counted.with(|state| state.count))))
                .child(label(move || format!("{} s", timed.with(|state| state.second))))
                .child(virtual_list_keyed(
                    move || items.with(|state| state.items.clone()),
                    |item| item.id,
                    24.0,
                    move |item| {
                        let (items, id) = (state.clone(), item.id);
                        label(move || items.with(|state| name_of(&state.items, id)))
                    },
                ))
                .height(px(120.0))
        };
    }

    #[cfg(not(target_arch = "wasm32"))]
    mod follows_its_writers {
        use std::cell::Cell;
        use std::rc::Rc;
        use std::sync::{Mutex, mpsc};
        use std::time::Instant;

        use smudge::core::app::{App, AppConfig, RepaintMode};
        use smudge::core::timer::VirtualClock;
        use smudge::prelude::*;

        use super::{Item, Message, State, name_of};

        /// The messages the worker thread takes when it starts, with the
        /// channel that hears that it forwarded one.
        static SOURCE: Mutex<Option<(mpsc::Receiver<Message>, mpsc::Sender<()>)>> =
            Mutex::new(None);

        /// What the worker thread receives: the test's messages, each
        /// acknowledged once the worker comes back for the next, which is
        /// after it forwarded the last.
        fn listen() -> impl Iterator<Item = Message> {
            let (incoming, forwarded) = SOURCE
                .lock()
                .expect("the source mutex is not poisoned")
                .take()
                .expect("the test sets the source before the build closure runs");
            let mut pending = false;
            std::iter::from_fn(move || {
                if pending {
                    let _ = forwarded.send(());
                }
                pending = true;
                incoming.recv().ok()
            })
        }

        /// The text of every label of the app, in order.
        fn texts(app: &mut App) -> Vec<String> {
            app.semantics_nodes()
                .into_iter()
                .filter_map(|node| node.value)
                .collect()
        }

        #[test]
        fn a_plain_struct_in_one_signal_follows_its_writers() {
            TextSystem::bundled_only().install();

            let state = RwSignal::new(State {
                count: 0,
                second: 0,
                items: Rc::from([
                    Item { id: 1, name: "One".to_owned() },
                    Item { id: 2, name: "Two".to_owned() },
                    Item { id: 3, name: "Three".to_owned() },
                ]),
            });

            let (commands, incoming) = mpsc::channel::<Message>();
            let (forwarded, received) = mpsc::channel::<()>();
            *SOURCE.lock().expect("the source mutex is not poisoned") = Some((incoming, forwarded));
            // Count wakes to distinguish a tick that wrote nothing from a
            // write that woke bindings without changing the displayed second.
            let (probed, wakes) = (state.clone(), Rc::new(Cell::new(0u32)));
            let clock = VirtualClock::new(Instant::now());
            let counted = wakes.clone();

            use std::time::Duration;

            use smudge::core::channel::channel;
            use smudge::core::timer;
            use smudge::widgets::virtual_list_keyed;

            let build = move || {
                let updated = state.clone();
                let apply = channel(move |message| updated.update(|state| state.apply(message)));
                let _worker = std::thread::spawn(move || {
                    for message in listen() {
                        if apply.send(message).is_err() {
                            break;
                        }
                    }
                });

                let started = timer::now();
                let ticking = state.clone();
                timer::every(Duration::from_millis(100), move || {
                    let second = (timer::now() - started).as_secs();
                    if second != ticking.with(|state| state.second) {
                        ticking.update(|state| state.set_second(second));
                    }
                })
                .detach();

                let (counted, timed, items) = (state.clone(), state.clone(), state.clone());
                column()
                    .child(label(move || format!("{} recorded", counted.with(|state| state.count))))
                    .child(label(move || format!("{} s", timed.with(|state| state.second))))
                    .child(virtual_list_keyed(
                        move || items.with(|state| state.items.clone()),
                        |item| item.id,
                        24.0,
                        move |item| {
                            let (items, id) = (state.clone(), item.id);
                            label(move || items.with(|state| name_of(&state.items, id)))
                        },
                    ))
                    .height(px(120.0))
            };

            let mut app = App::with_clock(
                AppConfig {
                    viewport: Size { width: 240.0, height: 120.0 },
                    scale: 1.0,
                    clear_color: Color::WHITE.into(),
                    repaint: RepaintMode::Damage,
                },
                clock.clone().into(),
                move || {
                    RenderEffect::new(move || {
                        probed.with(|_| ());
                        wakes.set(wakes.get() + 1);
                    });
                    build()
                },
            );
            let deliver = |message: Message| {
                commands.send(message).expect("the worker is listening");
                received
                    .recv_timeout(Duration::from_secs(30))
                    .expect("the worker forwarded the message");
            };
            let wakes_in_frame = |app: &mut App| {
                let before = counted.get();
                app.frame();
                counted.get() - before
            };
            let idle_tick = |app: &mut App| {
                clock.advance(Duration::from_millis(100));
                let before = counted.get();
                app.frame();
                assert_eq!(
                    app.next_deadline(),
                    Some(clock.now() + Duration::from_millis(100)),
                    "the tick ran and asked for the next"
                );
                counted.get() - before
            };

            // The list mounts its rows on the frame after it is laid out.
            app.frame();
            app.frame();
            assert_eq!(texts(&mut app), ["0 recorded", "0 s", "One", "Two", "Three"]);
            let second_row = app
                .semantics_nodes()
                .into_iter()
                .find(|node| node.value.as_deref() == Some("Two"))
                .expect("the second row shows")
                .id;

            deliver(Message::Record);
            assert_eq!(wakes_in_frame(&mut app), 1);
            assert_eq!(texts(&mut app)[..1], ["1 recorded"]);

            deliver(Message::Rename { id: 2, name: "Deux".to_owned() });
            assert_eq!(wakes_in_frame(&mut app), 1);
            assert_eq!(texts(&mut app)[2..], ["One", "Deux", "Three"]);
            let row = app
                .semantics_nodes()
                .into_iter()
                .find(|node| node.id == second_row)
                .expect("the same row stays mounted");
            assert_eq!(row.value.as_deref(), Some("Deux"));

            assert_eq!(idle_tick(&mut app), 0, "a tick that found nothing new woke nothing");
            assert_eq!(texts(&mut app)[1].as_str(), "0 s");
            assert_eq!(app.stats().nodes_painted, 0, "and the frame repainted no node");

            for _ in 0..8 {
                assert_eq!(idle_tick(&mut app), 0, "a tick that found nothing new woke nothing");
            }

            clock.advance(Duration::from_millis(100));
            assert_eq!(
                (wakes_in_frame(&mut app), texts(&mut app)[1].as_str()),
                (1, "1 s"),
                "the tick that found a new second woke it once"
            );
        }
    }
}

#[test]
fn waiting_before_acting_on_an_input() {
    use smudge::prelude::*;

    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use smudge::core::timer::TimerHandle;

    let query = RwSignal::new(String::new());
    let results = RwSignal::new(Vec::<String>::new());
    let searched = RwSignal::new(None::<String>);
    let waiting = Rc::new(RefCell::new(None::<TimerHandle>));

    use smudge::core::timer;

    let build = move || {
        let (pending, shown) = (query.clone(), results.clone());
        let (waiting, searched) = (Rc::clone(&waiting), searched.clone());
        let _debounce = RenderEffect::new(move || {
            let text = pending.get();
            let (shown, latest, searched) = (shown.clone(), pending.clone(), searched.clone());
            *waiting.borrow_mut() = Some(timer::after_cancellable(
                Duration::from_millis(250),
                move || {
                    let current = latest.with(|query| query == &text);
                    let fresh = searched.with(|searched| searched.as_ref() != Some(&text));
                    if current && fresh {
                        shown.set(search(&text));
                        searched.set(Some(text.clone()));
                    }
                },
            ));
        });

        let (typed, count) = (query.clone(), results.clone());
        column()
            .child(text_input(typed))
            .child(label(move || format!("{} results", count.with(Vec::len))))
    };
}

/// The rows that match `query`, as a search of an index would return them.
fn search(query: &str) -> Vec<String> {
    vec![format!("hit for {query}")]
}

#[cfg(not(target_arch = "wasm32"))]
mod a_search_waits_for_the_last_keystroke {
    use std::cell::Cell;
    use std::time::Instant;

    use smudge::core::app::{App, AppConfig, RepaintMode};
    use smudge::core::timer::VirtualClock;
    use smudge::prelude::*;

    thread_local! {
        /// How many times the search ran.
        static RUNS: Cell<u32> = const { Cell::new(0) };
    }

    /// The page's search, which counts its runs.
    fn search(query: &str) -> Vec<String> {
        RUNS.set(RUNS.get() + 1);
        super::search(query)
    }

    #[test]
    fn a_search_waits_for_the_last_keystroke() {
        TextSystem::bundled_only().install();

        use std::cell::RefCell;
        use std::rc::Rc;
        use std::time::Duration;

        use smudge::core::timer::TimerHandle;

        let query = RwSignal::new(String::new());
        let results = RwSignal::new(Vec::<String>::new());
        let searched = RwSignal::new(None::<String>);
        let waiting = Rc::new(RefCell::new(None::<TimerHandle>));

        let (typed, shown) = (query.clone(), results.clone());

        use smudge::core::timer;

        let build = move || {
            let (pending, shown) = (query.clone(), results.clone());
            let (waiting, searched) = (Rc::clone(&waiting), searched.clone());
            let _debounce = RenderEffect::new(move || {
                let text = pending.get();
                let (shown, latest, searched) = (shown.clone(), pending.clone(), searched.clone());
                *waiting.borrow_mut() = Some(timer::after_cancellable(
                    Duration::from_millis(250),
                    move || {
                        let current = latest.with(|query| query == &text);
                        let fresh = searched.with(|searched| searched.as_ref() != Some(&text));
                        if current && fresh {
                            shown.set(search(&text));
                            searched.set(Some(text.clone()));
                        }
                    },
                ));
            });

            let (typed, count) = (query.clone(), results.clone());
            column()
                .child(text_input(typed))
                .child(label(move || format!("{} results", count.with(Vec::len))))
        };

        let clock = VirtualClock::new(Instant::now());
        let mut app = App::with_clock(
            AppConfig {
                viewport: Size { width: 240.0, height: 120.0 },
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            clock.clone().into(),
            build,
        );
        let type_into = |app: &mut App, text: &str| {
            typed.set(text.to_owned());
            app.frame();
        };

        app.frame();
        type_into(&mut app, "s");
        clock.advance(Duration::from_millis(100));
        type_into(&mut app, "sm");
        assert_eq!(
            app.next_deadline(),
            Some(clock.now() + Duration::from_millis(250)),
            "each keystroke replaces the wait"
        );
        clock.advance(Duration::from_millis(100));

        // The last keystroke lands 1 ms before the wait of the text before
        // ends, and the next frame fires that timer before the effect
        // replaces its handle.
        clock.advance(Duration::from_millis(149));
        typed.set("smu".to_owned());
        clock.advance(Duration::from_millis(1));
        app.frame();
        assert_eq!(
            (RUNS.get(), shown.with(Vec::len)),
            (0, 0),
            "nothing ran while the typing went on"
        );

        clock.advance(Duration::from_millis(249));
        app.frame();
        assert_eq!(
            (RUNS.get(), shown.with(Vec::len)),
            (0, 0),
            "the wait starts again at each keystroke"
        );

        clock.advance(Duration::from_millis(1));
        app.frame();
        assert_eq!(
            (RUNS.get(), shown.with(|results| results.clone())),
            (1, vec!["hit for smu".to_owned()]),
            "the search ran once, for the last text, after the wait"
        );

        // The text comes back to one searched already before the wait of the
        // text between ends, so the next wait is for that text again.
        clock.advance(Duration::from_millis(100));
        type_into(&mut app, "smud");
        clock.advance(Duration::from_millis(249));
        typed.set("smu".to_owned());
        clock.advance(Duration::from_millis(1));
        app.frame();
        assert_eq!(RUNS.get(), 1, "the timer of the text between ran nothing");
        assert_eq!(
            app.next_deadline(),
            Some(clock.now() + Duration::from_millis(250)),
            "and the text it returned to waits again"
        );

        // An edit and its undo within the frame that fires the wait of the
        // text they return to.
        clock.advance(Duration::from_millis(249));
        typed.set("smud".to_owned());
        clock.advance(Duration::from_millis(1));
        typed.set("smu".to_owned());
        app.frame();
        assert_eq!(
            (RUNS.get(), shown.with(Vec::len)),
            (1, 1),
            "a text searched already is not searched again"
        );
        assert_eq!(
            app.next_deadline(),
            Some(clock.now() + Duration::from_millis(250)),
            "and that frame started a new wait"
        );

        clock.advance(Duration::from_millis(250));
        app.frame();
        assert_eq!(
            (RUNS.get(), shown.with(|results| results.clone())),
            (1, vec!["hit for smu".to_owned()]),
            "nor when the wait that frame started ends"
        );
    }
}
