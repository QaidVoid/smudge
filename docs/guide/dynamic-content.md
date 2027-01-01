# Dynamic content

<p class="lead">The tree is built once, but parts of it can come and go. `show` mounts a subtree while a condition holds, `for_each` keeps one child per item of a list, and `virtual_list` handles lists too long to mount at all.</p>

## Conditional content with `show`

```rust
use smudge::prelude::*;

let signed_in = RwSignal::new(false);
let when = signed_in.clone();
let toggle = signed_in.clone();

let page = column()
    .child(button("Sign in or out").on_press(move || toggle.update(|on| *on = !*on)))
    .child(show(move || when.get(), || label("Welcome back")));
```

`show(when, build)` mounts what `build` returns while `when` is true and removes it while it is false. Only `when` is a binding. `build` runs once each time the child mounts, under an owner of its own, so any signal it creates lives exactly as long as the child and is freed when the child is removed.

To hide something without unmounting it, which keeps its state and is cheaper to toggle often, bind `hidden` instead:

```rust
let details = column().hidden(move || !expanded.get());
```

Once a frame hides a container or starts its exit fade, its entire subtree stops taking input. Even with a saved widget ID, `App::press` and `App::press_link` return `false`. A pointer lock in that subtree stops receiving raw motion. Its request can take effect again when the container returns. After unmounting, the old ID stays invalid.

Captured controls and drag observers skip moves while hidden or fading out. If the button comes up while the control is withdrawn, the press is cancelled. The control hears `on_pointer_cancel` or, if it has no cancellation handler and is still enabled, `on_pointer_up` for cleanup. Register `on_pointer_cancel` if `on_pointer_up` activates the control.

Button holders still hear `on_button_up`, and drag observers still hear `Drag::Ended` if they remain mounted when the gesture ends.

Disabling a container leaves its enabled children interactive. Setting opacity to zero changes only how the subtree paints.

## Lists with `for_each`

```rust
#[derive(Clone)]
struct Task { id: u32, title: String }

let tasks = RwSignal::new(vec![
    Task { id: 1, title: String::from("Write the docs") },
    Task { id: 2, title: String::from("Ship v0.1") },
]);
let listed = tasks.clone();

let rows = for_each(
    move || listed.get(),
    |task| task.id,
    |task| label(task.title).padding(px(6.0)),
);
let list = column().child(rows.direction(Direction::Column));
```

`for_each(items, key, row)` keeps one child per key:

- A key that appears mounts a new child, built by `row`.
- A key that disappears removes that child and frees everything it created.
- A key that moves keeps its child, which is reordered, not rebuilt, and keeps its state.

The children are in an element of their own, which lays them out side by side as `row` does. `direction(Direction::Column)` puts them below each other, also when the list is inside a `column`. The list takes `gap` and the other layout settings of a container too.

Each row is built once per key. If an item's content can change while its key stays, the row must read that content from a signal. A common shape is a list of keys plus a signal per item:

```rust
#[derive(Clone)]
struct Row { id: u32, done: RwSignal<bool> }

let row = |item: Row| {
    let done = item.done.clone();
    label(move || if done.get() { "done" } else { "open" }.to_owned())
};
```

Keys must be unique within the list. Debug builds check this.

The returned slot manages its own children, so do not add other children to the same element beside it. Wrap it in a `column` or `row` as above.

## Fading in and out

`enter` fades a node in when it mounts, and `exit` fades it out when `show` or `for_each` removes it, each under a spring:

```rust
let toast = show(
    move || saved.get(),
    || {
        label("Saved")
            .enter(Spring::SMOOTH)
            .exit(Spring::SNAPPY)
    },
);
```

The fade goes through the node's opacity, so its whole subtree fades as one. A node that fades out keeps its place while it fades, so nothing slides under or over it, and the rows after it move up once it is gone. It takes no input, loses the focus, and leaves the accessibility tree straight away, and it is removed once its fade ends. A key or a condition that comes back before then brings the same node back, fading in again from where it is. With reduced motion, nodes appear and go at once. A list can mount and remove rows all the time, as the virtual lists do, so only the nodes that ask for a fade get one.

A stylesheet can fade a node too, with [`fade`](/reference/stylesheets#fade). It changes only the look, so a node that comes back during its fade is built again, as it is without the rule. `enter` and `exit` go before it. [`fade-transform`](/reference/stylesheets#fade) moves the node as it fades, also when the fade is one in code.

## When part of the view fails

A panic in a handler or a binding normally ends the app. `catch_error` limits it to one part of the view and shows something else there:

```rust
let page = column()
    .child(label("Report"))
    .child(catch_error(
        report_table,
        |failure, reset| {
            let reason = failure.message().unwrap_or("unknown reason").to_owned();
            column()
                .child(label(format!("The table failed: {reason}")))
                .child(button("Try again").on_press(move || reset.reset()))
        },
    ));
```

The first closure builds the view, here with a function `report_table` that returns an element. When something inside it panics, the next frame removes the view with its signals, timers and tasks, and mounts what the second closure returns. The label above it and the rest of the app run on. `reset` builds the view again.

The boundary catches panics from:

- the closure that builds the view, and those of `show` and `for_each` inside it,
- bindings, effects and memos,
- event handlers, timers and channel handlers,
- tasks, also when the work of a `spawn_blocking` that they await panicked.

Boundaries nest, and the closest one takes the panic. A panic in the fallback goes to the next boundary outside. Without a boundary around it, a panic ends the app as before.

A signal from outside the view keeps what the failed code wrote to it, so a view that fails because of such a value fails again after a reset until the value changes.

Use `catch_error` around parts that may contain bugs you cannot rule out, such as a plugin. For a failure you expect, such as a file that is missing, return a `Result` and show the error. The boundary needs panics that unwind, so it has no effect on the web or with [`panic = "abort"`](./small-binary#the-release-profile).

## Very long lists

`for_each` mounts every item. For thousands of rows of one height, use [`virtual_list`](./widgets#virtual-list), which mounts only the rows near the viewport.
