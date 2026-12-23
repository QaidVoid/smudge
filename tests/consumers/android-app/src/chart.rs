//! A live chart of ten seconds, whose samples come from a thread of their own.

use std::thread;
use std::time::{Duration, Instant};

use smudge::core::channel::{UiSender, channel};
use smudge::prelude::*;
use smudge::widgets::chart::{LiveSeries, live_line};

const RATE: u32 = 60;

/// Shows the chart over the whole width and starts the thread.
pub(crate) fn view() -> impl IntoElement + 'static {
    let series = LiveSeries::new(10 * RATE as usize);
    let samples = series.clone();
    let sender = channel(move |sample| samples.push(Some(sample)));
    thread::spawn(move || measure(&sender));
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .justify_content(Justify::Center)
        .child(
            live_line(&series)
                .accessible_label("Pulse")
                .height(px(160.0)),
        )
}

/// Sends a pulse of 75 beats a minute until the app closes.
fn measure(sender: &UiSender<f32>) {
    let start = Instant::now();
    for number in 1_u32.. {
        let beat = (number % (RATE * 4 / 5)) as f32;
        let bump = |center: f32, width: f32| (-((beat - center) / width).powi(2)).exp();
        let drift = (number as f32 * 0.002).sin();
        let sample = 512.0 + drift + 4.0 * bump(12.0, 4.0) + 1.5 * bump(26.0, 6.0);
        if sender.send(sample).is_err() {
            return;
        }
        let next = start + Duration::from_secs(1) * number / RATE;
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
}
