//! The output: when it needs a frame, and what that shows.

use std::time::{Duration, Instant};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::{
    Element, Kind, default_primary_scanout_output_compare, render_elements,
};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::{Bind, Color32F, ExportMem, Offscreen};
use smithay::desktop::space::SpaceElement;
use smithay::desktop::utils::{
    send_frames_surface_tree, surface_primary_scanout_output, update_surface_primary_scanout_output,
};
use smithay::output::Output;
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::pixman;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Physical, Point, Rectangle};

use smithay::wayland::compositor::SurfaceData;

use crate::drag::Dragging;
use crate::layers::{ABOVE, BELOW};
use crate::{Compositor, Error};

/// The time between two frames of the output.
const REFRESH: Duration = Duration::from_micros(16_667);

render_elements! {
    /// What the output shows.
    Shown<=PixmanRenderer>;
    /// A surface of a client.
    Client = WaylandSurfaceRenderElement<PixmanRenderer>,
    /// A title bar or the window menu.
    Drawn = MemoryRenderBufferRenderElement<PixmanRenderer>,
}

/// The pixels of the output, and when they change next.
pub struct Screen {
    renderer: PixmanRenderer,
    image: pixman::Image<'static, 'static>,
    damage: OutputDamageTracker,
    /// Whether anything but a title bar asks for a frame.
    pub changed: bool,
    /// Whether a frame was drawn that nobody took yet.
    is_fresh: bool,
    started: Instant,
    drawn: Instant,
    changes: Vec<Rectangle<i32, Physical>>,
    timer: Option<(Instant, RegistrationToken)>,
}

impl Screen {
    pub fn new(output: &Output) -> Result<Screen, Error> {
        let mut renderer = PixmanRenderer::new()?;
        let image = image_of(&mut renderer, output)?;
        let now = Instant::now();
        Ok(Screen {
            renderer,
            image,
            damage: OutputDamageTracker::from_output(output),
            changed: true,
            is_fresh: false,
            started: now,
            drawn: now - REFRESH,
            changes: Vec::new(),
            timer: None,
        })
    }

    /// Starts over with the size that the output has now.
    pub fn resize(&mut self, output: &Output) -> Result<(), Error> {
        self.image = image_of(&mut self.renderer, output)?;
        self.damage = OutputDamageTracker::from_output(output);
        self.changed = true;
        Ok(())
    }

    /// Returns when the next frame is due.
    pub fn next_frame(&self) -> Option<Instant> {
        self.timer.as_ref().map(|(due, _)| *due)
    }
}

/// Creates the memory for the pixels of an output.
fn image_of(
    renderer: &mut PixmanRenderer,
    output: &Output,
) -> Result<pixman::Image<'static, 'static>, Error> {
    let mode = output.current_mode().expect("the output has a mode");
    let size = (mode.size.w, mode.size.h).into();
    Ok(renderer.create_buffer(Fourcc::Xrgb8888, size)?)
}

/// Collects what a surface of a client and its subsurfaces show.
fn surface_elements(
    renderer: &mut PixmanRenderer,
    surface: &WlSurface,
    origin: Point<i32, Physical>,
    scale: f64,
) -> Vec<Shown> {
    render_elements_from_surface_tree(renderer, surface, origin, scale, 1.0, Kind::Unspecified)
}

impl Compositor {
    /// Returns whether a frame was drawn since the last call.
    pub fn take_frame(&mut self) -> bool {
        std::mem::take(&mut self.screen.is_fresh)
    }

    /// Returns what the last frame changed on the output.
    pub fn changes(&self) -> &[Rectangle<i32, Physical>] {
        &self.screen.changes
    }

    /// Returns the output as rows of pixels with blue first.
    ///
    /// # Errors
    ///
    /// Returns an error when the renderer cannot read its image.
    pub fn pixels(&mut self) -> Result<Vec<u8>, Error> {
        let mode = self.output.current_mode().expect("the output has a mode");
        let region = Rectangle::from_size((mode.size.w, mode.size.h).into());
        let Screen {
            renderer, image, ..
        } = &mut self.screen;
        let target = renderer.bind(image)?;
        let copy = renderer.copy_framebuffer(&target, region, Fourcc::Xrgb8888)?;
        Ok(renderer.map_texture(&copy)?.to_vec())
    }

    /// Sets the timer for the next frame that anything asks for, no earlier
    /// than the output can show it.
    pub fn plan_frame(&mut self) {
        let menu = self.menu.iter().map(|menu| &menu.drawn);
        let panel = self.panel.iter().map(|panel| &panel.drawn);
        let bars = self.windows.iter().map(|framed| &framed.bar);
        let mut drawn = menu.chain(panel).chain(bars);
        let app = &self.bars.app;
        let is_waiting = self.screen.changed || drawn.any(|surface| app.needs_render(surface.id()));
        let wanted = match is_waiting {
            true => Some(self.screen.drawn),
            false => app.wants_advance(),
        };
        let due = wanted.map(|at| at.max(self.screen.drawn + REFRESH));
        if due == self.next_frame() {
            return;
        }
        if let Some((_, planned)) = self.screen.timer.take() {
            self.events.remove(planned);
        }
        let Some(due) = due else { return };
        let timer = Timer::from_deadline(due);
        let planned = self.events.insert_source(timer, |_, (), compositor| {
            compositor.screen.timer = None;
            if let Err(error) = compositor.draw() {
                eprintln!("a frame was not drawn: {error}");
            }
            TimeoutAction::Drop
        });
        self.screen.timer = planned.ok().map(|token| (due, token));
    }

    /// Draws a frame of the output.
    fn draw(&mut self) -> Result<(), Error> {
        self.screen.drawn = Instant::now();
        self.screen.changed = false;
        self.bars.app.advance();
        self.answer_requests();

        let scale = self.output.current_scale().fractional_scale();
        let whole = Rectangle::from_size(self.output_size());
        let suggestions = self.suggestions();
        let icon = self.drag.as_ref().and_then(Dragging::client_icon);
        let icon = icon.map(|(icon, offset)| (icon.clone(), self.pointer + offset.to_f64()));
        let pointed: Vec<_> = self.cursor_picture().into_iter().chain(icon).collect();
        let popups = self.layers.popups();
        let panel_place = self.panel_place();
        let Screen {
            renderer,
            image,
            damage,
            changes,
            is_fresh,
            started,
            ..
        } = &mut self.screen;
        let mut shown: Vec<Shown> = Vec::new();
        for (surface, corner) in &pointed {
            let corner = corner.to_physical_precise_round(scale);
            shown.extend(surface_elements(renderer, surface, corner, scale));
        }
        if let Some(drag) = &self.drag {
            let icon = drag.app_icon(self.pointer, scale, renderer)?;
            shown.extend(icon.map(Shown::from));
        }
        if let Some((surface, corner)) = &suggestions {
            let corner = corner.to_physical_precise_round(scale);
            shown.extend(surface_elements(renderer, surface, corner, scale));
        }
        if let Some(menu) = &mut self.menu {
            let corner = menu.place.to_physical_precise_round(scale);
            let element = self.bars.element(&mut menu.drawn, corner, renderer)?;
            shown.push(element.into());
        }
        for (popup, corner) in &popups {
            let corner = corner.to_physical_precise_round(scale);
            shown.extend(surface_elements(
                renderer,
                popup.wl_surface(),
                corner,
                scale,
            ));
        }
        for (surface, corner) in self.layers.on(ABOVE) {
            let corner = corner.to_physical_precise_round(scale);
            shown.extend(surface_elements(renderer, surface, corner, scale));
        }
        if let Some(panel) = &mut self.panel {
            let corner = panel_place.to_physical_precise_round(scale);
            let element = self.bars.element(&mut panel.drawn, corner, renderer)?;
            shown.push(element.into());
        }
        let windows = self.windows.iter_mut().rev();
        for framed in windows.filter(|framed| framed.is_mapped) {
            for (popup, origin) in framed.popups() {
                let origin = origin.to_physical_precise_round(scale);
                let surface = popup.wl_surface();
                shown.extend(surface_elements(renderer, surface, origin, scale));
            }
            let corner: Point<i32, Physical> = framed.location.to_physical_precise_round(scale);
            let bar = self.bars.element(&mut framed.bar, corner, renderer)?;
            let below = Point::from((0, bar.geometry(scale.into()).size.h));
            shown.push(bar.into());
            let inset: Point<i32, Physical> = framed
                .window
                .geometry()
                .loc
                .to_physical_precise_round(scale);
            let origin = corner + below - inset;
            let surface = framed.toplevel.wl_surface();
            shown.extend(surface_elements(renderer, surface, origin, scale));
        }

        for (surface, corner) in self.layers.on(BELOW) {
            let corner = corner.to_physical_precise_round(scale);
            shown.extend(surface_elements(renderer, surface, corner, scale));
        }

        let mut target = renderer.bind(image)?;
        let background = Color32F::new(0.12, 0.12, 0.14, 1.0);
        let result = damage.render_output(renderer, &mut target, 1, &shown, background)?;
        changes.clear();
        changes.extend(result.damage.into_iter().flatten());
        *is_fresh |= !changes.is_empty();

        let (output, time) = (&self.output, started.elapsed());
        let layers = self.layers.on(ABOVE).chain(self.layers.on(BELOW));
        let others = suggestions.iter().map(|(surface, _)| surface);
        let others = others.chain(pointed.iter().map(|(surface, _)| surface));
        let others = others.chain(popups.iter().map(|(popup, _)| popup.wl_surface()));
        for surface in others.chain(layers.map(|(surface, _)| surface)) {
            let on_output = |_: &WlSurface, _: &SurfaceData| Some(output.clone());
            send_frames_surface_tree(surface, output, time, None, on_output);
        }
        for framed in self.windows.iter().filter(|framed| framed.is_mapped) {
            let origin = framed.content_area().loc - framed.window.geometry().loc;
            let visible = Rectangle::new(whole.loc - origin, whole.size);
            framed.window.output_enter(output, visible);
            framed.window.with_surfaces(|surface, data| {
                let compare = default_primary_scanout_output_compare;
                let states = &result.states;
                update_surface_primary_scanout_output(surface, output, data, states, compare);
            });
            framed
                .window
                .send_frame(output, time, None, surface_primary_scanout_output);
        }
        Ok(())
    }
}
