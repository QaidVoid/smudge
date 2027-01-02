//! Form controls bound to signals: a checkbox, a switch, a radio group, a
//! slider, a range slider, a number field, a progress bar and a spinner.

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use smudge_core::animation::{Spring, SpringState};
use smudge_core::element::{AnyElement, Element, IntoElement, Value};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{ButtonEvent, Drag, Handled, ImePurpose, Key, PointerButton};
use smudge_core::paint::PaintOp;
use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};
use smudge_core::reactive::{RwSignal, prelude::*, write_back};
use smudge_core::semantics::{Checked, Role, Semantics, ValueRange};
use smudge_core::style::{
    Align, ComputedText, EdgeValues, Edges, Length, WritingDirection, pct, px,
};
use smudge_core::timer::{self, TimerHandle};
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Panel, Widget, panel};
use smudge_core::window::{self, Cursor};

use smudge_text::{
    PressHold, TextInput, TextInputExt, label, rewrite_by_digits, select_all_by_touch, text_input,
};
use web_time::Instant;

use crate::containers::{column, row};
use crate::marks::{Shape, mark};
use crate::number_locale::{Locales, NumberExt, NumberLocale, Numbers, locales};

/// The focus ring the color picker's swatch and square reserve, in logical pixels.
pub(crate) const RING: f32 = 2.0;

/// Builds the row a labeled toggle lays out in: `indicator`, then the
/// label, with room for the focus ring, focusable and pressed by Enter and
/// Space.
fn toggle_row(
    name: &'static str,
    text: String,
    role: Role,
    on: RwSignal<bool>,
    indicator: impl IntoElement,
) -> Element<Panel> {
    let (state, flip) = (on.clone(), on);
    row()
        .style_name(name)
        .default_stylesheet(crate::default_stylesheet())
        .role(role)
        .accessible_label(text.clone())
        .accessible_checked(move || Checked::from(state.get()))
        .focusable()
        .activate_on_keys()
        .on_press(move || flip.update(|on| *on = !*on))
        .child(indicator)
        .child(label(text))
}

/// Creates a checkbox labeled `text` that shows and toggles `checked`.
///
/// A press, Enter or Space toggles it, and a screen reader hears a checkbox
/// that is checked or not.
///
/// The `checkbox` contains a `checkbox-box` with a `mark`, and a `label`.
/// The row matches `:checked` while selected and `:disabled` when disabled.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::checkbox;
///
/// let grid = RwSignal::new(true);
/// let toggle = checkbox("Show the grid", grid);
/// ```
#[track_caller]
pub fn checkbox(text: impl Into<String>, checked: RwSignal<bool>) -> Element<Panel> {
    let indicator = row().style_name("checkbox-box").child(mark(Shape::Check));
    toggle_row("checkbox", text.into(), Role::CheckBox, checked, indicator)
}

/// Creates a switch labeled `text` that shows and toggles `on`.
///
/// A press, Enter or Space toggles it, and a screen reader hears a switch
/// that is on or off.
///
/// The `switch` contains a `switch-track` with a `switch-thumb`, and a `label`.
/// The row matches `:checked` while on and `:disabled` when disabled.
/// The thumb uses `--accent-text` on the checked track and `--surface`
/// on the unchecked track. It goes to the other end at once, and slides there
/// when a rule gives `switch-thumb` a `transition`. Reduced motion skips the
/// slide.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::switch;
///
/// let snap = RwSignal::new(false);
/// let toggle = switch("Snap to grid", snap);
/// ```
#[track_caller]
pub fn switch(text: impl Into<String>, on: RwSignal<bool>) -> Element<Panel> {
    let left = Rc::new(Cell::new(0.0));
    let thumb = SwitchThumb {
        track: Rc::clone(&left),
        started: timer::now(),
        at: Cell::default(),
        spring: Cell::default(),
        moving: Cell::new(false),
    };
    let indicator = Element::new(SwitchTrack { left })
        .row()
        .style_name("switch-track")
        .child(Element::new(thumb).style_name("switch-thumb"));
    toggle_row("switch", text.into(), Role::Switch, on, indicator)
}

/// The track of a switch, which tells its thumb where it starts.
struct SwitchTrack {
    /// The left side of the track in paint coordinates.
    left: Rc<Cell<f32>>,
}

impl Widget for SwitchTrack {
    fn laid_out(&mut self, rect: Rect, _content: Rect) {
        self.left.set(rect.x0);
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// The thumb of a switch. Layout puts it at its new end at once, and it paints
/// on the way there while its `transition` moves it.
struct SwitchThumb {
    /// The left side of the track.
    track: Rc<Cell<f32>>,
    /// The time the seconds of its springs count from.
    started: Instant,
    /// How far from the left side of the track it last painted.
    at: Cell<Option<f32>>,
    /// The spring that moves it, and where that is.
    spring: Cell<Option<(Spring, SpringState)>>,
    /// Whether it had not arrived at its last paint.
    moving: Cell<bool>,
}

impl Widget for SwitchThumb {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
        let target = cx.rect.x0 - self.track.get();
        let from = self.at.get().unwrap_or(target);
        let spring = cx.style.paint.transform_transition();
        let spring = spring.filter(|_| !cx.reduced_motion);
        let Some(spring) = spring else {
            self.at.set(Some(target));
            self.spring.set(None);
            self.moving.set(false);
            return;
        };
        let now = self.started + Duration::from_secs_f64(cx.now);
        let mut state = match self.spring.get() {
            Some((before, state)) if before == spring => state,
            _ => SpringState::new(spring, from, now),
        };
        let (at, _, settled) = state.step(target, now);
        self.at.set(Some(at));
        self.spring.set(Some((spring, state)));
        self.moving.set(!settled);
        let by = Point {
            x: at - target,
            y: 0.0,
        };
        for op in out.iter_mut().filter(|_| by.x != 0.0) {
            match op {
                PaintOp::FillRect { rect, brush, .. }
                | PaintOp::StrokeRect { rect, brush, .. }
                | PaintOp::StrokeSides { rect, brush, .. } => {
                    *rect = rect.translated(by);
                    *brush = brush.translated(by);
                }
                PaintOp::Shadow { rect, .. } => *rect = rect.translated(by),
                PaintOp::InnerShadow { rect, hole, .. } => {
                    *rect = rect.translated(by);
                    *hole = hole.translated(by);
                }
                PaintOp::Path(path) => {
                    *path = Arc::new(PathPaint::clone(path).translated(by));
                }
                _ => {}
            }
        }
    }

    fn animating(&self, _cx: &PaintCx<'_>) -> bool {
        self.moving.get()
    }
}

/// Returns `value` moved onto the nearest step of `step` that lies in
/// `range`, counting the steps from the range's start, or from zero when
/// the range has no finite start.
///
/// The start is always a step, and so is an end that lies a whole number
/// of steps away but for rounding error. Both come back exactly as the
/// range holds them. Rounding error counts as a few of the last digits the
/// range's numbers hold and at most a sixteenth of a step, so steps stay apart at
/// any size and a real half step is never taken for an error.
///
/// A NaN end of the range counts as no bound, an end below the start as
/// the start, and a NaN value as the start. A step that is not finite and
/// positive leaves the value where it is, inside the range.
fn snap(value: f64, range: &RangeInclusive<f64>, step: f64) -> f64 {
    let (min, max) = (*range.start(), *range.end());
    let min = if min.is_nan() { f64::NEG_INFINITY } else { min };
    let max = if max.is_nan() {
        f64::INFINITY
    } else {
        max.max(min)
    };
    let origin = if min.is_finite() { min } else { 0.0 };
    let value = if value.is_nan() { origin } else { value };
    let clamped = value.clamp(min, max);
    if !(step.is_finite() && step > 0.0) {
        return clamped;
    }
    let hair = |size: f64| (size * f64::EPSILON * 4.0).min(step / 16.0);
    let steps_to_end = (max - origin) / step;
    let whole = steps_to_end.round();
    let reaches_end = (origin + whole * step - max).abs() <= hair(origin.abs().max(max.abs()));
    let first = if min.is_finite() { 0.0 } else { min };
    let last = if reaches_end {
        whole
    } else {
        steps_to_end.floor()
    };
    let count = ((value - origin) / step).round().clamp(first, last);
    if !count.is_finite() {
        return clamped;
    }
    if count == 0.0 {
        return origin;
    }
    if reaches_end && count == last {
        return max;
    }
    let offset = count * step;
    let stepped = origin + offset;
    if stepped.fract() == 0.0 {
        return stepped.clamp(min, max);
    }
    let size = origin.abs().max(offset.abs());
    short_decimal(stepped, size)
        .filter(|short| (short - stepped).abs() <= hair(size))
        .unwrap_or(stepped)
        .clamp(min, max)
}

/// Returns the number `steps` steps of `step` from `value`, counted from
/// the step nearest to it and kept inside `range`.
///
/// The last step can lie short of the range's end. A value between the two
/// has no step above it, so stepping up keeps it instead of going back.
fn step_by(value: f64, steps: f64, range: &RangeInclusive<f64>, step: f64) -> f64 {
    let next = snap(snap(value, range, step) + steps * step, range, step);
    if steps > 0.0 && value <= *range.end() {
        next.max(value)
    } else {
        next
    }
}

/// Returns `value` rounded to the decimals that fourteen digits of a number
/// of `size` leave, which drops the digits that adding up decimal steps
/// makes up. Zero comes back without a sign. Returns `None` for a number too
/// long to write.
fn short_decimal(value: f64, size: f64) -> Option<f64> {
    let decimals = (14.0 - size.log10().ceil()).clamp(0.0, 64.0) as usize;
    let mut digits = [0_u8; 64];
    let mut rest = &mut digits[..];
    write!(rest, "{value:.decimals$}").ok()?;
    let written = 64 - rest.len();
    let short: f64 = std::str::from_utf8(&digits[..written]).ok()?.parse().ok()?;
    Some(short + 0.0)
}

/// How far the wheel turns for one step of a number field, a line of a
/// mouse wheel, in logical pixels.
const WHEEL_LINE: f32 = 40.0;

/// What layout gave a slider: its content box in the control's local
/// coordinates and the widths of its thumbs. The widths are the ones before
/// rounding, which do not depend on where a thumb lies.
#[derive(Clone, Copy, Default, PartialEq)]
struct Track {
    left: f32,
    size: Size,
    thumbs: [f32; 2],
}

impl Track {
    /// How far the track stays from the sides of the content box, half the
    /// wider thumb, so a thumb stays inside at both ends. A thumb wider than
    /// half the slider reaches past the ends instead, so there is always a
    /// track to drag along.
    fn inset(self) -> f32 {
        let [first, second] = self.thumbs;
        (first.max(second) / 2.0).min(self.size.width / 4.0)
    }

    /// The distance between the thumb's two resting places.
    fn length(self) -> f32 {
        self.size.width - 2.0 * self.inset()
    }

    /// Returns the distance from the reading start to the pointer.
    fn along(self, x: f32, direction: WritingDirection) -> f32 {
        let offset = x - self.left - self.inset();
        if direction == WritingDirection::RightToLeft {
            self.length() - offset
        } else {
            offset
        }
    }
}

/// The part of a slider that measures its own track for pointer input.
pub struct SliderArea {
    track: RwSignal<Track>,
    direction: Option<RwSignal<WritingDirection>>,
}

impl Widget for SliderArea {
    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if let Some(current) = &self.direction
            && current.read(|value| *value != direction)
        {
            current.set(direction);
        }
    }

    fn laid_out(&mut self, rect: Rect, content: Rect) {
        let measured = Track {
            left: content.x0 - rect.x0,
            size: content.size(),
            ..self.track.get()
        };
        if self.track.read(|current| *current != measured) {
            self.track.set(measured);
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// The share of `range` that `value` holds, from 0 to 100, or 0 for a
/// value the range cannot place.
fn value_share(value: &RwSignal<f64>, range: &RangeInclusive<f64>) -> f32 {
    let (min, max) = (*range.start(), *range.end());
    let share = (value.get() - min) / (max - min);
    if max > min && share.is_finite() {
        share.clamp(0.0, 1.0) as f32 * 100.0
    } else {
        0.0
    }
}

/// Creates a slider that picks a number of `range` in steps of `step`,
/// bound to `value`.
///
/// A press or a drag along the track sets the number under the pointer.
/// The minimum is at the reading start. The horizontal arrows move the
/// thumb in their physical direction. Down steps the value down and Up
/// steps it up, Page Up and Page Down step it by ten steps, and Home and
/// End go to the minimum and maximum whatever the step divides. When the
/// steps stop short of the maximum, a key that steps up keeps the maximum
/// and one that steps down goes on from the last step, while the pointer
/// always lands on the nearest step.
/// Every other number it sets lies on a step and inside the range, a
/// negative step counts as its size, and the steps count from the range's
/// start. A step can be as small as the numbers of the range can tell
/// apart. A screen reader hears a slider with its number and range. Give it a name
/// with [`accessible_label`](Element::accessible_label).
///
/// The `slider` contains a `slider-track` with a `slider-fill`, and a
/// `slider-thumb`. It matches `:disabled` when disabled.
///
/// The `width` and the `height` of the thumb and the `height` of the track
/// are ordinary rules, and the pointer follows them. Both sit in the middle
/// of the slider's height. The middle of the thumb moves along the track,
/// which stays half a thumb from each side but never gets shorter than half
/// the slider, so a wider thumb reaches past the sides. The whole slider
/// takes presses, however small the thumb is.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::slider;
///
/// let opacity = RwSignal::new(0.5);
/// let control = slider(opacity, 0.0..=1.0, 0.05).accessible_label("Opacity");
/// ```
#[track_caller]
pub fn slider(value: RwSignal<f64>, range: RangeInclusive<f64>, step: f64) -> Element<SliderArea> {
    let (filled, spanned) = (value.clone(), range.clone());
    slider_on_track(
        value,
        range,
        step,
        None,
        panel().style_name("slider-track").child(
            panel()
                .height(pct(100.0))
                .width(move || pct(value_share(&filled, &spanned)))
                .style_name("slider-fill"),
        ),
    )
}

/// The slider content box and the gradient painted inside it, in the
/// same coordinates.
#[derive(Clone, Copy, Default)]
struct GradientLane {
    content: Rect,
    image: Rect,
}

impl GradientLane {
    fn start_shift(self) -> f32 {
        self.image.x0 - self.content.x0
    }
}

/// Creates a physical left-to-right slider for the color picker. The
/// in-flow child measures the exact content box the image stretches over.
/// The thumb remains a sibling of the track, clear of its clipping.
pub(crate) fn slider_with_track(
    value: RwSignal<f64>,
    range: RangeInclusive<f64>,
    step: f64,
    track: Element<impl Widget>,
) -> Element<SliderArea> {
    let gradient = crate::signal(GradientLane::default());
    let measured = gradient.clone();
    let track = track.child(
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .on_layout(move |rect| measured.update(|g| g.image = rect)),
    );
    slider_on_track(value, range, step, Some(gradient), track)
}

/// Keeps the track and the thumbs out of flow so other children neither
/// move them nor have to fit beside them. The frame centers both across the
/// slider. The thumbs hang in a box as wide as the frame, so a thumb whose
/// width is a share of it keeps that width wherever the track ends.
fn slider_content(
    geometry: RwSignal<Track>,
    gradient: Option<RwSignal<GradientLane>>,
    track: Element<impl Widget>,
    thumbs: Element<Panel>,
) -> Element<Panel> {
    let sized = geometry.clone();
    let inset = move || {
        let side = px(geometry.get().inset());
        Edges {
            left: side,
            right: side,
            top: Length::Auto,
            bottom: Length::Auto,
        }
    };
    let frame = row()
        .align_items(Align::Center)
        .absolute()
        .size(move || sized.get().size)
        .child(track.absolute().inset(inset));
    let thumbs = thumbs.row().align_items(Align::Center).absolute();
    let Some(gradient) = gradient else {
        return frame.child(thumbs.inset(Edges::all(px(0.0))));
    };
    let measured = gradient.clone();
    frame
        .on_layout(move |rect| measured.update(|g| g.content = rect))
        .child(thumbs.inset(move || {
            let g = gradient.get();
            if g.image.is_empty() {
                return Edges::all(px(0.0));
            }
            Edges {
                left: px(0.0),
                right: px(0.0),
                top: px(g.image.y0 - g.content.y0),
                bottom: px(g.content.y1 - g.image.y1),
            }
        }))
}

/// Places a thumb with its middle at `share` percent of the track, or of the
/// image of `gradient`, and reports its width as thumb `index` of `track`.
fn slider_thumb(
    track: RwSignal<Track>,
    gradient: Option<RwSignal<GradientLane>>,
    index: usize,
    share: impl Fn() -> f32 + Clone + 'static,
) -> Element<Panel> {
    let geometry = track.clone();
    let along = share.clone();
    let start = move || {
        let geometry = geometry.get();
        let gradient = gradient.as_ref().map(Get::get);
        let (before, after) = match gradient.filter(|g| !g.image.is_empty()) {
            Some(g) => (g.start_shift(), g.content.x1 - g.image.x1),
            None => (geometry.inset(), geometry.inset()),
        };
        let share = along() / 100.0;
        before - share * (before + after) - geometry.thumbs[index] / 2.0
    };
    panel()
        .absolute()
        .inset(move || EdgeValues::Logical {
            start: Length::Percent(share()),
            end: Length::Auto,
            top: Length::Auto,
            bottom: Length::Auto,
        })
        .margin_edges(move || EdgeValues::Logical {
            start: start(),
            end: 0.0,
            top: 0.0,
            bottom: 0.0,
        })
        .on_exact_size(move |size| {
            if track.read(|track| track.thumbs[index] != size.width) {
                track.update(|track| track.thumbs[index] = size.width);
            }
        })
        .style_name("slider-thumb")
}

#[track_caller]
fn slider_on_track(
    value: RwSignal<f64>,
    range: RangeInclusive<f64>,
    step: f64,
    gradient: Option<RwSignal<GradientLane>>,
    track_element: Element<impl Widget>,
) -> Element<SliderArea> {
    let direction = gradient
        .is_none()
        .then(|| crate::signal(WritingDirection::LeftToRight));
    let step = step.abs();
    let track = crate::signal(Track::default());
    let (pointer_direction, key_direction, thumb_direction) =
        (direction.clone(), direction.clone(), direction.clone());
    let (sized, spanned) = (value.clone(), range.clone());
    let thumb_share = move || value_share(&sized, &spanned);

    let set_at = {
        let (value, range, track) = (value.clone(), range.clone(), track.clone());
        let gradient = gradient.clone();
        move |x: f32| {
            let track = track.get();
            let (position, across) = if let Some(measured) = &gradient {
                let g = measured.get();
                if g.image.is_empty() {
                    return;
                }
                (x - track.left - g.start_shift(), g.image.width())
            } else {
                (
                    track.along(x, slider_direction(&pointer_direction)),
                    track.length(),
                )
            };
            if across <= 0.0 {
                return;
            }
            let fraction = f64::from((position / across).clamp(0.0, 1.0));
            let (min, max) = (*range.start(), *range.end());
            let next = snap(min + fraction * (max - min), &range, step);
            if next.is_finite() && value.get() != next {
                value.set(next);
            }
        }
    };
    let (press_at, drag_at) = (set_at.clone(), set_at);
    let keys = {
        let (value, range) = (value.clone(), range.clone());
        move |key: &Key| -> Option<f64> {
            let steps = match crate::reading_key(key, slider_direction(&key_direction)) {
                Key::ArrowLeft | Key::ArrowDown => -1.0,
                Key::ArrowRight | Key::ArrowUp => 1.0,
                Key::PageDown => -10.0,
                Key::PageUp => 10.0,
                Key::Home => return Some(*range.start()),
                Key::End => return Some(*range.end()),
                _ => return None,
            };
            Some(step_by(value.get(), steps, &range, step))
        }
    };
    let (announced, key_value) = (value.clone(), value.clone());
    let reported = range.clone();
    let (geometry, thumb_track) = (track.clone(), track.clone());
    let thumb_gradient = gradient.clone();
    Element::new(SliderArea { track, direction })
        .style_name("slider")
        .default_stylesheet(crate::default_stylesheet())
        .role(Role::Slider)
        .accessible_range(move || ValueRange {
            value: announced.get(),
            min: *reported.start(),
            max: *reported.end(),
        })
        .focusable()
        .on_pointer_down(move |at| press_at(at.x))
        .on_drag(move |step| match step {
            Drag::Moved(at) => {
                drag_at(at.x);
                Handled::Yes
            }
            _ => Handled::No,
        })
        .on_key(move |event| {
            if !event.pressed {
                return Handled::No;
            }
            let Some(next) = keys(&event.key) else {
                return Handled::No;
            };
            if next.is_finite() && key_value.get() != next {
                key_value.set(next);
            }
            Handled::Yes
        })
        .child(slider_content(
            geometry,
            gradient,
            track_element,
            panel()
                .writing_direction(move || slider_direction(&thumb_direction))
                .child(slider_thumb(thumb_track, thumb_gradient, 0, thumb_share)),
        ))
}

fn slider_direction(direction: &Option<RwSignal<WritingDirection>>) -> WritingDirection {
    direction
        .as_ref()
        .map_or(WritingDirection::LeftToRight, Get::get)
}

/// Makes `thumb` one of the two of a [`RangeSlider`].
fn range_thumb(
    thumb: Element<Panel>,
    label: Value<String>,
    announced: impl Fn() -> ValueRange + 'static,
    mut steps_with: impl FnMut(&Key) -> bool + 'static,
    mut grabs: impl FnMut(f32) + 'static,
    disabled: Value<bool>,
) -> Element<Panel> {
    thumb
        .role(Role::Slider)
        .accessible_label(label)
        .accessible_range(announced)
        .disabled(disabled)
        .focusable()
        .on_pointer_down(move |at| grabs(at.x))
        .on_key_with_direction(move |event, direction| {
            if event.pressed && steps_with(crate::reading_key(&event.key, direction)) {
                Handled::Yes
            } else {
                Handled::No
            }
        })
}

/// The key of the binding that swaps a pair an outside write left crossed,
/// so no thumb sits past the other while the control is mounted.
struct Uncross;

/// The builder of a range slider, which [`range_slider`] creates and
/// [`RangeSlider::step`] and the naming and disabling methods fill.
pub struct RangeSlider {
    /// The signal that holds the low thumb's value.
    low: RwSignal<f64>,
    /// The signal that holds the high thumb's value.
    high: RwSignal<f64>,
    /// The range both thumbs move in.
    range: RangeInclusive<f64>,
    /// The size of one arrow step, or `None` for a hundredth of the range.
    step: Option<f64>,
    /// The names the thumbs announce, the low one first.
    names: Option<(Value<String>, Value<String>)>,
    /// The name the group announces, when the app gave one.
    name: Option<Value<String>>,
    /// Whether the control is disabled: the thumbs take neither the focus
    /// nor a press, and the pointer moves no thumb.
    disabled: Value<bool>,
}

impl RangeSlider {
    /// Returns the slider whose arrows and page keys land on steps of
    /// `step`, counted from the range's start, and whose presses and drags
    /// land on the nearest step. Home and End go to the ends of the range
    /// whatever the step divides. A negative step counts as its size. A
    /// step that is not finite and positive, and no step at all, is a
    /// hundredth of the range.
    pub fn step(mut self, step: f64) -> Self {
        self.step = Some(step);
        self
    }

    /// Names the thumbs, which a screen reader announces, instead of the
    /// defaults "minimum" and "maximum". The low thumb's name comes first.
    pub fn accessible_labels(
        mut self,
        low: impl Into<Value<String>>,
        high: impl Into<Value<String>>,
    ) -> Self {
        self.names = Some((low.into(), high.into()));
        self
    }

    /// Names the group that holds the thumbs, which a screen reader
    /// announces before them.
    pub fn accessible_label(mut self, name: impl Into<Value<String>>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Returns the slider with both thumbs disabled while `disabled` reads
    /// `true`: they take neither the focus nor a press, and the pointer
    /// moves no thumb.
    pub fn disabled(mut self, disabled: impl Into<Value<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }
}

impl IntoElement for RangeSlider {
    fn into_any(self) -> AnyElement {
        let RangeSlider {
            low,
            high,
            range,
            step,
            names,
            name,
            disabled,
        } = self;
        let step = step
            .map(|step| step.abs())
            .filter(|step| step.is_finite() && *step > 0.0)
            .unwrap_or_else(|| (*range.end() - *range.start()).abs() / 100.0);
        let (low_label, high_label) = names.unwrap_or_else(|| {
            (
                Value::Static(String::from("minimum")),
                Value::Static(String::from("maximum")),
            )
        });
        let track = crate::signal(Track::default());
        let direction = crate::signal(WritingDirection::LeftToRight);
        let grabbed: Rc<Cell<Option<bool>>> = Rc::new(Cell::new(None));
        let grab_offset: Rc<Cell<f32>> = Rc::new(Cell::new(0.0));
        let stopped = |high_side: bool, next: f64, stop_at: f64| {
            if !next.is_finite() {
                return next;
            }
            if high_side {
                next.max(stop_at)
            } else {
                next.min(stop_at)
            }
        };
        let share = {
            let (low, high, range) = (low.clone(), high.clone(), range.clone());
            move |high_side: bool| -> f32 {
                let value = if high_side { high.get() } else { low.get() };
                let (min, max) = (*range.start(), *range.end());
                let share = (value - min) / (max - min);
                if max > min && share.is_finite() {
                    (share.clamp(0.0, 1.0) * 100.0) as f32
                } else {
                    0.0
                }
            }
        };
        let low_share = {
            let share = share.clone();
            move || share(false)
        };
        let high_share = move || share(true);
        let low_thumb = slider_thumb(track.clone(), None, 0, low_share.clone()).class("low");
        let high_thumb = slider_thumb(track.clone(), None, 1, high_share.clone()).class("high");
        let place = {
            let (low, high, range, track) =
                (low.clone(), high.clone(), range.clone(), track.clone());
            move |high_side: bool, along: f32| {
                let across = track.get().length();
                if across <= 0.0 {
                    return;
                }
                let fraction = f64::from((along / across).clamp(0.0, 1.0));
                let (min, max) = (*range.start(), *range.end());
                let next = snap(min + fraction * (max - min), &range, step);
                let (mine, stop_at) = if high_side {
                    (high.clone(), low.get())
                } else {
                    (low.clone(), high.get())
                };
                let next = stopped(high_side, next, stop_at);
                if next.is_finite() && mine.get() != next {
                    mine.set(next);
                }
            }
        };
        let (press_place, drag_place) = (place.clone(), place);
        let nearer_high = {
            let (low, high, range, track) =
                (low.clone(), high.clone(), range.clone(), track.clone());
            move |along: f32| -> bool {
                let across = track.get().length();
                if across <= 0.0 {
                    return false;
                }
                let fraction = f64::from((along / across).clamp(0.0, 1.0));
                let (min, max) = (*range.start(), *range.end());
                let at = min + fraction * (max - min);
                at - low.get() > high.get() - at
            }
        };
        let (press_near, drag_near) = (nearer_high.clone(), nearer_high);
        // Reports whether the key belongs to the thumb, so a thumb at its
        // stop still keeps the key from its ancestors.
        let step_at = {
            let (low, high, range) = (low.clone(), high.clone(), range.clone());
            move |high_side: bool, key: &Key| -> bool {
                let (mine, stop_at) = if high_side {
                    (high.clone(), low.get())
                } else {
                    (low.clone(), high.get())
                };
                let raw = mine.get();
                // An endpoint Home or End wrote can sit off the steps:
                // outward keys keep it, a step back lands on the nearest
                // step inside.
                let at_end = raw == *range.end();
                let current = snap(raw, &range, step);
                let off_grid = current != raw;
                let (headed, exact) = match key {
                    Key::ArrowRight | Key::ArrowUp | Key::PageUp if at_end => (raw, true),
                    Key::ArrowLeft | Key::ArrowDown if at_end && off_grid => (current, true),
                    Key::ArrowLeft | Key::ArrowDown => (current - step, false),
                    Key::ArrowRight | Key::ArrowUp => (current + step, false),
                    Key::PageDown => (current - 10.0 * step, false),
                    Key::PageUp => (current + 10.0 * step, false),
                    Key::Home => (*range.start(), true),
                    Key::End => (*range.end(), true),
                    _ => return false,
                };
                let next = if exact {
                    headed
                } else {
                    snap(headed, &range, step)
                };
                // A landing that a bound pulled back can lie behind the
                // value, so a page never carries the thumb the other way.
                let next = match key {
                    Key::PageDown if next > raw => raw,
                    Key::PageUp if next < raw => raw,
                    _ => next,
                };
                let next = stopped(high_side, next, stop_at);
                if next.is_finite() && mine.get() != next {
                    mine.set(next);
                }
                true
            }
        };
        let (low_steps, high_steps) = {
            let (step_at, step_at_high) = (step_at.clone(), step_at);
            (
                move |key: &Key| step_at(false, key),
                move |key: &Key| step_at_high(true, key),
            )
        };
        let (low_report, high_report) = (low.clone(), high.clone());
        let (low_bound, high_bound) = (low.clone(), high.clone());
        let (low_span, high_span) = (range.clone(), range);
        let (press_grab, drag_grab, low_grab_src, high_grab_src) = (
            grabbed.clone(),
            grabbed.clone(),
            grabbed.clone(),
            grabbed.clone(),
        );
        let (press_offset, drag_offset, low_offset_src, high_offset_src) = (
            grab_offset.clone(),
            grab_offset.clone(),
            grab_offset.clone(),
            grab_offset,
        );
        // A thumb hears its press in its own frame, where its center
        // sits half a thumb in from the left.
        let (low_width, high_width) = (track.clone(), track.clone());
        let (low_grab, high_grab) = (
            move |pointer_x: f32| {
                low_grab_src.set(Some(false));
                low_offset_src.set(pointer_x - low_width.get().thumbs[0] / 2.0);
            },
            move |pointer_x: f32| {
                high_grab_src.set(Some(true));
                high_offset_src.set(pointer_x - high_width.get().thumbs[1] / 2.0);
            },
        );
        // The ring shows around the focused thumb, so the reserve stays
        // transparent.
        let along = {
            let (direction, track) = (direction.clone(), track.clone());
            move |x| track.get().along(x, direction.get())
        };
        let press_along = along.clone();
        let mut area = Element::new(SliderArea {
            track: track.clone(),
            direction: Some(direction.clone()),
        })
        .style_name("range-slider")
        .default_stylesheet(crate::default_stylesheet())
        .disabled(disabled.clone())
        .role(Role::Group);
        if let Some(name) = name {
            area = area.accessible_label(name);
        }
        area.bind(
            Uncross,
            {
                let (low, high) = (low.clone(), high.clone());
                move || {
                    let (low_value, high_value) = (low.get(), high.get());
                    if low_value > high_value {
                        write_back(|| {
                            low.set(high_value);
                            high.set(low_value);
                        });
                    }
                }
            },
            |_, ()| smudge_core::tree::Dirty::Clean,
        )
        .keeps_focus()
        .on_pointer_down(move |at| {
            let along = press_along(at.x);
            let which = press_near(along);
            press_grab.set(Some(which));
            press_offset.set(0.0);
            press_place(which, along);
        })
        .on_drag(move |step| match step {
            Drag::Moved(at) => {
                let along = along(at.x - drag_offset.get());
                let which = drag_grab.get().unwrap_or_else(|| {
                    let which = drag_near(along);
                    drag_grab.set(Some(which));
                    which
                });
                drag_place(which, along);
                Handled::Yes
            }
            // The drag is over, or another observer took it.
            _ => {
                drag_grab.set(None);
                drag_offset.set(0.0);
                Handled::No
            }
        })
        .child(slider_content(
            track,
            None,
            panel().style_name("slider-track").child(
                panel()
                    .absolute()
                    .inset(move || EdgeValues::Logical {
                        start: Length::Percent(low_share()),
                        end: Length::Percent(100.0 - high_share()),
                        top: px(0.0),
                        bottom: px(0.0),
                    })
                    .style_name("slider-fill"),
            ),
            panel()
                // One lane for both circles, so a press lands on the circle under the pointer.
                .child(range_thumb(
                    low_thumb,
                    low_label,
                    move || ValueRange {
                        value: low_report.get(),
                        min: *low_span.start(),
                        max: high_bound.get(),
                    },
                    low_steps,
                    low_grab,
                    disabled.clone(),
                ))
                .child(range_thumb(
                    high_thumb,
                    high_label,
                    move || ValueRange {
                        value: high_report.get(),
                        min: low_bound.get(),
                        max: *high_span.end(),
                    },
                    high_steps,
                    high_grab,
                    disabled,
                )),
        ))
        .into_any()
    }
}

/// Creates a range slider that picks the low and the high of a pair, bound
/// to `low` and `high`, with both thumbs moving in `range`.
///
/// The two thumbs are one track with the stretch between them filled: a
/// press on the track moves the thumb it lies nearer to, and a drag moves
/// the thumb it grabbed. No thumb crosses the other: a drag or a step that
/// would stops at the thumb it meets, and a write from outside that
/// crosses the pair swaps the two back. A press on the track leaves the
/// keyboard focus where it is, so a thumb that holds it keeps it.
///
/// Each thumb is its own Tab stop, and the arrows step the thumb the
/// keyboard is on, Page Up and Page Down by ten steps, and Home and End to
/// the ends of the range. The minimum is at the reading start and the
/// horizontal arrows move the focused thumb in their physical direction.
/// The arrows and the page keys land on steps of
/// [`RangeSlider::step`], counted from the range's start, and a press or a
/// drag lands on the nearest step, or on a hundredth of the range when the
/// app set no step. A thumb that meets the other stops at whatever value
/// the other holds, which an app can seed off the steps. The range's ends
/// should be finite numbers. A screen reader hears a group holding the two
/// thumbs, each a slider with its value and the stretch it can still move
/// in, bounded by the other thumb, named "minimum" and "maximum" unless
/// the app names them with [`RangeSlider::accessible_labels`]. Name the
/// group itself with [`RangeSlider::accessible_label`].
///
/// The `range-slider` contains a `slider-track` with a `slider-fill`,
/// plus `slider-thumb.low` and `slider-thumb.high`. The group and both
/// thumbs match `:disabled` when disabled. Rules set their sizes as they do
/// for a [`slider`], and the two thumbs can differ.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::range_slider;
///
/// let (low, high) = (RwSignal::new(20.0), RwSignal::new(80.0));
/// let filter = range_slider(low, high, 10.0..=100.0).step(5.0);
/// ```
#[track_caller]
pub fn range_slider(
    low: RwSignal<f64>,
    high: RwSignal<f64>,
    range: RangeInclusive<f64>,
) -> RangeSlider {
    RangeSlider {
        low,
        high,
        range,
        step: None,
        names: None,
        name: None,
        disabled: Value::Static(false),
    }
}

#[cfg(test)]
#[path = "controls_tests.rs"]
mod tests;

/// The key of the binding that shows an outside write to a number field's
/// number in its text.
struct Follow;

/// Returns how many decimals `number` is written with.
fn decimals(number: f64) -> usize {
    format!("{number}")
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len())
}

/// A number whose text differs between any two languages with other marks,
/// digits or groups.
const PROBE: &str = "-1234567.5";

/// The language that a number field writes and reads.
#[derive(Clone)]
struct InLocale {
    /// Returns the numbers of the language that shows.
    locales: Locales,
    /// The numbers that the text is written in, once the field follows them.
    now: Rc<RefCell<Option<Rc<dyn Numbers>>>>,
    /// Whether the field has the focus. The groups have no marks meanwhile, so
    /// that every mark in the text is one that the person typed.
    focused: Rc<Cell<bool>>,
}

/// The text of a number field and the number it was last written from,
/// which tells an edit from a number the field shows.
#[derive(Clone)]
struct NumberText {
    /// The language of the text, or `None` for plain numbers.
    locale: Option<InLocale>,
    /// The text the input shows and edits.
    text: RwSignal<String>,
    /// The number the field last showed.
    shown: Rc<Cell<f64>>,
    /// The decimals that write every step of the range in full, which the
    /// range's start and the step decide together. A part of the start
    /// beyond fourteen digits of the step counts for nothing.
    decimals: usize,
}

impl NumberText {
    /// Writes `number` with the field's decimals.
    fn format(&self, number: f64) -> String {
        let plain = format!("{number:.*}", self.decimals);
        match self.numbers() {
            Some((numbers, grouped)) => numbers.localized(&plain, grouped),
            None => plain,
        }
    }

    /// Returns the numbers that the text is written in and whether it has marks
    /// between the groups.
    fn numbers(&self) -> Option<(Rc<dyn Numbers>, bool)> {
        let locale = self.locale.as_ref()?;
        let now = locale.now.borrow().clone()?;
        Some((now, !locale.focused.get()))
    }

    /// Writes the text for a field that got the focus or lost it. What the
    /// person typed stays.
    fn focus(&self, inside: bool) {
        if let Some(locale) = &self.locale {
            let edited = self.edited();
            locale.focused.set(inside);
            if !edited {
                self.show(self.shown.get());
            }
        }
    }

    /// Follows the language and writes the text in it, also one that the person
    /// is still typing. Returns whether the text is up to date with `number`.
    fn follow(&self, number: f64) -> bool {
        let Some(locale) = &self.locale else {
            return false;
        };
        let next = (locale.locales)();
        let before = locale.now.replace(Some(Rc::clone(&next)));
        let Some(before) = before else {
            self.show(number);
            return true;
        };
        let grouped = !locale.focused.get();
        let shown = self.shown.get();
        if before.localized(PROBE, true) != next.localized(PROBE, true) {
            let plain = format!("{shown:.*}", self.decimals);
            let text = self.text.read(Clone::clone);
            if text == before.localized(&plain, grouped) {
                self.show(shown);
            } else if let Some(typed) = before.typed(&text) {
                self.text.set(next.localized(&typed.to_string(), grouped));
            }
        }
        shown == number
    }

    /// Shows `number` in the text.
    fn show(&self, number: f64) {
        self.shown.set(number);
        self.text.set(self.format(number));
    }

    /// Returns whether the text is no longer what the field showed.
    fn edited(&self) -> bool {
        let shown = self.format(self.shown.get());
        self.text.with(|text| *text != shown)
    }

    /// Returns the number the text reads as.
    fn read(&self) -> Option<f64> {
        self.text.read(|text| match self.numbers() {
            Some((numbers, _)) => numbers.typed(text),
            None => text.trim().parse().ok(),
        })
    }
}

/// How far a press must travel before it becomes a drag of a number
/// field's number, in logical pixels.
const DRAG_START: f32 = 4.0;

/// How much a held Shift slows a number field's drag, tenfold.
const SLOW_DRAG: f64 = 0.1;

/// The horizontal drag a number field with a [`NumberField::drag_speed`]
/// turns into value changes, and the hold that keeps its text out of the
/// press until the press has decided.
struct FieldDrag {
    /// The hold the input keeps the press under while the field decides.
    /// While it is claimed the drag owns the number: the wheel, the step
    /// keys and Enter leave it alone, because a step they took would be lost
    /// to the next move from the anchor. The focus leaving drops an edit
    /// instead of committing it.
    hold: PressHold,
    /// Where the press began, relative to the field's text.
    press: Cell<Point>,
    /// Whether the press became a drag.
    dragging: Cell<bool>,
    /// The x and the number the drag moves from, retaken when Shift joins
    /// or leaves, so slowing a drag never moves the number back.
    anchor: Cell<(f32, f64)>,
    /// Whether the anchor was taken with Shift held.
    slow: Cell<bool>,
    /// The x of the last move, which a change of speed anchors from.
    last: Cell<f32>,
    /// The number change of one logical pixel of drag.
    speed: f64,
    /// The signal that holds the number.
    value: RwSignal<f64>,
    /// The range the number moves in.
    range: RangeInclusive<f64>,
    /// The size of one step.
    step: f64,
}

impl FieldDrag {
    /// Watches a drag that changes `value` of `range` in steps of `step`,
    /// at `speed` per logical pixel.
    fn new(speed: f32, value: RwSignal<f64>, range: RangeInclusive<f64>, step: f64) -> FieldDrag {
        FieldDrag {
            hold: PressHold::new(),
            press: Cell::new(Point { x: 0.0, y: 0.0 }),
            dragging: Cell::new(false),
            anchor: Cell::new((0.0, 0.0)),
            slow: Cell::new(false),
            last: Cell::new(0.0),
            speed: f64::from(speed),
            value,
            range,
            step,
        }
    }

    /// Takes the press over, so the input holds its caret back.
    fn press(&self, event: &ButtonEvent) -> Handled {
        if event.button != PointerButton::Primary {
            return Handled::No;
        }
        self.press.set(event.position);
        self.dragging.set(false);
        self.hold.claim();
        Handled::Yes
    }

    /// Moves the number once the press has travelled far enough, by the
    /// speed times the distance from the anchor, stepped and clamped.
    ///
    /// A change of speed anchors at the last position, so the move that
    /// brought the change travels on at the speed it names.
    fn drag(&self, at: Point, slow_now: bool) {
        if !self.hold.is_claimed() {
            return;
        }
        if !self.dragging.get() {
            let from = self.press.get();
            if (at.x - from.x).hypot(at.y - from.y) <= DRAG_START {
                return;
            }
            self.dragging.set(true);
            self.last.set(from.x);
            self.anchor.set((from.x, self.value.get()));
            self.slow.set(slow_now);
        }
        if slow_now != self.slow.get() {
            self.anchor.set((self.last.get(), self.value.get()));
            self.slow.set(slow_now);
        }
        let (from_x, base) = self.anchor.get();
        let rate = self.speed * if slow_now { SLOW_DRAG } else { 1.0 };
        let next = snap(
            base + f64::from(at.x - from_x) * rate,
            &self.range,
            self.step,
        );
        if next.is_finite() && self.value.get() != next {
            self.value.set(next);
        }
        self.last.set(at.x);
    }

    /// Ends the hold: a drag puts it down, a still press places the caret.
    fn release(&self) {
        if !self.hold.is_claimed() {
            return;
        }
        if self.dragging.get() {
            self.hold.release();
        } else {
            self.hold.click();
        }
    }

    /// Puts the hold down without a click.
    fn cancel(&self) {
        self.dragging.set(false);
        self.hold.release();
    }

    /// Puts a drag down that ended without reaching the field, as when the
    /// window lost the focus while the button was held. A hold a press has
    /// just taken stays, because the end belongs to the drag it replaces.
    fn dropped(&self) {
        if self.dragging.get() {
            self.dragging.set(false);
            self.hold.release();
        }
    }
}

/// Fits the input of a number field to one with a language. The field has it
/// with the language, so one without it carries no code for that.
type Prepare = fn(Element<TextInput>) -> Element<TextInput>;

/// The builder of a number field, which [`number_field`] creates and
/// [`NumberField::drag_speed`] fills.
pub struct NumberField {
    /// The name the field announces.
    name: String,
    /// The signal that holds the number.
    value: RwSignal<f64>,
    /// The range the number moves in.
    range: RangeInclusive<f64>,
    /// The size of one step.
    step: f64,
    /// The number change of one logical pixel of horizontal drag, or
    /// `None` for a field that does not drag.
    drag_speed: Option<f32>,
    /// The language of the numbers.
    locale: Option<(Locales, Prepare)>,
}

impl NumberExt for NumberField {
    fn locale(mut self, locale: impl Fn() -> NumberLocale + 'static) -> Self {
        self.locale = Some((locales(locale), |input| {
            rewrite_by_digits(input).purpose(ImePurpose::Number)
        }));
        self
    }
}

impl NumberField {
    /// Returns the field whose number a horizontal drag across its text
    /// changes by `speed` per logical pixel.
    ///
    /// A press that moves more than four logical pixels before release
    /// becomes a drag: the number follows the pointer from the number the
    /// press began with, clamped and stepped, and the field does not take
    /// the text caret. A press that stays still edits the text as before.
    /// Shift slows the drag tenfold, for fine changes, and the field shows
    /// the column resize cursor over its text while it can be dragged. Until
    /// the press ends, typing, the step keys, Enter and the wheel leave the
    /// number alone, and moving the focus away drops an edit not yet
    /// committed. A negative speed counts as its size, and a speed of no use, zero or
    /// one that is not finite, leaves the field without a drag.
    pub fn drag_speed(mut self, speed: f32) -> Self {
        self.drag_speed = (speed.is_finite() && speed != 0.0).then(|| speed.abs());
        self
    }
}

impl IntoElement for NumberField {
    fn into_any(self) -> AnyElement {
        let NumberField {
            name,
            value,
            range,
            step,
            drag_speed,
            locale,
        } = self;
        let step = step.abs();
        let start = *range.start();
        let start = short_decimal(start, step).unwrap_or(start);
        let text = NumberText {
            locale: locale.as_ref().map(|(locales, _)| InLocale {
                locales: Rc::clone(locales),
                now: Rc::default(),
                focused: Rc::default(),
            }),
            text: crate::signal(String::new()),
            shown: Rc::new(Cell::new(0.0)),
            decimals: decimals(start).max(decimals(step)),
        };
        text.show(value.get());
        let focused = crate::signal(false);
        let (written, shown_text) = (value.clone(), text.clone());
        let (kept, left_text) = (value.clone(), text.clone());
        let commit = {
            let (value, text, range) = (value.clone(), text.clone(), range.clone());
            Rc::new(move || {
                // Text nobody edited reads the number as it is, even one off the
                // steps written from outside.
                if !text.edited() {
                    return;
                }
                if let Some(typed) = text.read().filter(|typed| typed.is_finite()) {
                    let next = snap(typed, &range, step);
                    if value.get() != next {
                        value.set(next);
                    }
                }
                text.show(value.get());
            })
        };
        let nudge = {
            let (value, text, range) = (value.clone(), text.clone(), range.clone());
            let commit = Rc::clone(&commit);
            Rc::new(move |steps: f64| {
                commit();
                let next = step_by(value.get(), steps, &range, step);
                if value.get() != next {
                    value.set(next);
                }
                // The text shows the step at once, so a second step in the same
                // frame reads it rather than the number before.
                text.show(next);
            })
        };
        let (announced, reported) = (value.clone(), range.clone());
        let focus_text = text.clone();
        let mut input = select_all_by_touch(text_input(text.text))
            .role(Role::SpinButton)
            .accessible_label(name)
            .accessible_range(move || ValueRange {
                value: announced.get(),
                min: *reported.start(),
                max: *reported.end(),
            })
            .grow(1.0);
        if let Some((_, prepare)) = locale {
            input = prepare(input);
        }
        let drag =
            drag_speed.map(|speed| Rc::new(FieldDrag::new(speed, value.clone(), range, step)));
        if let Some(drag) = &drag {
            input = input
                .cursor(Cursor::ColumnResize)
                .press_hold(drag.hold.clone());
        }
        let held = {
            let hold = drag.as_ref().map(|drag| drag.hold.clone());
            move || hold.as_ref().is_some_and(PressHold::is_claimed)
        };
        let (wheel_held, blur_held) = (held.clone(), held.clone());
        let stepper = |shape: Shape, steps: f64| {
            let nudge = Rc::clone(&nudge);
            row()
                .grow(1.0)
                .style_name("number-stepper")
                .class(if shape == Shape::Up { "up" } else { "down" })
                .keeps_focus()
                .on_press(move || nudge(steps))
                .child(mark(shape))
        };
        let (key_nudge, wheel_nudge, blur) =
            (Rc::clone(&nudge), Rc::clone(&nudge), Rc::clone(&commit));
        let enter = commit;
        let (track_focus, wheel_focus) = (focused.clone(), focused);
        // The wheel's distance not yet turned into a step.
        let turned = Rc::new(Cell::new(0.0_f32));
        let mut surface = row().style_name("number-editor").grow(1.0);
        if let Some(drag) = drag {
            let (press_drag, move_drag, up_drag, ended_drag) = (
                Rc::clone(&drag),
                Rc::clone(&drag),
                Rc::clone(&drag),
                Rc::clone(&drag),
            );
            let (step_drag, cancelled_drag) = (Rc::clone(&drag), Rc::clone(&drag));
            surface = surface
                .on_button_down(move |event| press_drag.press(&event))
                .on_button_move(move |event| move_drag.drag(event.position, event.modifiers.shift))
                .on_button_up(move |_| up_drag.release())
                .on_pointer_cancel(move || cancelled_drag.cancel())
                .on_drag(move |step| match step {
                    Drag::Moved(_) if step_drag.dragging.get() => Handled::Yes,
                    Drag::Ended => {
                        ended_drag.dropped();
                        Handled::No
                    }
                    _ => Handled::No,
                });
        }
        row()
            .style_name("number-field")
            .default_stylesheet(crate::default_stylesheet())
            // An outside write to the number shows in the text, unless the
            // text already reads that number.
            .bind(
                Follow,
                move || {
                    let number = written.get();
                    if shown_text.follow(number) {
                        return;
                    }
                    // Untracked, so typing, which writes the text, never wakes
                    // this and puts the number back.
                    if shown_text.read() == Some(number) {
                        shown_text.shown.set(number);
                    } else {
                        shown_text.show(number);
                    }
                },
                |_, ()| smudge_core::tree::Dirty::Clean,
            )
            .on_focus_within(move |inside| {
                track_focus.set(inside);
                if inside {
                    focus_text.focus(true);
                    return;
                }
                if blur_held() {
                    left_text.show(kept.get());
                } else {
                    blur();
                }
                focus_text.focus(false);
            })
            .on_key_capture(move |event| {
                if !event.pressed {
                    return Handled::No;
                }
                let steps = match event.key {
                    Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown | Key::Enter
                        if held() =>
                    {
                        return Handled::Yes;
                    }
                    Key::ArrowUp => 1.0,
                    Key::ArrowDown => -1.0,
                    Key::PageUp => 10.0,
                    Key::PageDown => -10.0,
                    Key::Enter => {
                        enter();
                        return Handled::No;
                    }
                    _ => return Handled::No,
                };
                key_nudge(steps);
                Handled::Yes
            })
            .on_wheel(move |delta| {
                if wheel_held() {
                    return Handled::No;
                }
                if !wheel_focus.get() || delta.y == 0.0 || !delta.y.is_finite() {
                    return Handled::No;
                }
                let mut sum = turned.get();
                if sum * delta.y < 0.0 {
                    sum = 0.0;
                }
                sum += delta.y;
                let lines = (sum / WHEEL_LINE).trunc();
                turned.set(sum - lines * WHEEL_LINE);
                if lines != 0.0 {
                    wheel_nudge(-f64::from(lines));
                }
                Handled::Yes
            })
            .child(surface.child(input.placeholder("0")))
            .child(panel().style_name("number-divider"))
            .child(
                column()
                    .style_name("number-steppers")
                    .child(stepper(Shape::Up, 1.0))
                    .child(stepper(Shape::Down, -1.0)),
            )
            .into_any()
    }
}

/// Creates a field named `name` that holds a number of `range`, in steps
/// of `step`, bound to `value`.
///
/// The text can be typed. It is read when Enter is pressed, which then goes on
/// to the handlers around the field, and when the
/// focus leaves the field after an edit: a number is moved onto a step of
/// the range, as a [`slider`] does, and text that is no number puts the
/// field back to `value`. Without an edit neither writes `value`, so a
/// number written from outside can lie off the steps until the user edits
/// or steps it. The text shows as many decimals as the range's start and
/// the step need to write every step in full, and rounds a number off the
/// steps to them. Up and Down step the number, Page Up and Page
/// Down by ten steps, and so do the arrows beside it and the wheel while
/// the field holds the focus, a step for each line it turns. A screen
/// reader hears a spin button called `name` with its number and range.
/// The field does not drag until [`NumberField::drag_speed`] says how
/// fast.
///
/// It writes `1234.5` until [`NumberExt::locale`] gives it a language. Then the
/// text has the marks and the digits of that, and is read as
/// [`NumberLocale::read`] says. The marks between groups go while the field has
/// the focus, so what is typed next to them cannot be misread.
///
/// The `number-field` contains a `number-editor` with a `text-input`,
/// a `number-divider` and a `number-steppers` column. Each of
/// `number-stepper.up` and `number-stepper.down` contains a `mark`.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::number_field;
///
/// let width = RwSignal::new(12.0);
/// let field = number_field("Width", width, 1.0..=512.0, 1.0);
/// ```
#[track_caller]
pub fn number_field(
    name: impl Into<String>,
    value: RwSignal<f64>,
    range: RangeInclusive<f64>,
    step: f64,
) -> NumberField {
    NumberField {
        name: name.into(),
        value,
        range,
        step,
        drag_speed: None,
        locale: None,
    }
}

/// One choice of a [`RadioGroup`].
struct Choice<T> {
    /// The value the group's signal holds while this choice is the chosen
    /// one.
    value: T,
    /// The choice's text.
    label: String,
    /// Whether the choice is disabled, so it can be neither chosen nor
    /// focused, and the arrows pass it over.
    disabled: Value<bool>,
}

/// The builder of a radio group, which [`radio_group`] creates and
/// [`RadioGroup::option`] fills.
pub struct RadioGroup<T: PartialEq + Clone + 'static> {
    /// The signal that holds the chosen value.
    selected: RwSignal<T>,
    /// The choices added so far, in order.
    choices: Vec<Choice<T>>,
    /// Whether the choices lay out in a row instead of a column.
    horizontal: bool,
    /// The name the app gives the group, or `None` for a group a screen
    /// reader announces by its choices alone.
    name: Option<Value<String>>,
}

impl<T: PartialEq + Clone + 'static> RadioGroup<T> {
    /// Returns the group with a choice of `value`, shown as `label`, added
    /// at the end.
    ///
    /// The choices keep the order they were added in, which the arrows walk
    /// and the projection reports each choice's place by.
    pub fn option(mut self, value: T, label: impl Into<String>) -> Self {
        self.choices.push(Choice {
            value,
            label: label.into(),
            disabled: Value::Static(false),
        });
        self
    }

    /// Returns the group with a choice of `value`, shown as `label`, added
    /// at the end, that is disabled while `disabled` reads `true`: it can
    /// be neither chosen nor focused, and the arrows pass it over.
    pub fn option_disabled(
        mut self,
        value: T,
        label: impl Into<String>,
        disabled: impl Into<Value<bool>>,
    ) -> Self {
        self.choices.push(Choice {
            value,
            label: label.into(),
            disabled: disabled.into(),
        });
        self
    }

    /// Returns the group with its choices laid out in a row instead of a
    /// column.
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }

    /// Names the group, which a screen reader announces before its choices.
    pub fn accessible_label(mut self, name: impl Into<Value<String>>) -> Self {
        self.name = Some(name.into());
        self
    }
}

impl<T: PartialEq + Clone + 'static> IntoElement for RadioGroup<T> {
    fn into_any(self) -> AnyElement {
        let RadioGroup {
            selected,
            choices,
            horizontal,
            name,
        } = self;
        let count = choices.len();
        let mut group = if horizontal {
            row().class("horizontal")
        } else {
            column()
        };
        group = group
            .style_name("radio-group")
            .default_stylesheet(crate::default_stylesheet())
            .role(Role::Group)
            .accessible_set_size(count)
            .navigate_with_all_arrows();
        if let Some(name) = name {
            group = group.accessible_label(name);
        }
        for (index, choice) in choices.into_iter().enumerate() {
            group = group.child(radio_option(choice, index, selected.clone()));
        }
        group.into_any()
    }
}

/// Builds one option of a radio group: a circle with a dot while it is the
/// chosen one, and a label a press chooses by.
fn radio_option<T: PartialEq + Clone + 'static>(
    choice: Choice<T>,
    index: usize,
    selected: RwSignal<T>,
) -> Element<Panel> {
    let Choice {
        value,
        label: text,
        disabled,
    } = choice;
    let (checked, picked, press) = (selected.clone(), selected.clone(), selected.clone());
    let (checked_value, picked_value, press_value) = (value.clone(), value.clone(), value.clone());
    let indicator = row()
        .style_name("radio-circle")
        .child(panel().style_name("radio-dot"));
    row()
        .style_name("radio")
        .role(Role::RadioButton)
        .accessible_label(text.clone())
        .accessible_checked(move || Checked::from(checked.get() == checked_value))
        .accessible_selected(move || picked.get() == picked_value)
        .accessible_position(index)
        .disabled(disabled)
        .focusable()
        .activate_on_keys()
        .on_press(move || press.set(press_value.clone()))
        .on_arrow_focus(move || selected.set(value.clone()))
        .child(indicator)
        .child(label(text))
}

/// Creates a radio group whose chosen value `selected` holds, which
/// [`RadioGroup::option`] fills with choices.
///
/// The group is one Tab stop: Tab enters it at the chosen choice, or at the
/// first when no choice matches `selected`, and the next Tab leaves it. The
/// arrow keys move the choice and the focus together, Down and Right to the
/// next choice and Up and Left to the one before it, wrapping at the ends.
/// Left and Right swap in a right-to-left group. A press on a choice, or
/// Enter or Space on the focused one, chooses it. If an arrow lands on the
/// already focused choice, it still chooses it. A disabled choice can be
/// neither chosen nor focused. The arrows skip it, even when it was
/// disabled while focused. A screen reader hears a group, named by
/// [`RadioGroup::accessible_label`], of radio buttons, the chosen one
/// checked, each with its place in the set of choices.
///
/// The `radio-group` has class `horizontal` in a row. Each `radio`
/// contains a `radio-circle` with a `radio-dot`, and a `label`. The selected
/// option matches `:checked`. Disabled options match `:disabled`.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::radio_group;
///
/// # #[derive(Clone, PartialEq)]
/// # enum Size { Small, Large }
/// let size = RwSignal::new(Size::Small);
/// let group = radio_group(size)
///     .option(Size::Small, "Small")
///     .option(Size::Large, "Large")
///     .accessible_label("Brush size");
/// ```
#[track_caller]
pub fn radio_group<T: PartialEq + Clone + 'static>(selected: RwSignal<T>) -> RadioGroup<T> {
    RadioGroup {
        selected,
        choices: Vec::new(),
        horizontal: false,
        name: None,
    }
}

/// The seconds a spinner's arc needs for a turn, unless a stylesheet sets
/// `animation-duration`.
const TURN_PERIOD: f64 = 1.0;

/// The seconds an unknown-length task's stripe needs to cross the track
/// once, unless a stylesheet sets `animation-duration`.
const STRIPE_PERIOD: f64 = 2.0;

/// The share of the track a stripe is long.
const STRIPE_SHARE: f32 = 0.25;

/// The share of a spinner's size its arc strokes with.
const ARC_OF_SIZE: f32 = 8.0;

/// The radians of a turn the spinner's arc covers, three quarters of a
/// circle.
const ARC_SWEEP: f32 = 3.0 * std::f32::consts::FRAC_PI_2;

/// The least a spinner measures, in logical pixels, when the text around
/// it is tiny.
const MIN_SPINNER: f32 = 12.0;

/// The seconds one phase of a reduced-motion pulse takes, bright or dim.
const PULSE_HALF: f64 = 0.6;

/// The dim phase's share of the ink's alpha, in 255ths.
const PULSE_DIM: u8 = 90;

/// Where a control is in the motion it repeats.
#[derive(Default)]
struct Rounds {
    /// The seconds a round took at the last paint, and the share of a round
    /// the control is ahead of the frame's clock.
    pace: Cell<Option<(f64, f64)>>,
}

impl Rounds {
    /// Returns how far the control is in its round, from 0 to 1, or `None`
    /// while it rests. A round takes `own` seconds, unless the stylesheet sets
    /// another time, and one that changes goes on from where it is.
    fn at(&self, cx: &PaintCx<'_>, own: f64) -> Option<f64> {
        let duration = cx.style.paint.animation_duration();
        let period = duration.map_or(own, |duration| duration.as_secs_f64());
        let (before, ahead) = self.pace.get().unwrap_or((period, 0.0));
        if period == 0.0 {
            self.pace.set(Some((period, 0.0)));
            return None;
        }
        let turns = cx.now / period;
        let ahead = if before == period {
            ahead
        } else if before == 0.0 {
            -turns
        } else {
            (cx.now / before + ahead).rem_euclid(1.0) - turns
        };
        self.pace.set(Some((period, ahead)));
        Some((turns + ahead).rem_euclid(1.0))
    }
}

/// Returns whether a stylesheet stops the motion a widget repeats.
fn rests(cx: &PaintCx<'_>) -> bool {
    let duration = cx.style.paint.animation_duration();
    duration.is_some_and(|duration| duration.is_zero())
}

/// The wake an animated control keeps for its pulse: a timer that fires
/// once a pulse phase and counts the flips, which a paint binding tracks,
/// so a flip repaints the control and its paint reads the new alpha off
/// the frame's time. The timer lives only while the control pulses: it
/// arms when reduced motion turns on, or a bar of unknown length mounts
/// under it, and retires when that ends, because the window paces the
/// control itself while its widget reports that it animates. A control that
/// a stylesheet rests has no pulse.
struct Pulse {
    /// The flips the timer has counted.
    flips: RwSignal<u32>,
    /// Whether a stylesheet rests the control.
    rests: RwSignal<bool>,
    /// The live timer, held while the control pulses. Dropping it takes
    /// the timer's deadline with it.
    timer: RefCell<Option<TimerHandle>>,
}

impl Pulse {
    /// Creates a pulse whose timer nobody runs yet.
    fn new() -> Rc<Pulse> {
        Rc::new(Pulse {
            flips: RwSignal::new(0),
            rests: RwSignal::new(false),
            timer: RefCell::new(None),
        })
    }

    /// Arms the timer once. A binding's read runs under the owner the
    /// control mounts in, so the timer dies when the control unmounts,
    /// whatever the handle holds. The tick holds the pulse weakly, so the
    /// timer's entry never keeps a retired pulse alive.
    fn arm(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        let pulse = Rc::downgrade(self);
        let half = Duration::from_secs_f64(PULSE_HALF);
        let timer = timer::every_after(half, half, move || {
            if let Some(pulse) = pulse.upgrade() {
                pulse.tick();
            }
        });
        *self.timer.borrow_mut() = Some(timer);
    }

    /// Retires the timer, whose deadline then holds nothing. The binding
    /// that armed it calls this when the control no longer pulses.
    fn disarm(&self) {
        *self.timer.borrow_mut() = None;
    }

    /// Arms the timer while the control pulses, and retires it otherwise.
    fn follow(self: &Rc<Self>, moves: bool) {
        if moves && window::reduced_motion() && !self.rests.get() {
            self.arm();
        } else {
            self.disarm();
        }
    }

    /// Takes the time a stylesheet gives the control's motion.
    fn set_duration(&self, duration: Option<Duration>) {
        self.rests
            .set(duration.is_some_and(|duration| duration.is_zero()));
    }

    /// Counts one flip, whose repaint shows the pulse's next phase. The
    /// timer only lives while the control pulses, so nothing counts at
    /// any other time.
    fn tick(&self) {
        self.flips.update(|flips| *flips += 1);
    }
}

/// Returns which half of a reduced-motion pulse `elapsed` sits in.
fn pulse_phase(elapsed: f64) -> u64 {
    (elapsed / PULSE_HALF) as u64 % 2
}

/// Dims a still animation in the dark half of its pulse, retaining the
/// opacity the sheet assigned to the ink.
fn pulsed(mut color: Color, elapsed: f64) -> Color {
    if pulse_phase(elapsed) != 0 {
        color.a = ((u16::from(color.a) * u16::from(PULSE_DIM) + 127) / 255) as u8;
    }
    color
}

/// The key of a progress bar's share binding.
struct FractionKey;

/// The key of the binding that arms a control's pulse.
struct PulseKey;

/// The key of the binding that reads a control's pulse flips.
struct FlipKey;

/// Applies one share to a progress bar: clamped for painting and for what
/// a screen reader hears.
fn apply_fraction(progress: &mut Progress, fraction: Option<f32>) -> Dirty {
    let share = fraction.map(|fraction| {
        if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        }
    });
    if progress.fraction == share {
        return Dirty::Clean;
    }
    progress.fraction = share;
    Dirty::Paint
}

/// Repaints a control for one counted pulse flip, whose paint reads the
/// pulse's phase off the frame's time. A bar with a known share draws no
/// pulse, so its flips repaint nothing.
fn repaint_progress(progress: &mut Progress, _: u32) -> Dirty {
    if progress.fraction.is_none() {
        Dirty::Paint
    } else {
        Dirty::Clean
    }
}

/// Repaints a spinner for one counted pulse flip, whose paint reads the
/// pulse's phase off the frame's time.
fn repaint_spinner(_: &mut Spinner, _: u32) -> Dirty {
    Dirty::Paint
}

/// The bar that shows how far a task has come, which [`progress`] builds.
///
/// The track the style paints belongs to the element; the bar itself
/// paints the fill over it.
pub struct Progress {
    /// The share of the task done, clamped to 0.0 to 1.0, or `None` while
    /// the length of the task is unknown.
    fraction: Option<f32>,
    /// Where the stripe is.
    rounds: Rounds,
    /// The pulse under reduced motion.
    pulse: Rc<Pulse>,
}

impl Widget for Progress {
    /// Paints the fill over the track the style painted: the share of the
    /// task done from the left, or a stripe that rides the clock while the
    /// share is unknown. Under reduced motion the stripe stands at the
    /// track's start and pulses, and it stands there without a pulse where a
    /// stylesheet rests it. Only the part of the stripe over the
    /// track draws, so the damage a tick costs stays the size of the
    /// track.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
        let track = cx.rect;
        let radius = cx.corner_radii();
        let accent = cx.text().color;
        let fill = match self.fraction {
            Some(share) => Some((
                Rect::new(
                    track.x0,
                    track.y0,
                    track.x0 + track.width() * share,
                    track.y1,
                ),
                accent,
            )),
            None => {
                let stripe = track.width() * STRIPE_SHARE;
                let (start, color) = match self.rounds.at(cx, STRIPE_PERIOD) {
                    None => (track.x0, accent),
                    Some(_) if cx.reduced_motion => (track.x0, pulsed(accent, cx.now)),
                    Some(traveled) => (
                        track.x0 - stripe + (track.width() + stripe) * traveled as f32,
                        accent,
                    ),
                };
                let over = start.max(track.x0)..(start + stripe).min(track.x1);
                (over.end > over.start)
                    .then(|| (Rect::new(over.start, track.y0, over.end, track.y1), color))
            }
        };
        if let Some((rect, color)) = fill {
            out.push(PaintOp::FillRect {
                rect,
                radius,
                brush: color.into(),
            });
        }
    }

    /// Reports a progress bar, whose share is its range. No share reads as
    /// busy.
    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            range: self.fraction.map(|share| ValueRange {
                value: f64::from(share),
                min: 0.0,
                max: 1.0,
            }),
            ..Semantics::new(Role::ProgressBar)
        })
    }

    /// Keeps the frames coming while the share is unknown and motion runs
    /// at full, since the stripe rides the frame's time. A known share
    /// shows no motion, and a reduced pulse repaints through its timer.
    fn animating(&self, cx: &PaintCx<'_>) -> bool {
        self.fraction.is_none() && !cx.reduced_motion && !rests(cx)
    }

    fn animation_duration_changed(&mut self, duration: Option<Duration>) {
        self.pulse.set_duration(duration);
    }
}

/// Creates a progress bar bound to `fraction`, the share of a task that
/// is done, from 0.0 to 1.0.
///
/// A share of `None` shows a task whose length the app does not know: a
/// stripe rides the track until the app learns the share and the bound
/// value writes it. A screen reader hears a progress bar whose range is
/// the share, and one with no range as busy. Under reduced motion the
/// stripe stands still and pulses. The bar takes no press and no keys,
/// because it shows and changes nothing. Give it a name with
/// [`accessible_label`](Element::accessible_label).
///
/// The stripe crosses the track in two seconds, unless a stylesheet sets
/// `animation-duration`. A time of `0s` rests it at the start of the track.
///
/// The bound value is either a share in hand or a closure that reads
/// signals, so a bar whose task moves shows the move.
///
/// The `progress` bar paints its fill in `color`. Its `own-ink` class keeps
/// the accent color even at the app root. The bar has the class
/// `indeterminate` while the share is unknown and matches `:disabled`
/// when disabled.
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_widgets::{column, progress};
///
/// let done = RwSignal::new(Some(0.25_f32));
/// let bars = column().child(progress(move || done.get())).child(progress(1.0));
/// ```
#[track_caller]
pub fn progress(fraction: impl Into<Value<Option<f32>>>) -> Element<Progress> {
    let fraction = fraction.into();
    let pulse = Pulse::new();
    let arm = Rc::clone(&pulse);
    let read = Rc::clone(&pulse);
    let observed = fraction.clone();
    let unknown = move || match &observed {
        Value::Static(share) => share.is_none(),
        Value::Dynamic(get) => get().is_none(),
    };
    let bar = Progress {
        fraction: None,
        rounds: Rounds::default(),
        pulse,
    };
    Element::new(bar)
        .style_name("progress")
        .class("own-ink")
        .default_stylesheet(crate::default_stylesheet())
        .class_if("indeterminate", unknown.clone())
        .bind(FractionKey, fraction, apply_fraction)
        // A known share pulses nothing, and with motion at full the
        // window paces the control, so the pulse arms only while the
        // share is unknown under reduced motion, and retires otherwise.
        .bind(PulseKey, move || arm.follow(unknown()), |_, _| Dirty::Clean)
        .bind(FlipKey, move || read.flips.get(), repaint_progress)
}

/// The spinner that shows a task is running, which [`spinner`] builds.
pub struct Spinner {
    /// The diameter the ambient text gives the spinner, in logical pixels.
    size: f32,
    /// Where the arc is.
    rounds: Rounds,
    /// The pulse under reduced motion.
    pulse: Rc<Pulse>,
}

impl Widget for Spinner {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        let size = (text.size * text.line_height).round().max(MIN_SPINNER);
        if self.size == size {
            return Dirty::Paint;
        }
        self.size = size;
        Dirty::Layout
    }

    /// Measures the diameter a line of the ambient text takes.
    fn measure(&mut self, _input: MeasureInput) -> Option<Size> {
        Some(Size {
            width: self.size,
            height: self.size,
        })
    }

    /// Paints the arc: three quarters of a circle that turns once a
    /// second, or in the time a stylesheet sets. Under reduced motion the arc
    /// stands at its start and pulses, and it stands there without a pulse
    /// where a stylesheet rests it. It fits the content box where the style sets
    /// a width, a height or a minimum of either above zero, and has the size of
    /// the text around it otherwise. A line wider than half of it would leave
    /// the circle, so it stops there.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let box_ = cx.content;
        let layout = &cx.style.layout;
        let unset = [layout.width, layout.height] == [Length::Auto; 2]
            && [layout.min_width, layout.min_height]
                .iter()
                .all(|least| matches!(least, Length::Auto | Length::Px(0.0)));
        let size = if unset {
            self.size
        } else {
            box_.width().min(box_.height())
        };
        if !size.is_finite() || size <= 0.0 {
            return;
        }
        let center = Point {
            x: (box_.x0 + box_.x1) / 2.0,
            y: (box_.y0 + box_.y1) / 2.0,
        };
        let mut color = cx.text().color;
        let start = match self.rounds.at(cx, TURN_PERIOD) {
            None => 0.0,
            Some(_) if cx.reduced_motion => {
                color = pulsed(color, cx.now);
                0.0
            }
            Some(turned) => (turned * std::f64::consts::TAU) as f32,
        };
        let mut stroke = cx.style.paint.styled_stroke(
            Stroke::new((size / ARC_OF_SIZE).max(1.0), color)
                .with_join(LineJoin::Round)
                .with_cap(LineCap::Round),
        );
        if !stroke.draws() {
            return;
        }
        stroke.width = stroke.width.min(size / 2.0);
        let radius = (size - stroke.width) / 2.0;
        let arc = Path::new().arc(
            center,
            Point {
                x: radius,
                y: radius,
            },
            start,
            ARC_SWEEP,
        );
        out.push(PaintOp::Path(Arc::new(PathPaint::stroked(arc, stroke))));
    }

    /// Reports a progress bar with no range, which a screen reader reads
    /// as busy.
    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics::new(Role::ProgressBar))
    }

    /// Keeps the frames coming while motion runs at full, since the arc
    /// turns with the frame's time. A reduced pulse repaints through its
    /// timer.
    fn animating(&self, cx: &PaintCx<'_>) -> bool {
        !cx.reduced_motion && !rests(cx)
    }

    fn animation_duration_changed(&mut self, duration: Option<Duration>) {
        self.pulse.set_duration(duration);
    }
}

/// Creates a spinner that shows a task of unknown length is running.
///
/// The spinner measures a line of the text around it, so it sits in a row
/// or beside a label without extra sizing. It turns once a second, and
/// under reduced motion it stands still and pulses. A screen reader hears
/// a progress bar with no range, which reads as busy. Give it a name with
/// [`accessible_label`](Element::accessible_label).
///
/// The `spinner` paints its arc in `color`. Its `own-ink` class keeps the
/// accent color even at the app root. The arc has round ends and an eighth of
/// its size as its width, unless a stylesheet sets `stroke-linecap` or
/// `stroke-width`. A `width` and a `height` resize it, and so do a `min-width`
/// and a `min-height`, which a desktop theme can set. An `animation-duration`
/// sets the time of a turn, and `0s` rests the arc.
///
/// ```
/// use smudge_widgets::{button, row, spinner};
///
/// let saving = row().child(spinner()).child(button("Saving"));
/// ```
#[track_caller]
pub fn spinner() -> Element<Spinner> {
    let pulse = Pulse::new();
    let arm = Rc::clone(&pulse);
    let read = Rc::clone(&pulse);
    let arc = Spinner {
        size: 0.0,
        rounds: Rounds::default(),
        pulse,
    };
    Element::new(arc)
        .style_name("spinner")
        .class("own-ink")
        .default_stylesheet(crate::default_stylesheet())
        // With motion at full the window paces the arc, so the pulse runs
        // only while motion is reduced.
        .bind(PulseKey, move || arm.follow(true), |_, _| Dirty::Clean)
        .bind(FlipKey, move || read.flips.get(), repaint_spinner)
}
