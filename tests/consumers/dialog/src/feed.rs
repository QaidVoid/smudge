//! The progress that a script writes to the standard input.

use std::io::{BufRead, BufReader, Read};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use smudge::core::channel::UiSender;

/// How much of a line is read at once. A longer one counts as several.
const LONGEST_LINE: u64 = 64 * 1024;

/// What a script said about its task so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// How much of the task is done, from 0 to 1, or `None` if nobody knows.
    pub share: Option<f32>,
    /// The text to show in place of the one of the command line.
    pub text: Option<String>,
    /// Whether the input is over.
    pub ended: bool,
}

impl Progress {
    /// Takes in a `line` and returns whether it changed something.
    ///
    /// ```
    /// use dialog::feed::Progress;
    ///
    /// let mut progress = Progress::default();
    /// assert!(progress.read("40\n"));
    /// assert!(progress.read("# Copying"));
    /// assert!(!progress.read("cp: 3 files"));
    /// assert_eq!(progress.share, Some(0.4));
    /// assert_eq!(progress.text.as_deref(), Some("Copying"));
    /// ```
    pub fn read(&mut self, line: &str) -> bool {
        let line = line.trim();
        let before = self.clone();
        if let Some(text) = line.strip_prefix('#') {
            self.text = Some(text.trim_start().to_owned());
        } else {
            let number = line.strip_suffix('%').unwrap_or(line).parse::<f32>();
            if let Some(percent) = number.ok().filter(|percent| percent.is_finite()) {
                self.share = Some(percent.clamp(0.0, 100.0) / 100.0);
            }
        }
        *self != before
    }
}

/// Reads `input` on a thread of its own and sends what it says to `sender`.
///
/// What the app has not taken yet is replaced by the next state, so a script
/// that writes faster than the window draws fills no memory.
pub fn follow(input: impl Read + Send + 'static, start: Progress, sender: UiSender<Latest>) {
    thread::spawn(move || {
        let latest = Latest(Arc::new(Mutex::new((start, false))));
        let mut input = BufReader::new(input);
        let mut line = Vec::new();
        loop {
            line.clear();
            let read = (&mut input).take(LONGEST_LINE).read_until(b'\n', &mut line);
            let ended = !matches!(read, Ok(count) if count > 0);
            let sent = latest.change(|progress| {
                if ended {
                    progress.ended = true;
                    return true;
                }
                progress.read(&String::from_utf8_lossy(&line))
            });
            if (sent && sender.send(latest.clone()).is_err()) || ended {
                return;
            }
        }
    });
}

/// The last state that a script told of, and whether the app was sent for it.
#[derive(Clone)]
pub struct Latest(Arc<Mutex<(Progress, bool)>>);

impl Latest {
    /// Returns the state for the app to show.
    pub fn take(&self) -> Progress {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.1 = false;
        state.0.clone()
    }

    /// Changes the state, and returns whether the app has to be sent for it.
    fn change(&self, change: impl FnOnce(&mut Progress) -> bool) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state.0) && !std::mem::replace(&mut state.1, true)
    }
}
