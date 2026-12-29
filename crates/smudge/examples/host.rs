//! A host program that draws two surfaces of one app into its own memory and
//! writes them as pictures. It opens no window.
//!
//! ```sh
//! cargo run -p smudge --example host --no-default-features \
//!     --features embed,bundled-fonts -- pictures
//! ```
//!
//! The folder `pictures` then holds each frame that changed something.

use std::cell::Cell;
use std::collections::HashMap;
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use smudge::commands::{Capability, SurfaceId};
use smudge::core::input::{InputEvent, PointerButton};
use smudge::embed::{Embedded, HostRequest, PixelFormat, PixelTarget, Presentation};
use smudge::prelude::*;

/// How much time passes between two frames of this host.
const FRAME: Duration = Duration::from_millis(16);

/// A bar with a button that counts.
fn bar(count: RwSignal<u32>) -> impl IntoElement {
    let press = count.clone();
    row()
        .padding(px(8.0))
        .gap(Size::new(12.0, 0.0))
        .align_items(Align::Center)
        .child(button("Add").on_press(move || press.update(|count| *count += 1)))
        .child(label(move || format!("{} in the list", count.get())))
}

/// A card with a row for everything counted.
fn card(count: RwSignal<u32>) -> impl IntoElement {
    let rows = move || {
        let names: Vec<_> = (1..=count.get()).map(|at| format!("Entry {at}")).collect();
        names.join("\n")
    };
    column()
        .padding(px(16.0))
        .background(Color::rgba(250, 250, 255, 230))
        .corner_radius(12.0)
        .child(label(rows))
}

/// The memory that a surface is drawn into.
#[derive(Default)]
struct Buffer {
    pixels: Vec<u8>,
    size: (u32, u32),
    /// Whether it holds the last frame that was shown.
    is_current: bool,
}

struct Host {
    app: Embedded,
    time: Rc<Cell<Instant>>,
    buffers: HashMap<SurfaceId, Buffer>,
    folder: PathBuf,
    pictures: usize,
}

impl Host {
    /// Goes round the loop until the app has nothing more to draw, or a second
    /// of the host's time has passed.
    fn settle(&mut self) -> Result<(), Box<dyn Error>> {
        for _ in 0..60 {
            self.app.advance();
            self.answer();
            let surfaces: Vec<_> = self.app.surfaces().collect();
            let mut draws = false;
            for surface in surfaces {
                if self.app.needs_render(surface) {
                    self.draw(surface)?;
                    draws = true;
                }
            }
            if !draws {
                break;
            }
            self.time.set(self.time.get() + FRAME);
        }
        Ok(())
    }

    /// Does what the app asks for. A host with a screen also shows the cursor,
    /// and serves the clipboard and popups.
    fn answer(&mut self) {
        for request in self.app.take_requests() {
            match request {
                HostRequest::OpenSurface {
                    surface,
                    attributes,
                    ..
                } => self.app.configure(surface, attributes.size, 1.0),
                HostRequest::CloseSurface(surface) => {
                    self.buffers.remove(&surface);
                }
                _ => {}
            }
        }
    }

    fn draw(&mut self, surface: SurfaceId) -> Result<(), Box<dyn Error>> {
        let Some((width, height)) = self.app.pixel_size(surface) else {
            return Ok(());
        };
        let buffer = self.buffers.entry(surface).or_default();
        if buffer.size != (width, height) {
            *buffer = Buffer {
                pixels: vec![0; width as usize * height as usize * 4],
                size: (width, height),
                is_current: false,
            };
        }
        let mut target = PixelTarget {
            pixels: &mut buffer.pixels,
            width,
            height,
            stride: width * 4,
            format: PixelFormat::Argb8888,
            age: u8::from(buffer.is_current),
        };
        let frame = self.app.render_cpu(surface, &mut target)?;
        let (token, changed) = (frame.token, !frame.damage.is_empty());
        self.app.presented(token, Presentation::Shown);
        buffer.is_current = true;
        if changed {
            self.pictures += 1;
            let name = format!("{:02}-{width}x{height}.bmp", self.pictures);
            write_bmp(&self.folder.join(name), buffer)?;
        }
        Ok(())
    }

    fn click(&mut self, surface: SurfaceId, position: Point) {
        for event in [
            InputEvent::pointer_moved(position),
            InputEvent::pointer_down(position, PointerButton::Primary),
            InputEvent::pointer_up(position, PointerButton::Primary),
        ] {
            self.app.handle_event(surface, event);
        }
    }
}

/// Writes pixels with blue first as a picture whose rows go from top to bottom.
/// The colors in the file are not multiplied by their alpha.
fn write_bmp(path: &Path, buffer: &Buffer) -> io::Result<()> {
    let (width, height) = buffer.size;
    let length = buffer.pixels.len() as u32;
    let mut file = b"BM".to_vec();
    for field in [54 + length, 0, 54, 40, width, height.wrapping_neg()] {
        file.extend(field.to_le_bytes());
    }
    file.extend([1, 0, 32, 0]);
    for field in [0, length, 0, 0, 0, 0] {
        file.extend(u32::to_le_bytes(field));
    }
    for &[blue, green, red, alpha] in buffer.pixels.as_chunks::<4>().0 {
        let straight = |color: u8| {
            let color = (u32::from(color) * 255).checked_div(u32::from(alpha));
            color.unwrap_or(0) as u8
        };
        file.extend([straight(blue), straight(green), straight(red), alpha]);
    }
    std::fs::write(path, file)
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args_os().nth(1).ok_or("name a folder")?;
    std::fs::create_dir_all(&folder)?;

    let time = Rc::new(Cell::new(Instant::now()));
    let clock = Rc::clone(&time);
    let count = RwSignal::new(2);
    let counted = count.clone();
    let attributes = WindowAttributes::new().size(Size::new(260.0, 52.0));
    let mut app = Embedded::new(
        move || clock.get(),
        [Capability::SeveralWindows, Capability::Transparency],
        attributes,
        move || bar(counted),
    );
    let bar = app.surfaces().next().expect("an app starts with a surface");

    let see_through = WindowAttributes::new().transparent(true);
    let (card, ()) = app.open_surface(see_through, move || ((), card(count)))?;
    app.configure(card.id(), Size::new(160.0, 110.0), 1.5);

    let mut host = Host {
        app,
        time,
        buffers: HashMap::new(),
        folder: folder.into(),
        pictures: 0,
    };
    host.settle()?;
    host.click(bar, Point { x: 30.0, y: 26.0 });
    host.settle()?;
    host.app.configure(bar, Size::new(200.0, 52.0), 2.0);
    host.settle()?;
    host.app.close_surface(card.id());
    host.settle()
}
