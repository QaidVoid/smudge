//! Runs the compositor in a window on the desktop, for programs that connect
//! to the display it names. The first argument is the input method to start.

mod nested;

use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::Command;

use consumer_compositor::{Compositor, Error};
use nested::Nested;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::rustix;
use smithay::wayland::socket::ListeningSocketSource;

fn main() -> Result<(), Error> {
    let mut events: EventLoop<Compositor> = EventLoop::try_new()?;
    let mut nested = Nested::open(&events.handle())?;
    let (size, scale) = nested.size();
    let mut compositor = Compositor::new(events.handle(), size, scale)?;

    let socket = ListeningSocketSource::new_auto()?;
    let display = socket.socket_name().display();
    println!("Start a program in the window with: WAYLAND_DISPLAY={display} foot");
    events
        .handle()
        .insert_source(socket, |stream, (), compositor| {
            if let Err(error) = compositor.connect(stream) {
                eprintln!("a client did not connect: {error}");
            }
        })?;

    if let Some(program) = std::env::args_os().nth(1) {
        let (ours, theirs) = UnixStream::pair()?;
        compositor.connect_input_method(ours)?;
        rustix::io::fcntl_setfd(&theirs, rustix::io::FdFlags::empty())?;
        let socket = theirs.as_raw_fd().to_string();
        Command::new(program)
            .env("WAYLAND_SOCKET", socket)
            .spawn()?;
    }

    while nested.hand_over(&mut compositor)? {
        compositor.settle();
        nested.show(&mut compositor)?;
        events.dispatch(None, &mut compositor)?;
    }
    Ok(())
}
