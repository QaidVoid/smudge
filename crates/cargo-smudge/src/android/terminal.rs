//! A question in the terminal whose answer nobody sees.
//!
//! The terminal shows what is typed unless a program tells it not to, and
//! keeps to that after the program ended. So a signal that would end this one
//! waits until the terminal has its settings back.

use std::fs::File;
use std::io::{Error, ErrorKind, Read};
use std::os::fd::AsFd;

/// The signals that stop the command at the question.
const STOPS: [libc::c_int; 4] = [libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGHUP];

/// The signal that lets the command rest. It waits until the question is
/// answered, or the shell would get a terminal that shows nothing.
const RESTS: libc::c_int = libc::SIGTSTP;

/// How long a signal waits at most, in microseconds.
const PATIENCE: libc::suseconds_t = 50_000;

/// Asks `question` and returns the line that is typed, without its end. The
/// question shows once the terminal has stopped showing what is typed.
///
/// # Errors
///
/// Returns why the terminal did not hide the answer or gave none.
pub(super) fn secret(question: &str) -> Result<String, Error> {
    let mut input = File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let hidden = Hidden::start()?;
    eprint!("{question}");
    let mut line = Vec::new();
    while line.last() != Some(&b'\n') {
        if hidden.is_stopped() {
            return Err(ErrorKind::Interrupted.into());
        }
        if hidden.has_input() {
            let mut part = [0; 256];
            let length = input.read(&mut part)?;
            if length == 0 {
                break;
            }
            line.extend(&part[..length]);
        }
    }
    drop(hidden);
    eprintln!();
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    String::from_utf8(line).map_err(|_| ErrorKind::InvalidData.into())
}

/// A terminal that does not show what is typed, until this is dropped. The
/// signals in [`STOPS`] and [`RESTS`] wait for that, too.
///
/// They wait for the thread that asks and for no other one, so no other thread
/// may run then. One that does would take the signal and end the command while
/// the terminal still hides what is typed.
struct Hidden {
    /// The settings of the terminal before.
    settings: libc::termios,
    /// The signals that waited before.
    signals: libc::sigset_t,
}

impl Hidden {
    /// Hides what is typed from now on, and forgets what was typed before.
    fn start() -> Result<Hidden, Error> {
        // SAFETY: both are plain data that is valid when it is zero, and the
        // calls fill them and read `held`, which all outlive the calls.
        let hidden = unsafe {
            let mut settings = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut settings) != 0 {
                return Err(Error::last_os_error());
            }
            let mut signals = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_BLOCK, &held(), &mut signals);
            Hidden { settings, signals }
        };
        let mut settings = hidden.settings;
        settings.c_lflag &= !libc::ECHO;
        // SAFETY: the call only reads the settings, which outlive it.
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &settings) } != 0 {
            return Err(Error::last_os_error());
        }
        Ok(hidden)
    }

    /// Whether a signal waits to stop the command.
    fn is_stopped(&self) -> bool {
        // SAFETY: a set of signals is plain data that is valid when it is
        // zero, and it outlives the calls that fill and read it.
        unsafe {
            let mut waiting = std::mem::zeroed();
            libc::sigpending(&mut waiting) == 0
                && STOPS
                    .iter()
                    .any(|signal| libc::sigismember(&waiting, *signal) == 1)
        }
    }

    /// Waits for a line for a moment, and answers whether there is one or the
    /// end of the input.
    fn has_input(&self) -> bool {
        let mut patience = libc::timeval {
            tv_sec: 0,
            tv_usec: PATIENCE,
        };
        // SAFETY: a set of files is plain data that is valid when it is zero,
        // the standard input is a number that fits in, and the set and the
        // time outlive the calls.
        unsafe {
            let mut files = std::mem::zeroed();
            libc::FD_SET(libc::STDIN_FILENO, &mut files);
            let none = std::ptr::null_mut();
            libc::select(
                libc::STDIN_FILENO + 1,
                &mut files,
                none,
                none,
                &mut patience,
            ) > 0
        }
    }
}

impl Drop for Hidden {
    /// Forgets a line that was not typed to its end, so it does not show or
    /// reach the program that reads next, and lets the signals come.
    fn drop(&mut self) {
        // SAFETY: the calls only read what `start` filled, which outlives
        // them.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &self.settings);
            libc::pthread_sigmask(libc::SIG_SETMASK, &self.signals, std::ptr::null_mut());
        }
    }
}

/// Returns the set of the signals in [`STOPS`] and [`RESTS`].
fn held() -> libc::sigset_t {
    // SAFETY: the calls fill plain data that outlives them.
    unsafe {
        let mut held = std::mem::zeroed();
        libc::sigemptyset(&mut held);
        for signal in STOPS.into_iter().chain([RESTS]) {
            libc::sigaddset(&mut held, signal);
        }
        held
    }
}
