//! Programs that the probe starts and listens to.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

/// A running program whose lines the probe reads, ended when this is dropped.
pub struct Program {
    child: Child,
    lines: Receiver<String>,
}

impl Program {
    /// Starts `command`. Its errors go to the log of the probe.
    pub fn start(command: &mut Command) -> Result<Self, String> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{:?} did not start: {error}", command.get_program()))?;
        let output = child.stdout.take().ok_or("the program has no output")?;
        let (send, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, lines })
    }

    /// Starts this program again with other arguments, for a window of its own.
    pub fn myself(arguments: &[&str]) -> Result<Self, String> {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        Self::start(Command::new(program).args(arguments))
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Waits until the program prints `line`.
    pub fn wait_for(&mut self, line: &str, limit: Duration) -> Result<(), String> {
        let end = Instant::now() + limit;
        loop {
            match self.lines.recv_timeout(end - Instant::now().min(end)) {
                Ok(found) if found == line => return Ok(()),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("no `{line}` within {} s", limit.as_secs()));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("the program ended before `{line}`, see the log"));
                }
            }
        }
    }

    /// Waits until the program ends and returns the lines it printed.
    pub fn finish(mut self, limit: Duration) -> Result<Vec<String>, String> {
        let end = Instant::now() + limit;
        let mut lines = Vec::new();
        loop {
            match self.lines.recv_timeout(end - Instant::now().min(end)) {
                Ok(line) => lines.push(line),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("a tool took more than {} s", limit.as_secs()));
                }
            }
        }
        let status = self.child.wait().map_err(|error| error.to_string())?;
        if status.success() {
            Ok(lines)
        } else {
            Err(format!("a tool failed with {status}, see the log"))
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
