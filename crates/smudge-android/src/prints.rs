//! What the app prints, on its way to Android's log. Android has nobody who
//! reads the output of an app.

#[cfg(target_os = "android")]
use std::io::PipeWriter;
use std::io::{BufRead, BufReader, Read};

/// How many bytes of a line go into one entry of the log, which cuts off what is
/// much longer.
const LONGEST: usize = 4000;

/// Lets everything that the process prints from now on go to `out`, and what it
/// prints as an error to `error`, line by line and on threads of their own.
///
/// # Errors
///
/// Returns why the system has no pipe or no thread for it. The output then goes
/// where it went before.
#[cfg(target_os = "android")]
pub(crate) fn follow(out: fn(&str), error: fn(&str)) -> std::io::Result<()> {
    type Outlet = fn(&PipeWriter) -> rustix::io::Result<()>;
    let outlets: [(Outlet, fn(&str)); 2] = [
        (|pipe| rustix::stdio::dup2_stdout(pipe), out),
        (|pipe| rustix::stdio::dup2_stderr(pipe), error),
    ];
    for (outlet, log) in outlets {
        let (reads, writes) = std::io::pipe()?;
        std::thread::Builder::new()
            .name(String::from("smudge-log"))
            .spawn(move || hand_on(reads, log))?;
        outlet(&writes)?;
    }
    Ok(())
}

/// Calls `log` with each line of `from`, and in parts with one that is longer than
/// [`LONGEST`], until `from` ends. What is no text shows as a replacement
/// character.
fn hand_on(from: impl Read, mut log: impl FnMut(&str)) {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    let mut goes_on = false;
    loop {
        let room = LONGEST - line.len();
        let read = from.by_ref().take(room as u64).read_until(b'\n', &mut line);
        let over = !matches!(read, Ok(1..));
        let ends = line.pop_if(|last| *last == b'\n').is_some();
        if ends || over {
            if !line.is_empty() || (ends && !goes_on) {
                log(&String::from_utf8_lossy(&line));
            }
            line.clear();
            goes_on = false;
        } else if line.len() == LONGEST {
            let whole = match std::str::from_utf8(&line) {
                Err(error) if error.error_len().is_none() => error.valid_up_to(),
                _ => LONGEST,
            };
            log(&String::from_utf8_lossy(&line[..whole]));
            line.drain(..whole);
            goes_on = true;
        }
        if over {
            return;
        }
    }
}

#[cfg(test)]
#[path = "prints_tests.rs"]
mod tests;
