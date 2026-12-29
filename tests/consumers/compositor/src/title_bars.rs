//! The title bars and the window menu, which are the surfaces of one embedded
//! app.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Size as Extent, Transform};
use smithay::wayland::shell::xdg::ToplevelSurface;
use smudge::commands::{self, Capability, SurfaceId, WindowHandle};
use smudge::core::input::{Handled, Key};
use smudge::core::window::PopupPlace;
use smudge::embed::{EmbedError, Embedded, PixelFormat, PixelTarget, Presentation};
use smudge::prelude::*;
use smudge::widgets::title_bar;

/// The height of a title bar in logical pixels.
pub const HEIGHT: i32 = 30;

/// The app that draws every title bar and the window menu. Its first surface
/// stays without a size, so only what shows costs anything.
pub struct TitleBars {
    /// The app, for the input and the clock of the compositor.
    pub app: Embedded,
}

/// A surface of the app with its pixels.
pub struct Drawn {
    handle: WindowHandle,
    configured: ((i32, i32), f64),
    /// What the surface looks like now. The compositor draws from it whenever
    /// it needs to, so its contents are always the last frame.
    buffer: MemoryRenderBuffer,
}

impl TitleBars {
    /// Creates the app, with `wake` to end the compositor's sleep from other
    /// threads.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> TitleBars {
        let can = [
            Capability::SeveralWindows,
            Capability::Maximize,
            Capability::WindowMenu,
            Capability::InputMethod,
            Capability::DragOut,
        ];
        let mut app = Embedded::new(Instant::now, can, WindowAttributes::new(), panel);
        app.set_waker(wake);
        app.take_requests();
        TitleBars { app }
    }

    /// Opens the title bar of a window. Its buttons arrive as requests of the
    /// bar's surface.
    pub fn open_bar(&mut self) -> Drawn {
        self.open(|| ((), title_bar())).0
    }

    /// Opens the menu of `window`, which offers another size if `maximized`
    /// says which one the window has. What the menu asks for arrives as a
    /// request of its own surface, which closes after each choice.
    pub fn open_menu(&mut self, window: ToplevelSurface, maximized: Option<bool>) -> Drawn {
        let other_size = maximized.map(|maximized| match maximized {
            true => item("Restore", commands::toggle_maximize),
            false => item("Maximize", commands::toggle_maximize),
        });
        let menu = self.open(move || {
            let close = item("Close", move || window.send_close());
            let items = column().background(ColorToken::SURFACE);
            ((), items.children(other_size).child(close))
        });
        menu.0
    }

    /// Opens a field for another name of a window. The new one is in the cell
    /// once Enter asks to close the surface.
    pub fn open_field(&mut self, name: String) -> (Drawn, Rc<Cell<Option<String>>>) {
        self.open(move || {
            let chosen = Rc::new(Cell::new(None));
            let choice = Rc::clone(&chosen);
            let name = RwSignal::new(name);
            let current = name.clone();
            let field = text_input(name).autofocus().width(px(180.0));
            let field = field.on_key_first(move |event| {
                if event.key != Key::Enter {
                    return Handled::No;
                }
                if event.pressed {
                    choice.set(Some(current.get()));
                    commands::close();
                }
                Handled::Yes
            });
            (chosen, field)
        })
    }

    /// Gives a surface the size that its content wants, and returns its area
    /// at `place` inside `room`, both in the coordinates of its parent.
    pub fn fit(&mut self, drawn: &mut Drawn, place: PopupPlace, room: Rect, scale: f64) -> Rect {
        let most = Size::new(room.width(), room.height());
        let wanted = self.app.wanted_size(drawn.id(), most);
        let area = place.place(wanted.unwrap_or_default(), room);
        self.resize(drawn, (area.width() as i32, area.height() as i32), scale);
        area
    }

    /// Opens a surface, and returns what the host keeps of it beside what it
    /// shows.
    pub fn open<T: 'static, E: IntoElement + 'static>(
        &mut self,
        build: impl FnOnce() -> (T, E) + 'static,
    ) -> (Drawn, T) {
        let opened = self.app.open_surface(WindowAttributes::new(), build);
        let (handle, kept) = opened.expect("an embedded app shows several surfaces");
        let drawn = Drawn {
            handle,
            configured: ((0, 0), 0.0),
            buffer: MemoryRenderBuffer::new(Fourcc::Xrgb8888, (0, 0), 1, Transform::Normal, None),
        };
        (drawn, kept)
    }

    /// Gives a surface its size in logical pixels.
    pub fn resize(&mut self, drawn: &mut Drawn, (width, height): (i32, i32), scale: f64) {
        if drawn.configured != ((width, height), scale) {
            drawn.configured = ((width, height), scale);
            let size = Size::new(width as f32, height as f32);
            self.app.configure(drawn.id(), size, scale as f32);
        }
    }

    /// Draws what changed on a surface into its buffer.
    fn draw(&mut self, drawn: &mut Drawn) -> Result<(), EmbedError> {
        let surface = drawn.id();
        let Some((width, height)) = self.app.pixel_size(surface) else {
            return Ok(());
        };
        if !self.app.needs_render(surface) {
            return Ok(());
        }
        let mut buffer = drawn.buffer.render();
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

    /// Draws what changed on a surface, and returns what shows it at a place
    /// on the output.
    ///
    /// # Errors
    ///
    /// Returns an error when the app or the renderer cannot draw.
    pub fn element(
        &mut self,
        drawn: &mut Drawn,
        corner: Point<i32, Physical>,
        renderer: &mut PixmanRenderer,
    ) -> Result<MemoryRenderBufferRenderElement<PixmanRenderer>, crate::Error> {
        self.draw(drawn)?;
        let (width, height) = self.app.pixel_size(drawn.id()).unwrap_or_default();
        let whole = Rectangle::from_size((f64::from(width), f64::from(height)).into());
        let element = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            corner.to_f64(),
            &drawn.buffer,
            None,
            Some(whole),
            Some(drawn.size()),
            Kind::Unspecified,
        )?;
        Ok(element)
    }
}

impl Drawn {
    /// The name of the surface.
    pub fn id(&self) -> SurfaceId {
        self.handle.id()
    }

    /// What another surface of the app asks for its focus with.
    pub fn handle(&self) -> WindowHandle {
        self.handle.clone()
    }

    /// The size of the surface in logical pixels.
    pub fn size(&self) -> Extent<i32, Logical> {
        self.configured.0.into()
    }
}

/// An item of the window menu.
fn item(text: &'static str, choose: impl Fn() + 'static) -> Element<Panel> {
    button(text).on_press(move || {
        choose();
        commands::close();
    })
}
