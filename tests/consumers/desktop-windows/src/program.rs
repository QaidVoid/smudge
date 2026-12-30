//! Programs that the checks start and listen to.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

/// A running program that is ended when this is dropped.
pub struct Program {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Program {
    /// Starts `command`. Its errors go to the log.
    pub fn start(command: &mut Command) -> Result<Self, String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{:?} did not start: {error}", command.get_program()))?;
        let input = child.stdin.take();
        let output = child.stdout.take().ok_or("the program has no output")?;
        let (send, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            lines,
        })
    }

    /// Starts this program again with other arguments, for a window of its own.
    pub fn myself(arguments: &[&str]) -> Result<Self, String> {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        Self::start(Command::new(program).args(arguments))
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Sends the program a line.
    pub fn ask(&mut self, line: &str) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("the program takes no input")?;
        writeln!(input, "{line}")
            .map_err(|error| format!("the program did not take `{line}`: {error}"))
    }

    /// Waits until the program prints `line`.
    pub fn wait_for(&mut self, line: &str, limit: Duration) -> Result<(), String> {
        let end = Instant::now() + limit;
        let mut last = None;
        loop {
            match self.lines.recv_timeout(end - Instant::now().min(end)) {
                Ok(found) if found == line => return Ok(()),
                Ok(other) => last = Some(other),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "no `{line}` within {} s, the last line was {last:?}",
                        limit.as_secs()
                    ));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("the program ended before `{line}`, see the log"));
                }
            }
        }
    }

    /// Ends the input of the program, waits until it ends and returns the lines it
    /// printed.
    pub fn finish(mut self, limit: Duration) -> Result<Vec<String>, String> {
        self.input = None;
        let end = Instant::now() + limit;
        let mut lines = Vec::new();
        loop {
            match self.lines.recv_timeout(end - Instant::now().min(end)) {
                Ok(line) => lines.push(line),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "the program ran for more than {} s",
                        limit.as_secs()
                    ));
                }
            }
        }
        let status = self.child.wait().map_err(|error| error.to_string())?;
        if status.success() {
            Ok(lines)
        } else {
            Err(format!("the program ended with {status}, see the log"))
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
