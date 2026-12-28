# Signals

<p class="lead">State lives in signals. A widget property given a closure binds to the signals that closure reads, and a write to one of them updates exactly the properties that depend on it.</p>

## Creating and using a signal

```rust
use smudge::prelude::*;

let count = RwSignal::new(0_u32);

count.set(5);                       // replace the value
count.update(|n| *n += 1);          // change it in place
let now = count.get();              // read a copy (needs Clone)
let len = count.with(|n| n.to_string().len()); // read by reference
```

The examples on this page assume `use smudge::prelude::*;`. The prelude brings the traits for `get`, `set`, `update` and `with` into scope.

A signal handle is cheap to clone, and every clone names the same signal. Clone one for each closure that needs it, because each `move` closure takes its own handle:

```rust
let count = RwSignal::new(0_u32);
let press = count.clone();
let shown = count.clone();

let ui = column()
    .child(button("Add").on_press(move || press.update(|n| *n += 1)))
    .child(label(move || format!("{}", shown.get())));
```

`signal_local` splits a signal into a `ReadSignal` and a `WriteSignal` when you want to hand out only one side.

## Binding a property

Almost every widget property accepts either a plain value or a closure. A plain value never changes. A closure is a binding: Smudge runs it once when the widget mounts, records which signals it read, and runs it again after any of them changes.

```rust
let selected = RwSignal::new(false);
let shown = selected.clone();

let chip = panel()
    .size(Size::new(80.0, 28.0))
    .corner_radius(8.0)
    .background(move || {
        if shown.get() { Color::rgb(212, 255, 63) } else { Color::rgb(42, 46, 55) }.into()
    })
    .on_press(move || selected.update(|on| *on = !*on));
```

Color closures end in `.into()`, because a color property also accepts theme tokens and the closure returns that wider type.

What a binding costs depends on what it changes. A color change repaints the node and skips layout. A text or size change lays the affected part of the tree out again, then repaints what moved.

## When updates happen

Writes do not redraw anything by themselves. A write marks the bindings that read the signal and asks the window for a frame. At the start of that frame, the marked bindings run, in the order they were woken, and writes made while they run are picked up by the same frame. Then layout, paint and the present follow.

Several writes before a frame cost one frame:

```rust
first.set(String::from("Ada"));
last.set(String::from("Lovelace"));
// One frame later, a label that reads both shows "Ada Lovelace" once.
```

## Derived values with `Memo`

A `Memo` caches a value computed from other signals. It recomputes when read after a source changed, and it stops the update from spreading when the new value equals the old one.

```rust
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
```

Writing signals, flushing, or cleaning up owners from a memo computation, directly or through cleanup it triggers, is a logic error with unspecified results that preserve memory safety.

Use a memo when several bindings read the same derived value, or when an expensive computation should only run when its inputs really changed.

## Values that reset

Some values that the user edits belong to other data. The selected row of a list means nothing once another list is loaded. `linked_signal` creates a signal that starts again whenever its source changes:

```rust
use smudge::core::reactive::linked_signal;

let people = RwSignal::new(vec!["Ada", "Grace"]);
let source = people.clone();
let selected = linked_signal(move || source.get(), |people| people.first().copied());

selected.set(Some("Grace"));
```

The first closure reads the source, and the second one computes the value to start with. In between, the result is an ordinary `RwSignal`, so the choice of the user sticks. A write to `people` makes the next frame select the first person again.

Any write to a signal that the first closure reads counts as a change, also one that leaves the value the same. To reset only for a different value, read a `Memo` there. The signals that the second closure reads reset nothing. The connection ends with the scope that created it.

## If a binding panics

Treat a panic in a memo or binding as a programming error. To keep one part of the app from ending the rest, put it in a [`catch_error`](./dynamic-content#when-part-of-the-view-fails). Without one, a panic escapes `reactive::flush`, and writes and other side effects stay in place. If you catch it outside the flush on a build that unwinds, correct the input or disable the branch before continuing. A failed memo stays dirty, so the next read or flush can panic again.

A binding interrupted while checking its inputs goes behind the other queued bindings for the next flush. A body that already started keeps any new wakes and stays subscribed to the tracked inputs it reached. The panic itself does not replay the body.

Writing a corrected input can request a frame again, even through nested memos. The usual branch checks still apply. Equal results skip bindings that already received the value. If a binding unwinds during a tracked read, it can run on its next wake even if the result equals the old value. A binding that handles a read panic and returns normally has completed its run. This recovery assumes pure, acyclic memos and wake callbacks that just request a frame.

When a memo or binding unwinds while running or checking its inputs, Smudge treats its next run as an external update, whatever woke it. This skips special handling for hover feedback once so that a geometry change cannot be hidden. A check that finds no change leaves this rule in place until the body runs.

## If bindings form a cycle

A binding wakes itself when it writes a signal it has already read in that run. Bindings can also wake each other in a loop. Two separate limits stop bindings that keep repeating:

- **Runs in one flush.** Each binding can run 16 times in a flush. Debug builds panic when it would run again. Release builds drop that run, so the binding can keep an outdated value until one of the signals it read changes again.
- **Rounds in one frame.** A frame flushes, applies the updates and repeats until a round finds nothing left to do. Each flush starts new run counts. If no round is quiet within 16, debug builds panic. Release builds draw the state they reached and request another frame, so the cycle can go on from frame to frame.

The limits only stop bindings that repeat. A binding that never returns, or one that keeps creating new effects, can still hang the frame. Break a cycle at its source, for example by computing the value in a `Memo` instead of writing it to a signal from a binding. With the devtools feature on, the Reactive tab lists the stopped cycles with the last write that woke each one.

Debug builds also print a warning when an effect writes a signal that it read before in the same run, because that write runs it again. The warning names the place of the read and that of the write, once for each pair, even when a condition ends the loop. Read the signal with `read` there if the effect must not run again for it.

## Keeping state in a struct

When several closures use the same group of signals, collect them in a struct and derive `Clone`. Create the state once when you build the form, then clone it once for each `move` closure that needs it. A clone shares the signal handles, not a frozen copy of the current values.

```rust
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
```

The preview method reads the signals inside the label binding, so editing either input updates the preview. The clear method writes to the same signals from an event handler, so both inputs update as well.

Use a method for a cheap derived value like this preview. If several bindings share a costly calculation, create a `Memo` once and keep it alongside its source signals in the state struct. Each clone then shares the same memo instead of creating a new cache.

## A plain struct in one signal

A struct of signals is not the only shape. An application whose state is one plain struct, changed by plain methods when a message arrives or a timer fires, keeps that whole struct in a single `RwSignal` and binds its view to that signal. Nothing in the library needs a signal per field: every binding that reads the signal wakes on every write, as it would on a write to one of a struct of signals.

The state is plain: a struct, the messages that change it, and the methods that apply them.

```rust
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
```

Create the signal once outside the build closure and keep a clone of its handle for the replacement build so the count and list survive a remount. `App::remount` closes the old Smudge channel and discards its undelivered messages when the old build’s cleanup runs. In the sample, the new timer starts over, but the old worker can stay blocked in `listen()` and drop its next message when `UiSender::send` rejects it. For a shared stream, use `Owner::on_cleanup` to request cancellation and interrupt the old worker's read. Do not let the replacement read until the old worker confirms it has released the stream. For lossless delivery, use a message source that survives remount and retains messages until the handler applies them.

```rust

let state = RwSignal::new(State {
    count: 0,
    second: 0,
    items: Rc::from([
        Item { id: 1, name: "One".to_owned() },
        Item { id: 2, name: "Two".to_owned() },
        Item { id: 3, name: "Three".to_owned() },
    ]),
});
```

The build closure creates the channel and the timer inside it, where they have an owner, and returns the view. Supply a `listen` function that yields `Message` values from your application's message source. The sample's worker runs only on native targets: `std::thread::spawn` panics on `wasm32-unknown-unknown`. On the web, use a message source suited to the browser, such as a browser event callback.

```rust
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
```

What the code does:

- **Write with `update`.** The channel handler and the timer both call `update` and pass the `&mut State` to a plain method. The `Update::update` API documentation warns that reading the same signal inside `update` panics because the value is already mutably borrowed.
- **Bind with `with`.** A binding reads the struct by reference, so `State` needs no `Clone`. Every binding that reads the signal is marked by every write and reruns before the frame paints, once for all the writes since its last run. `WidgetTree::apply_layout` and `WidgetTree::apply_paint` compare old and new style values, and the label's `set_text` compares old and new text. If the value is unchanged, those functions do not mark the node dirty. A binding of the app's own, made with `Element::bind`, marks the node with what its apply function returns, so return `Dirty::Clean` if nothing changed. The sample's test checks an idle tick instead: it wakes no effect that reads the signal, and repaints no node.
- **Keep a list's items in the struct** as an `Rc<[T]>`, and return a clone of it from the items closure, as the sample does for `virtual_list_keyed`. When a write leaves the items alone, `virtual_list_keyed` sees the same allocation and skips the walk over the items' keys. A row is built when its key enters the window and stays mounted until the key leaves, so a row that must follow a change to its item reads the struct inside its own bindings. The sample's `name_of` still scans the items each time a mounted row's text binding reruns. For larger lists, keep a map keyed by ID so rows can look up items without scanning the slice. The sample's test renames the second item and asserts that its row shows the new name.
- **Keep an overlay's `open` flag out of the struct.** The flag is a signal, and the library writes it when Escape closes the overlay, as [Popups and overlays](/guide/widgets#popups-and-overlays) shows. Keep each flag as its own `RwSignal` beside the struct, and never copy its value into the struct, where the library's write would not reach.
- **Let a periodic tick read first and write only when it changed something.** As the `Update::update` API documentation notes, `update` notifies subscribers whether or not its function changed anything. An idle tick that writes wakes every binding on that signal, while one that reads with `with` and writes nothing wakes none. The sample's tick reads the second and calls `update` only when it differs from the stored one.
- **Choose a struct of signals instead** when several unrelated parts change often and each should wake only its own bindings. The state a widget owns, such as an input's text or a scroll offset, stays in a signal of its own for the same reason.

## Waiting before acting on an input

A search that runs on every keystroke wastes work on text the user is still changing. `latest` takes a time to wait and a request. It makes the request for the newest input, once that long passed on the app's clock without another input:

```rust
use std::time::Duration;

use smudge::core::task::latest;

let query = RwSignal::new(String::new());

let build = move || {
    let found = latest(Duration::from_millis(250), |text: String| async move {
        search(&text)
    });
    let (typed, wanted) = (query.clone(), found.clone());
    let _search = RenderEffect::new(move || found.run(query.get()));
    column()
        .child(text_input(typed))
        .child(label(move || {
            format!("{} results", wanted.value().map_or(0, |rows| rows.len()))
        }))
};
```

Here `search` returns a `Vec<String>`. The effect reads the query, so every edit makes it call `run` before the frame paints. Each `run` cancels the request before it, whether that still waits or runs already, so an old result never replaces a newer one. The effect also runs when the view is built, so an input left untouched searches for the empty text after the wait. To show nothing before the first keystroke, return no rows for an empty query.

The request is a future, so it can await `spawn_blocking` for a search that takes longer than a frame. The requests belong to the scope that called `latest` and end with it. [Async work](#async-work) explains when they run.

For a wait without a request, `timer::after_cancellable` runs a closure once and returns a handle. Dropping the handle cancels the timer if it has not fired.

## Effects

A `RenderEffect` runs a closure once, then again after any signal it read changes. Use it for side effects that are not widget properties, such as writing a log line or syncing a value to storage.

```rust
let saved = count.clone();
let _effect = RenderEffect::new(move || {
    println!("count is now {}", saved.get());
});
```

An effect created while the interface is being built belongs to the widget being built, and stops when that widget is removed. An effect created outside any owner lives as long as the handle you keep.

## Ownership and cleanup

The [value trait rules](https://docs.rs/smudge-core/latest/smudge_core/reactive/index.html#value-trait-implementations) apply to memo computations, to `PartialEq`, `Clone` and `Drop` for signal and memo values, to drag payload `Clone`, and to caller-provided conversions such as `Into` and `AsRef`. These must not write signals, call `flush`, select another owner, or clean up owners, even indirectly through cleanup they trigger. Doing so is a logic error. The behavior is unspecified and can include stale values, missed updates, leaks or a panic. Memory safety is preserved. Effect bodies and cleanup callbacks can still reenter the runtime.

Each application starts its own owner tree. Creating two apps inside the same `Owner::with` gives each its own context and redraw callback. Cleaning the surrounding owner leaves both apps running. A signal shared explicitly between apps still wakes the apps whose bindings read it.

If an effect constructs, configures or remounts an app, direct calls in the build or setup use the entered app’s services, including channels, timers, clock reads, clipboard, window settings and hot patch hooks. Direct signal reads there still track the calling effect. The most recently entered scope supplies services. An effect or memo uses its live creation owner, falling back to the current owner if it lacks one. An `Owner::with` block uses its own owner. Each restores its caller on return or unwind. During remount, ordinary binding application sees the caller again after the build. Deferred child builders enter their child scope. The tree enters the widget’s owner before calling its methods, input predicates or event handlers.

Use `App::configure` to create channels or other services that should survive a remount. The build and its widgets belong to a child of the app root. Remounting cleans that child and builds another. Dropping the app requests cleanup of the entire tree, even when you keep a handle from `Owner::app_root()`. If the first build unwinds, its root is cleaned up the same way. When cleanup reaches a channel, it discards queued values and later sends return `Closed`. The usual child-first order and queuing of nested cleanup requests apply.

A pending `show`, `for_each`, overlay or `KeepAlive` mount holds its builder until the frame applies it or the view is discarded. You can drop the app before its first frame. Teardown releases the queued builders without calling them. Remounting also discards mounts for the old tree and applies the new tree’s mounts before returning.

The widget tree creates an `Owner` for each mounted subtree. When `show` or `for_each` removes a widget, its owner cleans up automatically. A live owner keeps its effects running even if you drop their handles.

`Owner::cleanup` closes registration when teardown begins for that owner. It cleans each child before its parent. Each owner disconnects its signals, memos and effects before calling its own `Owner::on_cleanup` callbacks in registration order. A callback that writes and flushes can still run effects in other owners, including a parent whose nodes have yet to be disposed. It cannot rerun its own owner's effects. A body already running can finish. If a cleanup callback flushes an effect during its first run, its pending update can run after that body finishes.

Cleanup requests never nest on a thread. If a callback requests cleanup, or releases the last handle to another owner, that request joins the thread’s queue and returns immediately. The outermost cleanup finishes the current subtree, then drains requests in the order they arrived, skipping owners already cleaned. A queued owner can still accept registrations until its teardown begins.

Repeated cleanup does nothing. The runtime releases its borrow before running user code or dropping a user value. For each owner it disconnects all local nodes, releases their captures in creation order, runs the callbacks, then releases contexts in insertion order. If a running binding disposes itself, its reads and writes finish tracking before its captures drop. A context replacement is visible before the old value drops. A nested flush resets the wake flags and keeps any redraw requests that the current write still has to deliver.

On builds that unwind, cleanup finishes the remaining releases, callbacks and owners before propagating the first panic. Earlier writes stand. A panic from a destructor or clone that follows the value trait rules leaves its bookkeeping, subscriptions, queues and versions consistent. The value involved and other values released by that step may leak. If a user destructor panics during an existing unwind, Rust aborts the process. During thread exit the arena releases its remaining nodes and effect handles skip removal from the retiring arena.

Once cleanup starts, `Owner::current()` stops returning that owner, even midway through a `with` block. Calling `with` on it still runs your code and hides any outer owner until the block ends. Calling `set` on it leaves no current owner. In either case the usual rules for code without a current owner apply.

- A new `RenderEffect` runs immediately. Its handle stays on the creating thread because each thread has its own runtime. Keep its handle for as long as you want updates. Dropping it stops the effect and releases its captures once any running body finishes.
- `Owner::on_cleanup` and `provide_context` drop their arguments. A new owner starts a separate tree, as does `child()` on a cleaned owner.
- Unowned signal entries and memo computations stay in the runtime until the thread ends. Create them under a live owner when they need a shorter lifetime.

## Context

`provide_context` makes a value available to everything built below the current owner, and `use_context` reads it. For example, a settings panel can share its compact mode with nested controls without passing the setting through every function.

```rust
use smudge::core::reactive::{provide_context, use_context};

#[derive(Clone)]
struct Settings { compact: bool }

provide_context(Settings { compact: true });
// Further down the tree:
let compact = use_context::<Settings>().map_or(false, |s| s.compact);
```

## Async work

A handler must return at once, so work that takes time goes into a task. `spawn` runs a future on the thread that runs the window, inside the scope that spawned it. Between two awaits a task reads and writes signals like a handler does. `spawn_blocking` runs a closure on another thread and gives its result back to the task:

```rust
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
```

`spawn` returns a `TaskHandle`, and dropping it cancels the task. Keep the handle where a newer task should replace the older one, and call `detach` where the task may run to its end. In both cases the task also ends when its scope is cleaned up, so a task that an element of a `show` spawned never writes into a view that is gone. The scope is the element whose handler or build closure spawned the task. For a task that outlives every view, spawn it in the setup closure of `run_with`.

These futures need nothing but the app:

- **`sleep`** waits on the app's clock. A test that advances the clock sees the task go on without waiting.
- **`next_frame`** asks for a frame of the task's window and goes on once it has run, so a layout that follows from the signals written before is done. While the window is hidden it waits.
- **`yield_now`** lets the app handle input and draw between two steps of a long computation.
- **`spawn_blocking`** gives the result of a closure that runs on another thread. The web has no threads, so it does not exist there.

Any other future works as long as it brings no runtime with it, which includes the channels and locks of most async crates. A client that needs a runtime of its own keeps it on a thread, and that thread sends the results through a [channel](#messages-from-other-threads).

```rust
use std::time::Duration;

use smudge::core::task::{sleep, spawn};

let status = RwSignal::new("Copied");
let hide = status.clone();
spawn(async move {
    sleep(Duration::from_secs(2)).await;
    hide.set("");
})
.detach();
```

In a browser, a promise becomes a future with `JsFuture` from the `wasm-bindgen-futures` crate, which `web-sys` also passes on:

```rust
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
```

### When tasks run

The app polls the tasks that something woke once per turn of its event loop, whether or not a window shows it. One turn polls at most 64 tasks, and stops earlier once they took a quarter of the time between two frames. The rest goes first in the next turn, after the input that came meanwhile. A single poll is never interrupted, so a computation that takes longer than that between two awaits holds up the window. Move it into `spawn_blocking`, or put a `yield_now` between its steps.

A task that waits costs nothing, and an app whose tasks all wait sleeps. If you drive an `App` without a window or the test harness, call `App::run_tasks` before each `App::frame`. `App::next_task_step` tells when the next call is due.

### Cancelling blocking work

A cancelled task drops the future it waits for. If that is the result of `spawn_blocking` and the closure has not started, the closure never runs. A closure that has started cannot be stopped. It runs to its end, and its result is dropped. Let a long one check an `AtomicBool` between its steps, as [Work off the UI thread](/guide/recipes/work-off-the-ui-thread) shows. `Blocking::try_cancel` tells which of the two it was, and `Blocking::detach` lets the closure run in any case.

The pool has at most four threads for the whole process, and no more than the machine has cores. Image loading uses it as well. Further closures wait in the order they came. A closure that blocks for as long as the app runs, such as one that listens on a socket, belongs on a thread of its own with a channel.

## Loading data

`resource` keeps data that has to be loaded in step with the signals it depends on. The first closure returns what to load, and the second one loads it with a future that returns a `Result`:

```rust
use smudge::core::task::{loading, resource, spawn_blocking};

fn note_view(path: RwSignal<String>) -> Element<Panel> {
    let note = resource(
        move || path.get(),
        |path| spawn_blocking(move || std::fs::read_to_string(path).map_err(|error| error.to_string())),
    );
    let (shown, again) = (note.clone(), note.clone());
    column()
        .child(loading(
            &note,
            || label("Loading"),
            move || {
                let text = shown.clone();
                label(move || match text.error() {
                    Some(error) => format!("The note did not load: {error}"),
                    None => text.latest().unwrap_or_default(),
                })
            },
        ))
        .child(button("Load again").on_press(move || again.refetch()))
}
```

A write to a signal that the first closure reads cancels the load that runs and starts another one, so a slow answer for an old path never shows after the new one. `refetch` loads the same thing again. The signals that the second closure reads start nothing.

`loading` shows its first element until the first load ended, and then the second one for good. The second stays mounted while the resource loads again, so the old content stays in sight and keeps its scroll position. Read these in it:

- **`latest`** returns the value of the last load that did not fail.
- **`error`** returns why the last load failed, until one succeeds.
- **`state`** tells the first `Loading` from a later `Refreshing`, and `Ready` from `Failed`. Bind it for a spinner or a dimmed look.

The load belongs to the scope that called `resource` and ends with it.

## Messages from other threads

Signals live on the thread that runs the window, so a network reply, a line of subprocess output or a file notification cannot write one. `channel` hands the other side a `UiSender` instead. Use it when a thread sends more than one value. For a single result, a [task](#async-work) is shorter. Create the channel inside the build closure, move the sender to the thread, and the handler runs on the application's thread and writes signals like any other code:

```rust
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
```

`send` queues the value and, on the first value of a burst, wakes the window so a frame applies it; the frame drains the whole queue before anything else. A sender whose subtree was removed answers `Err`, so a worker can stop sending when the view that wanted the data is gone. Nothing polls: with no message, no frame runs.

## Rules of thumb

- Read a signal inside the closure that should rerun, not outside it. A value read outside a closure is captured once and never updates.
- Keep bindings small. A closure per property updates less than one closure that rebuilds a whole subtree.
- Write signals from the thread that runs the window. Signals are single-threaded, and a thread that has work for them sends a message instead.
