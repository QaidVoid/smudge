//! The color picker: a swatch that shows a color and opens a picker for it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::element::{Element, Placement};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::input::{Drag, Handled, Key, KeyEvent};
use smudge_core::reactive::{Memo, RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Edges, Length, pct, px};
use smudge_core::tree::Dirty;
use smudge_core::widget::{Panel, panel};
use smudge_core::widget_text::WidgetText;
use smudge_core::window::Cursor;
use smudge_text::{TextInputExt, text_input};

use crate::containers::column;
use crate::controls::{RING, slider_with_track};
use crate::image::image;

/// The side the swatch image is sampled for, including the default ring.
const SWATCH: f32 = 32.0;

/// The resolution of the saturation and value image on each axis.
const SQUARE: f32 = 200.0;

/// The side of the square's marker, its outline included.
const MARKER: f32 = 14.0;

/// The rows of pixels in the picture of the hues.
const HUE_ROWS: u32 = 4;

/// The two colors of the checkerboard that shows how opaque a color is.
const CHECKER: [Color; 2] = [Color::rgb(255, 255, 255), Color::rgb(204, 204, 204)];

/// The key of the binding that writes the color the parts of the picker
/// have chosen. It reads the bound color untracked, so a write from outside
/// never wakes it.
struct Write;

/// The key of the binding that moves the parts of the picker to a color
/// written from outside. It mounts before [`Write`], so a color written
/// after the picker was built reaches the parts before they are read back.
struct Follow;

/// The key of the binding that shows the color in the hex field.
struct Shown;

/// The key of the binding that reads the hex field's text.
struct Typed;

/// A color on the axes the picker moves it on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsv {
    /// The hue, in degrees around the color wheel.
    hue: f64,
    /// The saturation, from 0 for gray to 1 for the purest color.
    saturation: f64,
    /// The value, from 0 for black to 1 for the brightest color.
    value: f64,
    /// The alpha, from 0 for transparent to 1 for opaque.
    alpha: f64,
}

impl Hsv {
    /// The color as the picker writes it to the signal it is bound to.
    fn to_color(self) -> Color {
        let (s, v) = (self.saturation.clamp(0.0, 1.0), self.value.clamp(0.0, 1.0));
        let wheel = self.hue.rem_euclid(360.0) / 60.0;
        let sector = wheel.floor();
        let turn = wheel - sector;
        let p = v * (1.0 - s);
        let q = v * (1.0 - s * turn);
        let t = v * (1.0 - s * (1.0 - turn));
        let (r, g, b) = match sector as u32 % 6 {
            0 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        };
        let channel = |share: f64| (share * 255.0).round() as u8;
        Color::rgba(
            channel(r),
            channel(g),
            channel(b),
            channel(self.alpha.clamp(0.0, 1.0)),
        )
    }

    /// The color on the picker's axes. A gray has no hue and reads as red.
    fn from_color(color: Color) -> Self {
        let (r, g, b) = (
            f64::from(color.r) / 255.0,
            f64::from(color.g) / 255.0,
            f64::from(color.b) / 255.0,
        );
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let spread = most - least;
        let hue = if spread == 0.0 {
            0.0
        } else if most == r {
            60.0 * ((g - b) / spread).rem_euclid(6.0)
        } else if most == g {
            60.0 * ((b - r) / spread + 2.0)
        } else {
            60.0 * ((r - g) / spread + 4.0)
        };
        Self {
            hue,
            saturation: if most == 0.0 { 0.0 } else { spread / most },
            value: most,
            alpha: f64::from(color.a) / 255.0,
        }
    }
}

/// The color written as `#rrggbb`, or as `#rrggbbaa` when it lets
/// something through.
fn hex(color: Color) -> String {
    if color.is_opaque() {
        format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
    } else {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            color.r, color.g, color.b, color.a
        )
    }
}

/// The color `text` names as `#rrggbb` or `#rrggbbaa`, with or without the
/// `#` and with whitespace at either end ignored, or `None` for any other
/// text.
fn parse_hex(text: &str) -> Option<Color> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    // `from_str_radix` would read a leading `+` as a sign.
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    match digits.len() {
        6 => Some(Color::rgb(byte(0)?, byte(2)?, byte(4)?)),
        8 => Some(Color::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
        _ => None,
    }
}

/// The saturation and value square of `hue`: white at its top left, the
/// pure hue at its top right and black along its bottom.
fn square_image(hue: f64) -> Image {
    let side = SQUARE as u32;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        let value = 1.0 - f64::from(y) / f64::from(side - 1);
        for x in 0..side {
            let saturation = f64::from(x) / f64::from(side - 1);
            pixels.extend_from_slice(&bytes(
                Hsv {
                    hue,
                    saturation,
                    value,
                    alpha: 1.0,
                }
                .to_color(),
            ));
        }
    }
    Image::from_straight_rgba(side, side, pixels).expect("the square has pixels")
}

/// The track of the hue slider: the pure hues from red around the wheel
/// back to red, one pixel per degree.
fn hue_track() -> Image {
    let degrees = 360_u32;
    let rows = HUE_ROWS;
    let mut pixels = Vec::with_capacity((degrees * rows * 4) as usize);
    for _ in 0..rows {
        for degree in 0..degrees {
            pixels.extend_from_slice(&bytes(
                Hsv {
                    hue: (f64::from(degree) + 0.5) * 360.0 / f64::from(degrees),
                    saturation: 1.0,
                    value: 1.0,
                    alpha: 1.0,
                }
                .to_color(),
            ));
        }
    }
    Image::from_straight_rgba(degrees, rows, pixels).expect("the track has pixels")
}

/// The track of the alpha slider: `color` over the checkerboard, with
/// nothing of it at the left and all of it at the right. Its pixels are
/// twice the `size` layout gave the track, so the checkerboard keeps squares
/// of two logical pixels at the scale of one and of two.
fn alpha_track(color: Color, size: Size) -> Image {
    let pixels = |length: f32| (length.round() * 2.0).clamp(2.0, 4096.0) as u32;
    let (width, height) = (pixels(size.width), pixels(size.height));
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&over(
                color,
                (f64::from(x) + 0.5) / f64::from(width),
                checker(x / 4, y / 4),
            ));
        }
    }
    Image::from_straight_rgba(width, height, pixels).expect("the track has pixels")
}

/// The swatch of `color` over the checkerboard, in pixels twice the
/// swatch's size.
fn swatch_image(color: Color) -> Image {
    let side = (2.0 * (SWATCH - 2.0 * RING - 2.0)) as u32;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            pixels.extend_from_slice(&over(
                color,
                f64::from(color.a) / 255.0,
                checker(x / 4, y / 4),
            ));
        }
    }
    Image::from_straight_rgba(side, side, pixels).expect("the swatch has pixels")
}

/// The checkerboard color of the square at the cell `x`, `y`.
fn checker(x: u32, y: u32) -> Color {
    CHECKER[((x + y) % 2) as usize]
}

/// `color` with the share `alpha` of it laid over `under`, as opaque
/// straight RGBA8.
fn over(color: Color, alpha: f64, under: Color) -> [u8; 4] {
    let mix = |over: u8, under: u8| {
        (alpha * f64::from(over) + (1.0 - alpha) * f64::from(under)).round() as u8
    };
    [
        mix(color.r, under.r),
        mix(color.g, under.g),
        mix(color.b, under.b),
        255,
    ]
}

/// `color` as straight RGBA8.
fn bytes(color: Color) -> [u8; 4] {
    [color.r, color.g, color.b, color.a]
}

/// The signals the parts of the picker share.
#[derive(Clone)]
struct Parts {
    /// The color the picker is bound to.
    color: RwSignal<Color>,
    /// The hue the hue slider holds, in degrees.
    hue: RwSignal<f64>,
    /// The saturation the marker's horizontal place holds.
    saturation: RwSignal<f64>,
    /// The value the marker's vertical place holds.
    value: RwSignal<f64>,
    /// The alpha the alpha slider holds.
    alpha: RwSignal<f64>,
    /// The text of the hex field.
    text: RwSignal<String>,
    /// The text of the hex field that `color` has already.
    taken: Rc<RefCell<String>>,
    /// Whether the hex field shows the invalid state.
    invalid: RwSignal<bool>,
}

impl Parts {
    fn new(color: &RwSignal<Color>) -> Parts {
        let Hsv {
            hue,
            saturation,
            value,
            alpha,
        } = Hsv::from_color(color.get());
        let text = hex(color.get());
        Parts {
            color: color.clone(),
            hue: crate::signal(hue),
            saturation: crate::signal(saturation),
            value: crate::signal(value),
            alpha: crate::signal(alpha),
            taken: Rc::new(RefCell::new(text.clone())),
            text: crate::signal(text),
            invalid: crate::signal(false),
        }
    }

    /// Writes the color that `text` names, unless the field held that text
    /// before.
    fn take(&self, text: &str) {
        if *self.taken.borrow() == text {
            return;
        }
        text.clone_into(&mut self.taken.borrow_mut());
        let typed = parse_hex(text);
        if let Some(next) = typed {
            set_if_changed(&self.color, next);
        }
        set_if_changed(&self.invalid, typed.is_none());
    }

    /// Writes the color typed since the last update, for what reads it in the
    /// same event.
    fn take_typed(&self) {
        let text = self.text.read(Clone::clone);
        self.take(&text);
    }
}

/// Creates a swatch bound to `color` that opens a picker under it.
///
/// A press opens the picker below the swatch and closes it again, and so do
/// Enter and Space while the swatch holds the focus. The picker holds a
/// saturation and value square, a hue slider and an alpha slider, each of
/// which writes `color` as it moves, and a hex field that writes `color`
/// once its text is `#rrggbb` or `#rrggbbaa`, with or without the `#`, and
/// shows the invalid state while its text is anything else, an empty field
/// included. The square takes the focus when the picker opens. Left and
/// Right move its marker's saturation and Up and Down its value, by a
/// hundredth, and Page Up and Page Down the value by a tenth. Tab walks the
/// square, the two sliders and the hex field. Escape closes the picker and
/// the focus returns to the swatch, as it does after a press outside. A
/// write to `color` from outside moves every part of the picker, one made
/// before the picker is first shown included, and only a change the user
/// makes in the picker writes `color`. A screen
/// reader hears a color well whose value is the color in hex, and the square
/// as a slider whose value names its saturation and brightness in percent.
/// Give the swatch a name with [`accessible_label`](Element::accessible_label).
///
/// Style the `color-picker` and its `color-swatch`, or the `color-popup`
/// containing `color-square`, `slider.hue`, `slider.alpha` and `text-input.hex`.
/// Each slider has a `slider-track` and `slider-thumb`. The thumb and pointer
/// follow the gradient inside the track's border and padding. Both sliders
/// increase to the right and ignore presses and drags on an empty gradient.
///
/// The pointer and `color-marker` follow the painted content of
/// `color-gradient`, even when the square or the gradient has borders or
/// padding. Pressing in the square or dragging beyond the gradient clamps
/// the selection to its edges.
/// An empty gradient ignores the pointer.
/// Saturation always increases to the right. The checkerboard and the
/// marker's black and white rings use literal colors so they remain
/// legible against any picked color. The marker reserves a fixed 14-pixel
/// footprint around its center. Theme its fill rather than its dimensions.
/// State rules and `!important` can override the inline geometry.
///
/// The picker matches `:disabled`. The picker, square, sliders and hex field
/// can match `:focus-visible`, and the hex field matches `:invalid` while
/// the text does not name a color.
///
/// # Panics
///
/// Panics if the thread's default stylesheet is being destroyed at shutdown.
///
/// # Examples
///
/// ```
/// use smudge_core::geometry::Color;
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::color_picker;
///
/// let brush = RwSignal::new(Color::rgb(230, 150, 60));
/// let picker = color_picker(brush).accessible_label("Brush color");
/// ```
#[track_caller]
pub fn color_picker(color: RwSignal<Color>) -> Element<Panel> {
    let open = crate::signal(false);
    let parts = Parts::new(&color);
    let named = color.clone();
    let swatch = Memo::new(move || swatch_image(color.get()));
    let picker = {
        let parts = parts.clone();
        move || {
            controls(parts.clone())
                .style_name("color-popup")
                .trap_focus()
                .autofocus_first()
        }
    };
    let (toggle, key, expanded) = (open.clone(), open.clone(), open.clone());
    let swatch_box = panel()
        .style_name("color-picker")
        .default_stylesheet(crate::default_stylesheet())
        .role(Role::ColorWell)
        .accessible_value(move || hex(named.get()))
        .accessible_expanded(move || expanded.get())
        .focusable()
        .cursor(Cursor::Pointer)
        .on_press(move || toggle.update(|open| *open = !*open))
        .on_key(move |event| {
            // Keys from inside the open picker bubble here too, and belong
            // to the picker.
            let opens = matches!(event.key, Key::Enter | Key::Space);
            if event.pressed && !event.repeat && opens && !key.get() {
                key.set(true);
                return Handled::Yes;
            }
            Handled::No
        });
    bound(swatch_box, parts)
        .child(image(move || Some(swatch.get())).style_name("color-swatch"))
        .overlay(open, Placement::Below, picker)
}

/// Creates the controls of a [`color_picker`] in place, for a page or a dialog
/// that always shows them.
///
/// It has the square, the two sliders and the hex field, which work and are
/// bound to `color` as those of the picker are. The square comes first in the
/// Tab order. No key and no press closes anything, so Enter in it goes on to
/// the handlers around. A screen reader hears a group. Give it a name with
/// [`accessible_label`](Element::accessible_label).
///
/// Style the `color-panel` as the `color-popup` of the picker. It has no
/// background, border and padding of its own.
///
/// # Panics
///
/// Panics if the thread's default stylesheet is being destroyed at shutdown.
///
/// # Examples
///
/// ```
/// use smudge_core::geometry::Color;
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::color_panel;
///
/// let accent = RwSignal::new(Color::rgb(230, 150, 60));
/// let controls = color_panel(accent).accessible_label("Accent color");
/// ```
#[track_caller]
pub fn color_panel(color: RwSignal<Color>) -> Element<Panel> {
    let parts = Parts::new(&color);
    let controls = controls(parts.clone())
        .style_name("color-panel")
        .default_stylesheet(crate::default_stylesheet())
        .role(Role::Group);
    bound(controls, parts)
}

/// Keeps `parts` and the color they are bound to in step for as long as
/// `element` is mounted.
fn bound(element: Element<Panel>, parts: Parts) -> Element<Panel> {
    // The last color the parts wrote, which tells a write of their own from
    // one from outside.
    let written = Rc::new(Cell::new(parts.color.get()));
    let (writing, following, showing, typing) =
        (parts.clone(), parts.clone(), parts.clone(), parts);
    let followed = Rc::clone(&written);
    element
        .bind(
            Follow,
            move || {
                let now = following.color.get();
                if followed.get() != now {
                    followed.set(now);
                    let Hsv {
                        hue,
                        saturation,
                        value,
                        alpha,
                    } = Hsv::from_color(now);
                    set_if_changed(&following.hue, hue);
                    set_if_changed(&following.saturation, saturation);
                    set_if_changed(&following.value, value);
                    set_if_changed(&following.alpha, alpha);
                }
            },
            |_, ()| Dirty::Clean,
        )
        .bind(
            Write,
            move || {
                let next = Hsv {
                    hue: writing.hue.get(),
                    saturation: writing.saturation.get(),
                    value: writing.value.get(),
                    alpha: writing.alpha.get(),
                }
                .to_color();
                if writing.color.read(|color| *color) != next {
                    written.set(next);
                    writing.color.set(next);
                }
            },
            |_, ()| Dirty::Clean,
        )
        .bind(
            Shown,
            move || {
                let shown = hex(showing.color.get());
                // Untracked, so typing, which writes the text, never wakes
                // this and puts the color back.
                if showing.text.read(|text| !text.eq_ignore_ascii_case(&shown)) {
                    showing.text.set(shown);
                }
            },
            |_, ()| Dirty::Clean,
        )
        .bind(
            Typed,
            move || typing.text.with(|text| typing.take(text)),
            |_, ()| Dirty::Clean,
        )
}

/// Writes `value` to `signal` unless it already holds it, so a part that
/// lands where it was wakes nothing.
fn set_if_changed<T: Clone + PartialEq + 'static>(signal: &RwSignal<T>, value: T) {
    if signal.read(|now| *now != value) {
        signal.set(value);
    }
}

/// The square, the sliders and the hex field, each bound to its signal in
/// `parts`.
fn controls(parts: Parts) -> Element<Panel> {
    let (accepted, left) = (parts.clone(), parts.clone());
    let Parts {
        hue,
        saturation,
        value,
        alpha,
        text,
        invalid,
        ..
    } = parts;
    // The square depends on the hue alone, so moving the marker or the
    // alpha slider never fills it again.
    let square = {
        let hue = hue.clone();
        Memo::new(move || square_image(hue.get()))
    };
    let hue_image = hue_track();
    let alpha_size = crate::signal(Size::default());
    let alpha_image = {
        let size = alpha_size.clone();
        let (hue, saturation, value) = (hue.clone(), saturation.clone(), value.clone());
        Memo::new(move || {
            alpha_track(
                Hsv {
                    hue: hue.get(),
                    saturation: saturation.get(),
                    value: value.get(),
                    alpha: 1.0,
                }
                .to_color(),
                size.get(),
            )
        })
    };
    let origin = Rc::new(Cell::new(Point::default()));
    let content = Rc::new(Cell::new(Rect::default()));
    let pick = {
        let (saturation, value) = (saturation.clone(), value.clone());
        let origin = Rc::clone(&origin);
        let content = Rc::clone(&content);
        Rc::new(move |at: Point| {
            let rect = content.get();
            if rect.is_empty() {
                return;
            }
            let origin = origin.get();
            let x = (at.x - (rect.x0 - origin.x)) / rect.width();
            let y = (rect.y1 - origin.y - at.y) / rect.height();
            set_if_changed(&saturation, f64::from(x.clamp(0.0, 1.0)));
            set_if_changed(&value, f64::from(y.clamp(0.0, 1.0)));
        })
    };
    let keys = {
        let (saturation, value) = (saturation.clone(), value.clone());
        move |event: &KeyEvent| {
            if !event.pressed {
                return Handled::No;
            }
            // A step is a hundredth, so the marker lands where a drag can
            // reach too.
            let stepped = |now: f64, steps: f64| ((now * 100.0).round() + steps) / 100.0;
            let (sideways, upward) = match event.key {
                Key::ArrowLeft => (-1.0, 0.0),
                Key::ArrowRight => (1.0, 0.0),
                Key::ArrowUp => (0.0, 1.0),
                Key::ArrowDown => (0.0, -1.0),
                Key::PageUp => (0.0, 10.0),
                Key::PageDown => (0.0, -10.0),
                _ => return Handled::No,
            };
            if sideways != 0.0 {
                set_if_changed(
                    &saturation,
                    stepped(saturation.get(), sideways).clamp(0.0, 1.0),
                );
            }
            if upward != 0.0 {
                set_if_changed(&value, stepped(value.get(), upward).clamp(0.0, 1.0));
            }
            Handled::Yes
        }
    };
    let (press, drag) = (Rc::clone(&pick), pick);
    let shares = {
        let (saturation, value) = (saturation.clone(), value.clone());
        move || {
            let percent = |share: f64| (share * 100.0).round().to_string();
            WidgetText::COLOR_SHARES.with(&[
                ("saturation", &percent(saturation.get())),
                ("brightness", &percent(value.get())),
            ])
        }
    };
    let (across, down) = (saturation.clone(), value.clone());
    let marker = panel()
        .style_name("color-marker")
        .absolute()
        .inset(move || Edges {
            left: pct(across.get() as f32 * 100.0),
            top: pct((1.0 - down.get() as f32) * 100.0),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .margin(px(-MARKER / 2.0))
        .width(px(MARKER))
        .min_width(px(MARKER))
        .max_width(px(MARKER))
        .height(px(MARKER))
        .min_height(px(MARKER))
        .max_height(px(MARKER))
        .padding(px(0.0))
        .corner_radius(MARKER / 2.0)
        .border(1.0)
        .border_color(Color::rgb(0, 0, 0))
        .child(
            panel()
                .width(pct(100.0))
                .height(pct(100.0))
                .corner_radius(MARKER / 2.0)
                .border(2.0)
                .border_color(Color::WHITE),
        );
    column()
        .child(
            panel()
                .style_name("color-square")
                .on_layout(move |rect| origin.set(rect.origin()))
                // No one number says where the marker sits in two axes, so
                // the value names both shares instead of reporting a range.
                .role(Role::Slider)
                .accessible_label(|| WidgetText::COLOR_SQUARE.get())
                .accessible_value(shares)
                .focusable()
                .on_pointer_down(move |at| press(at))
                .on_drag(move |step| match step {
                    Drag::Moved(at) => {
                        drag(at);
                        Handled::Yes
                    }
                    _ => Handled::No,
                })
                .on_key(keys)
                .child(
                    image(move || Some(square.get()))
                        .style_name("color-gradient")
                        .width(pct(100.0))
                        .height(pct(100.0))
                        .child(
                            panel()
                                .width(pct(100.0))
                                .height(pct(100.0))
                                .on_layout(move |rect| content.set(rect))
                                .child(marker),
                        ),
                ),
        )
        .child(
            slider_with_track(
                hue,
                0.0..=360.0,
                1.0,
                image(move || Some(hue_image.clone())).style_name("slider-track"),
            )
            .class("hue")
            .accessible_label(|| WidgetText::HUE.get()),
        )
        .child(
            slider_with_track(
                alpha,
                0.0..=1.0,
                0.01,
                image(move || Some(alpha_image.get()))
                    .style_name("slider-track")
                    .on_layout(move |rect| {
                        if alpha_size.read(|size| *size != rect.size()) {
                            alpha_size.set(rect.size());
                        }
                    }),
            )
            .class("alpha")
            .accessible_label(|| WidgetText::ALPHA.get()),
        )
        .child(
            text_input(text)
                .class("hex")
                .on_key_first(move |event| {
                    if event.pressed && event.key == Key::Enter {
                        accepted.take_typed();
                    }
                    Handled::No
                })
                .on_focus_within(move |inside| {
                    if !inside {
                        left.take_typed();
                    }
                })
                .invalid(move || invalid.get())
                .role(Role::TextInput)
                .accessible_label(|| WidgetText::HEX_COLOR.get())
                .accessible_description(|| WidgetText::HEX_COLOR_HELP.get())
                .placeholder("#rrggbb"),
        )
}

#[cfg(test)]
#[path = "color_picker_tests.rs"]
mod tests;
