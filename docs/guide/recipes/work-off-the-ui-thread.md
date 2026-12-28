# Work off the UI thread

<p class="lead">A long job belongs on a thread, and its report belongs in a channel: signals live on the interface thread, so the worker cannot write one. The [channel](/guide/signals#messages-from-other-threads) hands the thread a sender, the frame drains the queue before it draws, and the handler writes the signals like any other application code. This page simulates a file export, reports progress, and supports cancellation.</p>

This is a native recipe: `std::thread` is the worker. On the web build there are no threads. Split the same job into steps of a [task](/guide/signals#async-work) with a `yield_now` between them, and keep the interface code below unchanged.

## The job and its messages

The sample sleeps in place of writing each chunk. The thread reports through one enum. `send` returns the value back when the receiving side is gone, so the worker returns on the first failed progress report:

```rust
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use smudge::core::channel::UiSender;

enum Export {
    Progress(f32),
    Done(String),
}

fn spawn_export(
    path: String,
    sender: UiSender<Export>,
    cancelled: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for chunk in 0..40 {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            if sender.send(Export::Progress(chunk as f32 / 40.0)).is_err() {
                return;
            }
        }
        sender.send(Export::Done(format!("Saved {path}"))).ok();
    })
}
```

Only the first value of a burst asks the window for a frame. Reports queued behind it need no additional wake until the queue drains.

## The view that starts it

The channel is created where the application is above the running code, here in the view the build closure returns. The handler matches the events into signals: the progress bar reads one, the status line another. The cancel flag is an `AtomicBool` the thread checks between chunks, and the handler consults it too, so a report already in flight when the user pressed Cancel does not overwrite the cancelled state:

```rust
use smudge::core::channel::channel;
use smudge::prelude::*;
use smudge::widgets::progress;

fn export_report(
    cancelled: Arc<AtomicBool>,
    share: RwSignal<Option<f32>>,
    busy: RwSignal<bool>,
    status: RwSignal<String>,
) -> UiSender<Export> {
    channel(move |event: Export| {
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        match event {
            Export::Progress(chunk) => share.set(Some(chunk)),
            Export::Done(message) => {
                share.set(Some(1.0));
                busy.set(false);
                status.set(message);
            }
        }
    })
}

fn export_view(path: String) -> Element<Panel> {
    let share = RwSignal::new(None::<f32>);
    let busy = RwSignal::new(true);
    let status = RwSignal::new(format!("Exporting {path}"));
    let cancelled = Arc::new(AtomicBool::new(false));

    let report = export_report(cancelled.clone(), share.clone(), busy.clone(), status.clone());
    spawn_export(path, report, cancelled.clone());

    let halt = cancelled.clone();
    let cancelled_status = status.clone();
    let cancelled_share = share.clone();
    let cancelled_busy = busy.clone();
    column()
        .gap(12.0)
        .child(progress(move || share.get()).accessible_label("Export progress"))
        .child(label(move || status.get()))
        .child(
            button("Cancel")
                .disabled(move || !busy.get())
                .on_press(move || {
                    halt.store(true, Ordering::Relaxed);
                    cancelled_share.update(|share| *share = share.or(Some(0.0)));
                    cancelled_busy.set(false);
                    cancelled_status.set(String::from("Cancelled"));
                }),
        )
}
```

The flag takes effect at the next chunk boundary. In a real export, decide how to clean up a partial file before returning. While no share has arrived, the progress bar shows a task of unknown length and keeps moving. Cancel therefore gives the bar a known share: the last one reported, or zero when none was. The bar stops there, the status reads Cancelled, and the button disables itself, as it does once the job is done.

## Without progress

A job that reports only its end needs neither the enum nor the channel. `spawn_blocking` runs it on a thread that the app shares with [other tasks](/guide/signals#async-work), and the task that awaits it writes the signals:

```rust
use smudge::core::task::{spawn, spawn_blocking};

fn save_view(path: String) -> Element<Panel> {
    let status = RwSignal::new(format!("Exporting {path}"));
    let shown = status.clone();
    spawn(async move {
        status.set(spawn_blocking(move || write_file(&path)).await);
    })
    .detach();
    column().child(label(move || shown.get()))
}
```

Here `write_file` returns the text to show. If the view goes away before the closure started, the file is never written. Call `detach` on what `spawn_blocking` returns if it has to be written in any case.

## The window

`main` only opens the window. The job starts when the view builds:

```rust
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Export")
            .size(Size::new(320.0, 140.0))
            .clear_color(Color::WHITE),
        || export_view(String::from("island.map")),
        |_| {},
    )
}
```

Keep the channel inside the view the way this one is, and it closes with the owner it was created under. A view that unmounts, or the window closing, stops the channel, and every later `send` comes back. The worker stops when a progress report cannot reach the view.
