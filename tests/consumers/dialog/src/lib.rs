//! A dialog tool for shell scripts: it asks one question in a window, prints
//! the answer and ends with an exit code that tells how the dialog closed.

pub mod args;
pub mod color;
pub mod feed;
#[cfg(feature = "locale")]
mod languages;
pub mod view;
