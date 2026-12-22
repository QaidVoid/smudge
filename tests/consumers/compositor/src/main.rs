//! Runs the compositor on an output in memory, for clients that connect to the
//! socket it prints.

use consumer_compositor::{Compositor, Error};
use smithay::reexports::calloop::EventLoop;
use smithay::wayland::socket::ListeningSocketSource;

fn main() -> Result<(), Error> {
    let mut events: EventLoop<Compositor> = EventLoop::try_new()?;
    let mut compositor = Compositor::new(events.handle(), (1280, 720), 1.0)?;
    let socket = ListeningSocketSource::new_auto()?;
    println!("WAYLAND_DISPLAY={}", socket.socket_name().display());
    events
        .handle()
        .insert_source(socket, |stream, (), compositor| {
            if let Err(error) = compositor.connect(stream) {
                eprintln!("a client did not connect: {error}");
            }
        })?;
    compositor.settle();
    events.run(None, &mut compositor, Compositor::settle)?;
    Ok(())
}
