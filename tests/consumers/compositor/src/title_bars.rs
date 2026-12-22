//! The title bars, which are the surfaces of one embedded app.

use std::time::Instant;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Transform};
use smithay::wayland::shell::xdg::ToplevelSurface;
use smudge::commands::{self, Capability, SurfaceId, WindowHandle};
use smudge::embed::{EmbedError, Embedded, PixelFormat, PixelTarget, Presentation};
use smudge::prelude::*;

/// The height of a title bar in logical pixels.
pub const HEIGHT: i32 = 28;

/// The app that draws every title bar. Its first surface stays without a size,
/// so only the bars cost anything.
pub struct TitleBars {
    /// The app, for the input and the clock of the compositor.
    pub app: Embedded,
}

/// The title bar of one window.
pub struct TitleBar {
    handle: WindowHandle,
    title: RwSignal<String>,
    active: RwSignal<bool>,
    configured: (i32, f64),
    /// What the bar looks like now. The compositor draws from it whenever it
    /// needs to, so its contents are always the last frame.
    buffer: MemoryRenderBuffer,
}

impl TitleBars {
    /// Creates the app, with `wake` to end the compositor's sleep from other
    /// threads.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> TitleBars {
        let can = [Capability::SeveralWindows];
        let mut app = Embedded::new(Instant::now, can, WindowAttributes::new(), panel);
        app.set_waker(wake);
        app.take_requests();
        TitleBars { app }
    }

    /// Opens the title bar of `window`, whose close button asks the client to
    /// close it.
    pub fn open(&mut self, window: ToplevelSurface) -> TitleBar {
        let (handle, (title, active)) = self
            .app
            .open_surface(WindowAttributes::new(), move || {
                let title = RwSignal::new(String::new());
                let active = RwSignal::new(false);
                let view = title_bar(title.clone(), active.clone(), move || window.send_close());
                ((title, active), view)
            })
            .expect("an embedded app shows several surfaces");
        TitleBar {
            handle,
            title,
            active,
            configured: (0, 0.0),
            buffer: MemoryRenderBuffer::new(Fourcc::Xrgb8888, (0, 0), 1, Transform::Normal, None),
        }
    }

    /// Gives a bar the width of its window.
    pub fn resize(&mut self, bar: &mut TitleBar, width: i32, scale: f64) {
        if bar.configured != (width, scale) {
            bar.configured = (width, scale);
            let size = Size::new(width as f32, HEIGHT as f32);
            self.app.configure(bar.id(), size, scale as f32);
        }
    }

    /// Draws what changed on a bar into its buffer.
    fn draw(&mut self, bar: &mut TitleBar) -> Result<(), EmbedError> {
        let surface = bar.id();
        let Some((width, height)) = self.app.pixel_size(surface) else {
            return Ok(());
        };
        if !self.app.needs_render(surface) {
            return Ok(());
        }
        let mut buffer = bar.buffer.render();
        buffer.resize((width as i32, height as i32));
        buffer.draw(|pixels| {
            let mut target = PixelTarget {
                pixels,
                width,
                height,
                stride: width * 4,
                format: PixelFormat::Xrgb8888,
                age: 1,
            };
            let frame = self.app.render_cpu(surface, &mut target)?;
            let damage = frame.damage.iter().map(|changed| {
                Rectangle::<i32, Buffer>::new(
                    (changed.x as i32, changed.y as i32).into(),
                    (changed.width as i32, changed.height as i32).into(),
                )
            });
            let damage = damage.collect();
            let token = frame.token;
            self.app.presented(token, Presentation::Shown);
            Ok(damage)
        })
    }

    /// Draws what changed on a bar, and returns what shows it at a place on
    /// the output.
    ///
    /// # Errors
    ///
    /// Returns an error when the app or the renderer cannot draw.
    pub fn element(
        &mut self,
        bar: &mut TitleBar,
        corner: Point<i32, Physical>,
        renderer: &mut PixmanRenderer,
    ) -> Result<MemoryRenderBufferRenderElement<PixmanRenderer>, crate::Error> {
        self.draw(bar)?;
        let (width, height) = self.app.pixel_size(bar.id()).unwrap_or_default();
        let whole = Rectangle::from_size((f64::from(width), f64::from(height)).into());
        let element = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            corner.to_f64(),
            &bar.buffer,
            None,
            Some(whole),
            Some((bar.configured.0, HEIGHT).into()),
            Kind::Unspecified,
        )?;
        Ok(element)
    }
}

impl TitleBar {
    /// The name of the bar's surface.
    pub fn id(&self) -> SurfaceId {
        self.handle.id()
    }

    /// Shows another title.
    pub fn set_title(&self, title: String) {
        if self.title.with(|shown| *shown != title) {
            self.title.set(title);
        }
    }

    /// Shows whether the bar's window is the active one.
    pub fn set_active(&self, active: bool) {
        if self.active.get() != active {
            self.active.set(active);
        }
    }
}

/// The view of a title bar: the title, by which the window moves, and a close
/// button.
fn title_bar(
    title: RwSignal<String>,
    active: RwSignal<bool>,
    close: impl Fn() + 'static,
) -> impl IntoElement {
    let color = move || match active.get() {
        true => Color::rgb(0x2f, 0x4f, 0x7f),
        false => Color::rgb(0x40, 0x40, 0x46),
    };
    row()
        .width(pct(100.0))
        .height(pct(100.0))
        .align_items(Align::Center)
        .background(move || color().into())
        .child(
            label(move || title.get())
                .text_color(Color::WHITE)
                .max_lines(Some(1))
                .padding(px(6.0))
                .grow(1.0)
                .on_pointer_down(|_| commands::start_move()),
        )
        .child(
            button("Close")
                .padding_xy(Size::new(8.0, 0.0))
                .margin(px(3.0))
                .on_press(close),
        )
}
