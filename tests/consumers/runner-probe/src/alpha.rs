//! A translucent window above an opaque one of two colors, which tells whether
//! the desktop blends the pixels of the upper one with what is behind it.

use std::error::Error;
use std::num::NonZeroU32;
use std::rc::Rc;

use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId, WindowLevel};

use crate::Answer;
use crate::shot::{Rgb, Shot};

const LEFT: Rgb = [240, 0, 0];
const RIGHT: Rgb = [0, 0, 240];
/// The area of each half of the upper window on a screen without scaling.
const HALF: usize = 120 * 180;

/// Green at half its strength, already multiplied by its alpha.
const PREMULTIPLIED: u32 = 0x8000_7800;
/// The same green, not multiplied.
#[cfg(target_os = "macos")]
const STRAIGHT: u32 = 0x8000_f000;

/// How the pixels of the upper window reach the desktop.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Form {
    /// Through the library that presents the frames of the CPU renderer.
    Softbuffer,
    /// As the image of a layer, multiplied by the alpha as the CPU renderer
    /// writes them.
    #[cfg(target_os = "macos")]
    LayerPremultiplied,
    /// As the image of a layer, not multiplied.
    #[cfg(target_os = "macos")]
    LayerStraight,
}

impl Form {
    /// Every form this system has.
    pub const ALL: &[Self] = &[
        Self::Softbuffer,
        #[cfg(target_os = "macos")]
        Self::LayerPremultiplied,
        #[cfg(target_os = "macos")]
        Self::LayerStraight,
    ];

    /// The name on the command line and in the name of the screenshot.
    pub fn name(self) -> &'static str {
        match self {
            Self::Softbuffer => "softbuffer",
            #[cfg(target_os = "macos")]
            Self::LayerPremultiplied => "layer-premultiplied",
            #[cfg(target_os = "macos")]
            Self::LayerStraight => "layer-straight",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|form| form.name() == name)
    }

    pub fn question(self) -> &'static str {
        match self {
            Self::Softbuffer => "Alpha shows what is behind, through softbuffer",
            #[cfg(target_os = "macos")]
            Self::LayerPremultiplied => "Alpha shows what is behind, premultiplied in a layer",
            #[cfg(target_os = "macos")]
            Self::LayerStraight => "Alpha shows what is behind, straight in a layer",
        }
    }

    fn word(self) -> u32 {
        match self {
            #[cfg(target_os = "macos")]
            Self::LayerStraight => STRAIGHT,
            _ => PREMULTIPLIED,
        }
    }

    /// Reads from a screenshot what the desktop made of the pixels.
    pub fn judge(self, shot: &Shot) -> Answer {
        let [_, _, green, _] = self.word().to_be_bytes();
        let both = |left, right| {
            let (left, right) = (shot.count(left), shot.count(right));
            (left >= HALF / 2 && right >= HALF / 2).then_some((left, right))
        };
        if let Some((left, right)) = both([120, 120, 0], [0, 120, 120]) {
            return Answer::Yes(format!("{left} and {right} pixels are the blend"));
        }
        if both([0, green, 0], [0, green, 0]).is_some() {
            return Answer::No("the desktop ignores the alpha".into());
        }
        let mixed_up = if green == 120 { 60 } else { 240 };
        if both([120, mixed_up, 0], [0, mixed_up, 120]).is_some() {
            return Answer::No(
                "it blends, but takes the pixels for the other kind of alpha".into(),
            );
        }
        if both(LEFT, RIGHT).is_some() {
            return Answer::No("only the window behind has a color the probe knows".into());
        }
        Answer::Unknown("the screenshot has neither window".into())
    }
}

/// Shows both windows until the program is ended.
pub fn run(form: Form) -> Result<(), Box<dyn Error>> {
    let mut windows = Windows {
        form,
        panes: Vec::new(),
        failed: None,
    };
    EventLoop::new()?.run_app(&mut windows)?;
    windows.failed.map_or(Ok(()), Err)
}

struct Pane {
    window: Rc<Window>,
    /// Nothing for a window whose pixels are in a layer.
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    /// The colors of the left and the right half.
    halves: [u32; 2],
    drawn: bool,
}

impl Pane {
    fn draw(&mut self) -> Result<(), Box<dyn Error>> {
        if let Some(surface) = &mut self.surface {
            let size = self.window.inner_size();
            let (Some(width), Some(height)) =
                (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
            else {
                return Ok(());
            };
            surface.resize(width, height)?;
            let mut buffer = surface.buffer_mut()?;
            for row in buffer.chunks_exact_mut(size.width as usize) {
                let (left, right) = row.split_at_mut(size.width as usize / 2);
                left.fill(self.halves[0]);
                right.fill(self.halves[1]);
            }
            buffer.present()?;
        }
        self.drawn = true;
        Ok(())
    }
}

struct Windows {
    form: Form,
    panes: Vec<Pane>,
    failed: Option<Box<dyn Error>>,
}

impl Windows {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Box<dyn Error>> {
        let attributes = Window::default_attributes()
            .with_title("Probe")
            .with_decorations(false)
            .with_window_level(WindowLevel::AlwaysOnTop);
        let behind = attributes
            .clone()
            .with_position(LogicalPosition::new(120, 120))
            .with_inner_size(LogicalSize::new(480, 360));
        let above = attributes
            .with_transparent(true)
            .with_position(LogicalPosition::new(240, 210))
            .with_inner_size(LogicalSize::new(240, 180));

        let window = Rc::new(event_loop.create_window(behind)?);
        self.panes.push(Pane {
            surface: Some(surface(&window)?),
            window,
            halves: [opaque(LEFT), opaque(RIGHT)],
            drawn: false,
        });
        let window = Rc::new(event_loop.create_window(above)?);
        let surface = match self.form {
            Form::Softbuffer => Some(surface(&window)?),
            #[cfg(target_os = "macos")]
            Form::LayerPremultiplied | Form::LayerStraight => {
                let straight = self.form == Form::LayerStraight;
                crate::layer::fill(&window, self.form.word(), straight)?;
                None
            }
        };
        self.panes.push(Pane {
            window,
            surface,
            halves: [self.form.word(); 2],
            drawn: false,
        });
        for pane in &self.panes {
            pane.window.request_redraw();
        }
        Ok(())
    }

    fn draw(&mut self, id: WindowId) -> Result<(), Box<dyn Error>> {
        let shown = self.panes.iter().all(|pane| pane.drawn);
        if let Some(pane) = self.panes.iter_mut().find(|pane| pane.window.id() == id) {
            pane.draw()?;
        }
        if !shown && self.panes.iter().all(|pane| pane.drawn) {
            println!("shown");
        }
        Ok(())
    }

    fn keep(&mut self, event_loop: &ActiveEventLoop, result: Result<(), Box<dyn Error>>) {
        if let Err(error) = result {
            self.failed = Some(error);
            event_loop.exit();
        }
    }
}

impl ApplicationHandler for Windows {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.panes.is_empty() {
            let opened = self.open(event_loop);
            self.keep(event_loop, opened);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let WindowEvent::RedrawRequested = event {
            let drawn = self.draw(id);
            self.keep(event_loop, drawn);
        }
    }
}

fn surface(window: &Rc<Window>) -> Result<Surface<Rc<Window>, Rc<Window>>, Box<dyn Error>> {
    let context = Context::new(Rc::clone(window))?;
    Ok(Surface::new(&context, Rc::clone(window))?)
}

fn opaque([red, green, blue]: Rgb) -> u32 {
    u32::from_be_bytes([0xff, red, green, blue])
}
