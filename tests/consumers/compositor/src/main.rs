//! Runs the compositor in a window on the desktop, for programs that connect
//! to the display it names.

mod nested;

use consumer_compositor::{Compositor, Error};
use nested::Nested;
use smithay::reexports::calloop::EventLoop;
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

    while nested.hand_over(&mut compositor)? {
        compositor.settle();
        nested.show(&mut compositor)?;
        events.dispatch(None, &mut compositor)?;
    }
    Ok(())
}
