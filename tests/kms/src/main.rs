//! What runs in the virtual machine of `run.py`: its first process, which does what the
//! host asks on a serial line, and the app on the display.

mod app;
mod host;

fn main() {
    if std::process::id() == 1 {
        host::serve();
    } else {
        app::show();
    }
}
