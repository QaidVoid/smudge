//! A view of a terminal: [`terminal`] shows what a program prints, and sends it
//! what the user types.
//!
//! The app runs the program and moves the bytes between it and a
//! [`TerminalIo`]. This module does not start processes.
//!
//! ```
//! use smudge_core::style::px;
//! use smudge_widgets::terminal::{TerminalExt, TerminalIo, terminal};
//!
//! let io = TerminalIo::new();
//! let view = terminal(io.clone())
//!     .scrollback(50_000)
//!     .on_open_link(|address| println!("open {address}"))
//!     .width(px(640.0))
//!     .height(px(400.0));
//! io.feed(b"\x1b[32mready\x1b[0m\r\n");
//! ```

mod cell;
mod draw;
mod emulator;
mod grid;
mod input;
mod io;
mod parser;
mod select;
mod view;

pub use io::TerminalIo;
pub use view::{TerminalExt, TerminalView, terminal};

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
