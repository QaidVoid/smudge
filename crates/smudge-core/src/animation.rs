//! Springs that move a value toward a target and can be given a new target
//! at any moment.
//!
//! A spring is a damped harmonic oscillator: the value accelerates toward
//! its target in proportion to how far away it is, and slows in proportion
//! to its speed. [`SpringState`] evaluates it in closed form from the
//! moment it last changed target, so a step costs the same however long the
//! spring has run, and allocates nothing. A new target keeps the value and
//! its velocity where they are, so the motion bends toward the new target
//! instead of jumping.
//!
//! ```
//! use smudge_core::animation::{Spring, SpringState};
//! use std::time::Duration;
//! use web_time::Instant;
//!
//! let start = Instant::now();
//! let mut state = SpringState::new(Spring::SMOOTH, 0.0, start);
//! state.step(1.0, start);
//! let (value, _, settled) = state.step(1.0, start + Duration::from_millis(100));
//! assert!(value > 0.0 && value < 1.0 && !settled);
//! let (value, velocity, settled) = state.step(1.0, start + Duration::from_secs(5));
//! assert!(settled && value == 1.0 && velocity == 0.0);
//! ```

use std::rc::Rc;
use web_time::Instant;

use crate::filter::Filter;
use crate::geometry::{Color, Corners};
use crate::style::{Edges, Moved, Style, WritingDirection};
use crate::stylesheet::Ink;
use crate::theme::{ColorValue, RadiusValue, Theme};
use crate::transform::Transform;
use crate::tree::WidgetId;

/// How close to its target, and how slow, a value must be to count as
/// arrived.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tolerance {
    /// How far from its target the value may be.
    distance: f64,
    /// How fast the value may still move, per second.
    speed: f64,
}

/// The tolerance of a value in its own units, such as a radius in pixels.
const VALUE: Tolerance = Tolerance {
    distance: 1e-3,
    speed: 1e-2,
};

/// The tolerance of a linear color channel, tight enough that no 8-bit
/// channel jumps when the color arrives, near black included. The parts of a
/// transform have it too, because a wide node makes a small step of its scale
/// large.
const COLOR: Tolerance = Tolerance {
    distance: 1e-4,
    speed: 1e-3,
};

/// How close to 1 a damping ratio counts as critical, where the formulas
/// for the other two regimes divide by a number near zero.
const CRITICAL_BAND: f64 = 1e-4;

/// The physical parameters of a spring.
///
/// A higher `stiffness` pulls harder toward the target, a higher `damping`
/// slows the motion more, and a higher `mass` makes both act more slowly.
/// Their ratio decides the character of the motion: with little damping the
/// value overshoots and swings back, and with much it creeps in without
/// overshooting. A spring whose parameters are not all finite and positive
/// moves nothing: its value jumps to the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// How hard the spring pulls toward its target, per unit of distance.
    pub stiffness: f32,
    /// How much the spring resists motion, per unit of speed.
    pub damping: f32,
    /// How heavy the moving value is.
    pub mass: f32,
}

impl Spring {
    /// A quick spring that gets 95 percent of the way in about a fifth of a
    /// second, with a slight overshoot, for state changes such as a hover.
    pub const SNAPPY: Spring = Spring {
        stiffness: 400.0,
        damping: 30.0,
        mass: 1.0,
    };

    /// A critically damped spring that gets 95 percent of the way in about
    /// a third of a second, without overshooting.
    pub const SMOOTH: Spring = Spring {
        stiffness: 169.0,
        damping: 26.0,
        mass: 1.0,
    };

    /// A lightly damped spring that overshoots by about two fifths of the
    /// distance and swings back a few times.
    pub const BOUNCY: Spring = Spring {
        stiffness: 300.0,
        damping: 10.0,
        mass: 1.0,
    };

    /// Whether every parameter is finite and positive, so the spring moves.
    fn moves(&self) -> bool {
        [self.stiffness, self.damping, self.mass]
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
    }

    /// The four coefficients that carry a displacement and a velocity from
    /// one moment to `elapsed` seconds later: the displacement becomes
    /// `a * x + b * v` and the velocity `c * x + d * v`.
    fn response(&self, elapsed: f64) -> [f64; 4] {
        let stiffness = f64::from(self.stiffness);
        let damping = f64::from(self.damping);
        let mass = f64::from(self.mass);
        let natural = (stiffness / mass).sqrt();
        let ratio = damping / (2.0 * (stiffness * mass).sqrt());
        let t = elapsed;
        if (ratio - 1.0).abs() < CRITICAL_BAND {
            let decay = (-natural * t).exp();
            [
                decay * (1.0 + natural * t),
                decay * t,
                -decay * natural * natural * t,
                decay * (1.0 - natural * t),
            ]
        } else if ratio < 1.0 {
            let damped = natural * (1.0 - ratio * ratio).sqrt();
            let decay = (-ratio * natural * t).exp();
            let (sin, cos) = (damped * t).sin_cos();
            let lean = ratio * natural / damped;
            [
                decay * (cos + lean * sin),
                decay * sin / damped,
                -decay * natural * natural / damped * sin,
                decay * (cos - lean * sin),
            ]
        } else {
            let root = (ratio * ratio - 1.0).sqrt();
            // The slow rate is computed from the sum, which keeps its
            // precision where the difference of two close numbers would not.
            let slow = -natural / (ratio + root);
            let fast = -natural * (ratio + root);
            let (slow_decay, fast_decay) = ((slow * t).exp(), (fast * t).exp());
            let spread = slow - fast;
            [
                (slow * fast_decay - fast * slow_decay) / spread,
                (slow_decay - fast_decay) / spread,
                slow * fast * (fast_decay - slow_decay) / spread,
                (slow * slow_decay - fast * fast_decay) / spread,
            ]
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipSource {
    External,
    HoverFeedback,
    HoverResting,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ClipCorners(u8);

impl ClipCorners {
    pub(crate) const BORDER: Self = Self(1 << 4);
    pub(crate) const OVERFLOW: Self = Self(1 << 5);

    pub(crate) fn radii_only(self) -> Self {
        self.without(Self::BORDER.union(Self::OVERFLOW))
    }

    pub(crate) fn changes_border(self) -> bool {
        self.0 & Self::BORDER.0 != 0
    }

    pub(crate) fn changes_overflow(self) -> bool {
        self.0 & Self::OVERFLOW.0 != 0
    }

    fn from_flags(flags: [bool; 4]) -> Self {
        let [tl, tr, br, bl] = flags.map(u8::from);
        Self(tl | (tr << 1) | (br << 2) | (bl << 3))
    }

    pub(crate) fn between(old: Corners, new: Corners) -> Self {
        Self::from_flags([
            old.top_left != new.top_left,
            old.top_right != new.top_right,
            old.bottom_right != new.bottom_right,
            old.bottom_left != new.bottom_left,
        ])
    }

    pub(crate) fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) fn intersect(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub(crate) fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) fn select(self, old: Corners, new: Corners) -> Corners {
        let pick = |index: u32, old, new| if self.0 & (1 << index) != 0 { old } else { new };
        Corners {
            top_left: pick(0, old.top_left, new.top_left),
            top_right: pick(1, old.top_right, new.top_right),
            bottom_right: pick(2, old.bottom_right, new.bottom_right),
            bottom_left: pick(3, old.bottom_left, new.bottom_left),
        }
    }
}

/// The motion of `N` values that move together under one spring, such as
/// the channels of a color.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Motion<const N: usize> {
    /// The spring that moves the values.
    spring: Spring,
    /// When the values last changed target.
    origin: Instant,
    /// How far each value was from its target at `origin`.
    distance: [f64; N],
    /// How fast each value was moving at `origin`, per second.
    velocity: [f64; N],
    /// Where the values are going.
    target: [f64; N],
    /// Whether the values have arrived and stopped.
    settled: bool,
    /// How close and how slow the values must be to arrive.
    tolerance: Tolerance,
}

impl<const N: usize> Motion<N> {
    /// Values at rest at `at`, from `now`, that arrive within `tolerance`.
    pub(crate) fn rest(
        spring: Spring,
        at: [f64; N],
        now: Instant,
        tolerance: Tolerance,
    ) -> Motion<N> {
        Motion {
            spring,
            origin: now,
            distance: [0.0; N],
            velocity: [0.0; N],
            target: at,
            settled: true,
            tolerance,
        }
    }

    /// The values and their velocities at `now`.
    fn at(&self, now: Instant) -> ([f64; N], [f64; N]) {
        if self.settled || !self.spring.moves() {
            return (self.target, [0.0; N]);
        }
        let elapsed = now.saturating_duration_since(self.origin).as_secs_f64();
        let [a, b, c, d] = self.spring.response(elapsed);
        let mut value = [0.0; N];
        let mut velocity = [0.0; N];
        for index in 0..N {
            let (x, v) = (self.distance[index], self.velocity[index]);
            value[index] = self.target[index] + a * x + b * v;
            velocity[index] = c * x + d * v;
        }
        (value, velocity)
    }

    /// Moves the values toward `target` and returns them and their
    /// velocities at `now`, and whether they have arrived.
    ///
    /// A new target or spring takes effect from `now`, with the values
    /// and velocities they have then, so the motion stays
    /// continuous. Values that arrive snap to the target and stop. With
    /// `jump` set, the values are at the target at once, as they are when
    /// the new target or the old one is not finite, which no motion
    /// reaches.
    pub(crate) fn step(
        &mut self,
        target: [f64; N],
        now: Instant,
        jump: bool,
        spring: Spring,
    ) -> ([f64; N], [f64; N], bool) {
        let unreachable = target
            .iter()
            .chain(self.target.iter())
            .any(|value| !value.is_finite());
        if jump || unreachable || !spring.moves() {
            *self = Motion::rest(spring, target, now, self.tolerance);
            return (target, [0.0; N], true);
        }
        if target != self.target || spring != self.spring {
            let (value, velocity) = self.at(now);
            self.spring = spring;
            self.origin = now;
            self.target = target;
            self.velocity = velocity;
            for index in 0..N {
                self.distance[index] = value[index] - target[index];
            }
            self.settled = false;
        }
        let (value, velocity) = self.at(now);
        let arrived = (0..N).all(|index| {
            (value[index] - target[index]).abs() < self.tolerance.distance
                && velocity[index].abs() < self.tolerance.speed
        });
        if arrived && !self.settled {
            *self = Motion::rest(self.spring, target, now, self.tolerance);
        }
        if self.settled {
            return (target, [0.0; N], true);
        }
        (value, velocity, false)
    }
}

/// One value moving toward a target under a spring.
///
/// The state starts at rest. Each [`step`](SpringState::step) names the
/// target and the time, and answers the value, its velocity and whether it
/// has arrived. Time is read from the caller, so an app steps its springs
/// with its own clock, which a test can drive.
#[derive(Clone, Copy, Debug)]
pub struct SpringState {
    /// The motion of the one value.
    motion: Motion<1>,
}

impl SpringState {
    /// A value at rest at `value`, moved by `spring` from `now` on.
    pub fn new(spring: Spring, value: f32, now: Instant) -> SpringState {
        SpringState {
            motion: Motion::rest(spring, [f64::from(value)], now, VALUE),
        }
    }

    /// Moves the value toward `target` and returns its value and velocity
    /// at `now`, and whether it has arrived.
    ///
    /// A target that differs from the last step's takes effect at `now`,
    /// from the value and the velocity the value has then. Once the value
    /// is close enough to the target and slow enough, it snaps to the
    /// target, its velocity becomes zero, and the step reports it arrived.
    /// A spring whose parameters are not finite and positive arrives at
    /// once.
    pub fn step(&mut self, target: f32, now: Instant) -> (f32, f32, bool) {
        let ([value], [velocity], settled) =
            self.motion
                .step([f64::from(target)], now, false, self.motion.spring);
        (narrow(value), narrow(velocity), settled)
    }
}

/// `value` as an `f32`, held at the largest finite magnitude, since a stiff
/// and light spring can move faster than an `f32` counts.
fn narrow(value: f64) -> f32 {
    (value as f32).clamp(-f32::MAX, f32::MAX)
}

/// Which inputs feed the paint springs independently of the live ink.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TextPaint {
    pub(crate) text: Ink,
    pub(crate) background: Ink,
    pub(crate) border: Ink,
}

/// The paint props of one node that move under a spring when their
/// resolved values change, its opacity among them, and the style the node
/// paints with meanwhile.
///
/// A node whose element called
/// [`Element::transition`](crate::element::Element::transition) or has a
/// variant that sets a spring owns one. While no spring applies the track
/// remembers the last paint, including its theme and group opacity.
/// Each paint resolves the node's props against the theme, so tokens and a
/// theme switch move too, and the props it hands the widget hold the
/// values the springs have reached.
#[derive(Debug)]
pub(crate) struct Transition {
    pub(crate) text_paint: Option<Rc<TextPaint>>,
    painted: Option<Rc<TextPaint>>,
    /// A clipped host can advance text for a visible overlay without
    /// advancing any of its own visible-paint tracks.
    sampled_text: Option<Rc<TextPaint>>,
    /// The spring every prop moves under.
    spring: Spring,
    /// The fill behind the node.
    background: ColorTrack,
    /// The color of the node's border.
    border: ColorTrack,
    /// The colors of the border's sides, while one has a color of its own or
    /// still moves away from it.
    sides: Option<Box<[ColorTrack; 4]>>,
    /// The color the node's text paints with.
    text: ColorTrack,
    /// The radii of the node's four corners, once the node has painted.
    radius: Option<Motion<4>>,
    radius_hover_feedback: ClipCorners,
    radius_hover_resting: ClipCorners,
    /// The opacity of the node's subtree, once the node has painted.
    opacity: Option<Motion<1>>,
    /// The parts of the node's transform, once it had one, with one left over.
    turn: Option<Box<[Motion<4>; 2]>>,
    /// The parts of the node's filter, once it had one, with three left over.
    filter: Option<Filtering>,
    /// The same for what filters the picture behind the node.
    behind: Option<Filtering>,
    /// The style the node paints with, its resolved style with the moving
    /// props in place.
    animated: Style,
}

fn radius_target(
    style: &Style,
    theme: &Theme,
    direction: WritingDirection,
    required: bool,
) -> [f64; 4] {
    let corners = style.paint.corner_radius.physical(direction);
    [
        corners.top_left,
        corners.top_right,
        corners.bottom_right,
        corners.bottom_left,
    ]
    .map(|radius| {
        f64::from(match radius {
            RadiusValue::Literal(radius) => radius,
            RadiusValue::Token(token) => theme.lookup_radius(token, required),
        })
    })
}

pub(crate) fn provisional_corners(
    style: &Style,
    theme: &Theme,
    direction: WritingDirection,
) -> Corners {
    let [top_left, top_right, bottom_right, bottom_left] =
        radius_target(style, theme, direction, false).map(|radius| radius as f32);
    Corners {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    }
}

impl Transition {
    /// A transition under `spring` for a node that has not painted yet.
    pub(crate) fn new(spring: Spring) -> Transition {
        Transition {
            text_paint: None,
            painted: None,
            sampled_text: None,
            spring,
            background: ColorTrack::default(),
            border: ColorTrack::default(),
            sides: None,
            text: ColorTrack {
                switches_unset: true,
                ..ColorTrack::default()
            },
            radius: None,
            radius_hover_feedback: ClipCorners::default(),
            radius_hover_resting: ClipCorners::default(),
            opacity: None,
            turn: None,
            filter: None,
            behind: None,
            animated: Style::default(),
        }
    }

    /// Moves every prop toward its value in `resolved` against `theme`, at
    /// `now`, and answers whether any of them is still moving. With `jump`
    /// set, every prop is at its value at once.
    ///
    /// A node's first paint shows its values without motion.
    #[cfg(test)]
    pub(crate) fn update(
        &mut self,
        resolved: &Style,
        theme: &Theme,
        now: Instant,
        jump: bool,
    ) -> bool {
        let mut resolved = resolved.clone();
        resolved.paint.transition = Some(self.spring);
        self.update_direction(
            &resolved,
            theme,
            now,
            jump,
            crate::style::WritingDirection::LeftToRight,
            [false; 3],
        )
        .0
    }

    /// The active text source, which can differ from the last sampled one.
    pub(crate) fn text_ink(&self) -> &Ink {
        self.text_paint
            .as_ref()
            .map_or(&Ink::Independent, |paint| &paint.text)
    }

    /// A new direct text source, checked during resolution as well as paint.
    pub(crate) fn joining_text(&self, ink: &Ink) -> Option<WidgetId> {
        self.text.joining(
            ink,
            self.sampled_text
                .as_ref()
                .map_or(&Ink::Independent, |paint| &paint.text),
        )
    }

    /// Owners to consult only when switching a held paint to direct ink.
    pub(crate) fn joining_inks(&self) -> [Option<WidgetId>; 3] {
        let Some(current) = self.text_paint.as_deref() else {
            return [None; 3];
        };
        let independent = TextPaint::default();
        let previous = self.painted.as_deref().unwrap_or(&independent);
        [
            self.background
                .joining(&current.background, &previous.background),
            self.border.joining(&current.border, &previous.border),
            self.joining_text(&current.text),
        ]
    }

    /// Advances the springs, returning (anything still moving, radius settled).
    pub(crate) fn update_direction(
        &mut self,
        resolved: &Style,
        theme: &Theme,
        now: Instant,
        jump: bool,
        direction: crate::style::WritingDirection,
        [join_background, join_border, join_text]: [bool; 3],
    ) -> (bool, bool) {
        let paint = &resolved.paint;
        let active = paint.transition.is_some();
        let spring = paint.transition.unwrap_or(self.spring);
        self.spring = spring;
        let under = |moved| {
            let own = paint.transition_of(moved);
            (own.unwrap_or(spring), jump || own.is_none())
        };
        let target = |value: Option<ColorValue>| {
            value.map(|value| match value {
                ColorValue::Literal(color) => color,
                ColorValue::Token(token) => theme.lookup_color(token, active),
            })
        };
        let independent = TextPaint::default();
        let current = self.text_paint.as_deref().unwrap_or(&independent);
        let previous = self.painted.as_deref().unwrap_or(&independent);
        let (background_spring, background_jumps) = under(Moved::Background);
        let (border_spring, border_jumps) = under(Moved::Border);
        let (background, moving_background) = self.background.linked(
            target(paint.background),
            background_spring,
            now,
            background_jumps || join_background,
            &current.background,
            &previous.background,
        );
        let (border, moving_border) = self.border.linked(
            target(paint.border_color),
            border_spring,
            now,
            border_jumps || join_border,
            &current.border,
            &previous.border,
        );
        self.painted.clone_from(&self.text_paint);
        let (radius_spring, radius_jumps) = under(Moved::Radius);
        let (corners, radius_settled) = Self::sample_radius(
            &mut self.radius,
            radius_target(resolved, theme, direction, active),
            now,
            radius_jumps,
            radius_spring,
        );
        let (turn_spring, turn_jumps) = under(Moved::Transform);
        let moving_turn = self.update_turn(paint.transform(), now, turn_jumps, turn_spring);
        let is_new = self.opacity.is_none();
        let mut moving_filter = false;
        for (motion, target, moved) in [
            (&mut self.filter, paint.filter(), Moved::Filter),
            (&mut self.behind, paint.backdrop_filter(), Moved::Backdrop),
        ] {
            let (spring, jumps) = under(moved);
            moving_filter |= move_filter(motion, target, is_new, now, jumps, spring);
        }
        let (opacity_spring, opacity_jumps) = under(Moved::Opacity);
        let opacity_target = [f64::from(crate::style::shown_opacity(paint.opacity))];
        let opacity = self
            .opacity
            .get_or_insert_with(|| Motion::rest(opacity_spring, opacity_target, now, VALUE));
        let ([shown_opacity], _, opacity_settled) =
            opacity.step(opacity_target, now, opacity_jumps, opacity_spring);

        if active {
            self.animated.clone_from(resolved);
        }
        let whole = target(paint.border_color);
        let sides = paint.border_side_colors().map(|sides| {
            [sides.top, sides.right, sides.bottom, sides.left]
                .map(|own| target(own.or(paint.border_color)))
        });
        let moving_sides = self.update_sides(
            sides,
            whole,
            border,
            now,
            border_jumps || is_new,
            border_spring,
        );
        let moving_text = self.update_text(resolved, theme, now, jump || join_text);
        let animated = &mut self.animated.paint;
        animated.background = background.map(ColorValue::Literal);
        animated.border_color = border.map(ColorValue::Literal);
        animated.corner_radius = corners.into();
        animated.opacity = shown_opacity as f32;
        (
            moving_background
                || moving_border
                || moving_sides
                || moving_text
                || moving_turn
                || moving_filter
                || !radius_settled
                || !opacity_settled,
            radius_settled,
        )
    }

    /// Moves the colors of the border's sides to `goals` and returns whether one
    /// of them still moves. Without goals the sides go back to `whole`, the color
    /// of the border. The first goals start at `shown`, which the border has now.
    fn update_sides(
        &mut self,
        goals: Option<[Option<Color>; 4]>,
        whole: Option<Color>,
        shown: Option<Color>,
        now: Instant,
        jump: bool,
        spring: Spring,
    ) -> bool {
        if self.sides.is_none() && goals.is_none() {
            return false;
        }
        let tracks = self.sides.get_or_insert_with(|| {
            let mut track = ColorTrack::default();
            track.update(shown, spring, now, true);
            Box::new([track; 4])
        });
        let moved = std::array::from_fn(|side| {
            let goal = goals.map_or(whole, |goals| goals[side]);
            tracks[side].update(goal, spring, now, jump)
        });
        let moving = moved.iter().any(|(_, moving)| *moving);
        let [top, right, bottom, left] =
            moved.map(|(color, _): (Option<Color>, bool)| color.map(ColorValue::Literal));
        if goals.is_none() && !moving {
            self.sides = None;
        } else {
            self.animated.paint.set_border_side_colors(Some(Edges {
                top,
                right,
                bottom,
                left,
            }));
        }
        moving
    }

    /// Moves the parts of the transform, each by its own, and returns whether
    /// one of them still moves. A node that never had a transform has no motion.
    fn update_turn(
        &mut self,
        target: Option<Transform>,
        now: Instant,
        jump: bool,
        spring: Spring,
    ) -> bool {
        if target.is_none() && self.turn.is_none() {
            return false;
        }
        let halves = |of: Transform| {
            let [x, y, degrees, across, down, wide, high] = of.parts.map(f64::from);
            [[x, y, degrees, across], [down, wide, high, 0.0]]
        };
        let goal = halves(target.unwrap_or_default());
        let start = match self.opacity {
            Some(_) => halves(Transform::new()),
            None => goal,
        };
        let turn = self
            .turn
            .get_or_insert_with(|| Box::new(start.map(|at| Motion::rest(spring, at, now, COLOR))));
        let mut moves = false;
        for (half, goal) in turn.iter_mut().zip(goal) {
            moves |= !half.step(goal, now, jump, spring).2;
        }
        moves
    }

    /// Returns the filter that the last update left the node at.
    pub(crate) fn filtered(&self, now: Instant) -> Option<Filter> {
        Some(filter_at(self.filter.as_ref()?, now))
    }

    /// Returns the same for the filter of what is behind the node.
    pub(crate) fn filtered_behind(&self, now: Instant) -> Option<Filter> {
        Some(filter_at(self.behind.as_ref()?, now))
    }

    /// Returns the transform that the last update left the node at.
    pub(crate) fn turned(&self, now: Instant) -> Option<Transform> {
        let halves = self.turn.as_deref()?.each_ref();
        let [[x, y, degrees, across], [down, wide, high, _]] =
            halves.map(|half| half.at(now).0.map(|part| part as f32));
        Some(Transform {
            parts: [x, y, degrees, across, down, wide, high],
        })
    }

    fn sample_radius(
        radius: &mut Option<Motion<4>>,
        target: [f64; 4],
        now: Instant,
        jump: bool,
        spring: Spring,
    ) -> (Corners, bool) {
        let ([tl, tr, br, bl], _, settled) = radius
            .get_or_insert_with(|| Motion::rest(spring, target, now, VALUE))
            .step(target, now, jump, spring);
        let corner = |radius: f64| radius.max(0.0) as f32;
        (
            Corners {
                top_left: corner(tl),
                top_right: corner(tr),
                bottom_right: corner(br),
                bottom_left: corner(bl),
            },
            settled,
        )
    }

    pub(crate) fn mark_radius_source(&mut self, changed: ClipCorners, source: ClipSource) {
        self.radius_hover_feedback = if source == ClipSource::External {
            self.radius_hover_feedback.without(changed)
        } else {
            self.radius_hover_feedback.union(changed)
        };
        self.radius_hover_resting = if source == ClipSource::HoverResting {
            self.radius_hover_resting.union(changed)
        } else {
            self.radius_hover_resting.without(changed)
        };
    }

    pub(crate) fn resting_radius_motion(&self) -> ClipCorners {
        self.radius_motion().intersect(self.radius_hover_resting)
    }

    pub(crate) fn radius_motion(&self) -> ClipCorners {
        let Some(radius) = self.radius.filter(|radius| !radius.settled) else {
            return ClipCorners::default();
        };
        ClipCorners::from_flags(std::array::from_fn(|i| {
            radius.distance[i] != 0.0 || radius.velocity[i] != 0.0
        }))
    }

    pub(crate) fn external_radius_motion(&self) -> ClipCorners {
        self.radius_motion().without(self.radius_hover_feedback)
    }

    /// Samples the next painted radius and its settlement without advancing the spring.
    pub(crate) fn projected_radius(
        &self,
        style: &Style,
        theme: &Theme,
        direction: WritingDirection,
        now: Instant,
    ) -> (Corners, bool) {
        let mut radius = self.radius;
        let spring = style.paint.transition_of(Moved::Radius);
        Self::sample_radius(
            &mut radius,
            radius_target(style, theme, direction, false),
            now,
            spring.is_none(),
            spring.unwrap_or(self.spring),
        )
    }

    /// Advances only the ink inherited by text readers. A clipped host
    /// must not resolve unrelated paint tokens just to drive an overlay.
    pub(crate) fn update_text(
        &mut self,
        resolved: &Style,
        theme: &Theme,
        now: Instant,
        jump: bool,
    ) -> bool {
        let mut missing = false;
        let goal = resolved.text.color.map(|color| {
            let value = color.provisional(theme);
            missing = color.unresolved(value, theme);
            value
        });
        let current = self
            .text_paint
            .as_ref()
            .map_or(&Ink::Independent, |paint| &paint.text);
        let previous = self
            .sampled_text
            .as_ref()
            .map_or(&Ink::Independent, |paint| &paint.text);
        let spring = resolved.paint.transition_of(Moved::Text);
        let (text, moving) = self.text.linked(
            goal,
            spring.unwrap_or(self.spring),
            now,
            jump || spring.is_none(),
            current,
            previous,
        );
        self.sampled_text.clone_from(&self.text_paint);
        self.animated.text.color = if missing {
            resolved.text.color
        } else {
            text.map(ColorValue::Literal)
        };
        moving
    }

    /// Samples the color and whether its own spring is moving, without
    /// advancing the retained motion before paint.
    pub(crate) fn sample_text_color(
        &self,
        target: Color,
        now: Instant,
        jump: bool,
        spring: Spring,
        ink: &Ink,
    ) -> (Color, bool) {
        let mut text = self.text;
        let previous = self
            .sampled_text
            .as_ref()
            .map_or(&Ink::Independent, |paint| &paint.text);
        let (sample, moving) = text.linked(Some(target), spring, now, jump, ink, previous);
        (sample.unwrap_or(target), moving)
    }

    /// The style the node paints with, as the last update left it.
    pub(crate) fn animated(&self) -> &Style {
        &self.animated
    }
}

/// How a node fades in when it mounts and out when it is removed, and how
/// far along it is.
///
/// A node whose element called [`Element::enter`](crate::element::Element::enter)
/// or [`Element::exit`](crate::element::Element::exit), or that a stylesheet
/// fades, owns one. Its factor, from 0.0 to 1.0, multiplies the opacity the
/// node's subtree draws at.
#[derive(Debug)]
pub(crate) struct Presence {
    /// The spring the node fades in under, or `None` to show it at once.
    enter: Option<Spring>,
    /// The spring the element fades the node out under, or `None` when it asks
    /// for no exit.
    exit: Option<Spring>,
    /// The spring of the fade out of a parent that removed the node, while it
    /// runs.
    exiting: Option<Spring>,
    /// The factor of the first paint.
    start: f32,
    /// How much of the way in the node is, from 0.0 to 1.0 and past it while the
    /// spring swings.
    way: f32,
    /// The motion of the factor, once the node has painted.
    factor: Option<Motion<1>>,
}

impl Presence {
    /// The presence of a node that has not painted yet.
    pub(crate) fn new(enter: Option<Spring>, exit: Option<Spring>) -> Presence {
        let start = if enter.is_some() { 0.0 } else { 1.0 };
        Presence {
            enter,
            exit,
            exiting: None,
            start,
            way: start,
            factor: None,
        }
    }

    /// The spring the element fades the node out under when it is removed.
    pub(crate) fn exit(&self) -> Option<Spring> {
        self.exit
    }

    /// Makes a node that fades in begin at `factor` instead of at nothing.
    pub(crate) fn begin_at(&mut self, factor: f32) {
        if self.enter.is_some() {
            self.start = factor;
            self.way = factor;
        }
    }

    /// How much of the way in the node was at the last update, from 0.0 to 1.0
    /// and past it while the spring swings.
    pub(crate) fn way(&self) -> f32 {
        self.way
    }

    /// The factor at `now`, without moving it.
    pub(crate) fn at(&self, now: Instant) -> f32 {
        let factor = self.factor.map(|motion| motion.at(now).0[0]);
        factor.map_or(self.start, |factor| factor.clamp(0.0, 1.0) as f32)
    }

    /// Whether the node is fading out.
    pub(crate) fn exiting(&self) -> bool {
        self.exiting.is_some()
    }

    /// Starts the node fading out under a spring, or fading in again, from
    /// where it is.
    pub(crate) fn set_exiting(&mut self, exiting: Option<Spring>) {
        self.exiting = exiting;
    }

    /// Moves the factor toward 0.0 while the node exits and 1.0 otherwise,
    /// and returns it at `now` with whether it is still moving. With `jump`
    /// set, the factor is at its target at once.
    ///
    /// The first update starts at 0.0 when the node fades in, unless
    /// [`Presence::begin_at`] names another start, and at 1.0 otherwise. A
    /// fade out ends the first time it reaches 0.0, because a spring that
    /// swings back would show the node again.
    pub(crate) fn update(&mut self, now: Instant, jump: bool) -> (f32, bool) {
        let spring = self.exiting.or(self.enter).or(self.exit);
        let spring = spring.unwrap_or(Spring::SMOOTH);
        let target = if self.exiting() { 0.0 } else { 1.0 };
        let start = f64::from(self.start);
        let motion = self
            .factor
            .get_or_insert_with(|| Motion::rest(spring, [start], now, VALUE));
        let ([factor], _, settled) = motion.step([target], now, jump, spring);
        if self.exiting.is_some() && factor <= 0.0 {
            *motion = Motion::rest(spring, [0.0], now, VALUE);
            self.way = 0.0;
            return (0.0, false);
        }
        self.way = factor as f32;
        (factor.clamp(0.0, 1.0) as f32, !settled)
    }
}

/// One color prop under a spring, in linear sRGB with premultiplied alpha,
/// so a fade never passes through a darker or a lighter color than its two
/// ends.
#[derive(Clone, Copy, Debug, Default)]
struct ColorTrack {
    /// Whether the node has painted, so a color that appears later fades in
    /// rather than the first paint fading up from nothing.
    seen: bool,
    /// Whether a change between a color and none switches at once instead
    /// of fading. Unset text follows the parent's computed color, including
    /// a running spring, without applying another transition here.
    switches_unset: bool,
    /// The last sample of a present color. Text needs its straight RGB
    /// when a spring leaves an exactly transparent color.
    held: Option<Color>,
    /// During entry, a moving tint changes the goal but not the origin.
    /// A reversal can start with residual color and velocity from the exit.
    entering: bool,
    /// The motion of the four channels, once the prop has held a color.
    motion: Option<Motion<4>>,
}

impl ColorTrack {
    /// A missing paint and a transparent target both lead into a fade.
    /// The spring keeps any color and velocity left by an unfinished exit.
    fn clear_target(&self) -> bool {
        self.motion
            .as_ref()
            .is_none_or(|motion| motion.target[3] == 0.0)
    }

    fn joining(&self, ink: &Ink, previous: &Ink) -> Option<WidgetId> {
        if let Ink::Current(owner) = ink
            && ink != previous
            && !self.clear_target()
        {
            Some(*owner)
        } else {
            None
        }
    }

    /// The same expression with a new ink sample moves the origin of
    /// the independent spring, not its displacement, velocity or clock.
    /// Changing an authored input retargets it in the usual way.
    fn linked(
        &mut self,
        target: Option<Color>,
        spring: Spring,
        now: Instant,
        jump: bool,
        ink: &Ink,
        painted: &Ink,
    ) -> (Option<Color>, bool) {
        let following = self.held.is_some() && !matches!(ink, Ink::Independent) && ink == painted;
        if following && let (Some(motion), Some(target)) = (&mut self.motion, target) {
            let goal = premultiplied(target);
            if self.entering && motion.target != goal {
                for ((distance, old), new) in
                    motion.distance.iter_mut().zip(motion.target).zip(goal)
                {
                    *distance += old - new;
                }
            }
            motion.target = goal;
        }
        let entering = if following {
            self.entering
        } else {
            self.clear_target()
        };
        let result = self.update(target, spring, now, jump);
        self.held = target.and(result.0);
        self.entering = entering && result.1 && target.is_some();
        result
    }

    /// Moves the color toward `target` and returns the color to paint and
    /// whether it is still moving.
    ///
    /// A color that goes away fades out to nothing and paints nothing once
    /// it arrives, and one that appears fades in from nothing, unless the
    /// track switches such changes at once. A settled target keeps even
    /// the RGB channels premultiplication loses at zero alpha.
    fn update(
        &mut self,
        target: Option<Color>,
        spring: Spring,
        now: Instant,
        jump: bool,
    ) -> (Option<Color>, bool) {
        let first = !self.seen;
        self.seen = true;
        if self.switches_unset && (target.is_none() || self.held.is_none()) {
            self.motion =
                target.map(|color| Motion::rest(spring, premultiplied(color), now, COLOR));
            return (target, false);
        }
        if target.is_none() && self.motion.is_none() {
            return (None, false);
        }
        let goal = target.map_or([0.0; 4], premultiplied);
        let motion = self.motion.get_or_insert_with(|| {
            let start = if first { goal } else { [0.0; 4] };
            Motion::rest(spring, start, now, COLOR)
        });
        let (value, _, settled) = motion.step(goal, now, jump, spring);
        if settled {
            (target, false)
        } else {
            let ink = self.held.filter(|_| self.switches_unset);
            (Some(straight(value, ink)), true)
        }
    }
}

/// `color` as linear red, green and blue multiplied by its alpha, and the
/// alpha, each from 0 to 1.
fn premultiplied(color: Color) -> [f64; 4] {
    let channel = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let alpha = f64::from(color.a) / 255.0;
    [
        channel(color.r) * alpha,
        channel(color.g) * alpha,
        channel(color.b) * alpha,
        alpha,
    ]
}

/// The sRGB color with straight alpha of premultiplied linear channels,
/// each clamped to the range a color holds, since a spring can overshoot
/// it. Text can drive other colors even at zero opacity. Undo its
/// premultiplication with the signed alpha before clamping, keeping the
/// previous RGB only where the motion cannot encode any.
fn straight([r, g, b, a]: [f64; 4], ink: Option<Color>) -> Color {
    let alpha = a.clamp(0.0, 1.0);
    let divisor = if let Some(previous) = ink {
        if a == 0.0 {
            return Color { a: 0, ..previous };
        }
        a
    } else {
        alpha
    };
    let channel = |value: f64| {
        let value = if divisor != 0.0 {
            (value / divisor).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let encoded = if value <= 0.003_130_8 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    };
    Color::rgba(
        channel(r),
        channel(g),
        channel(b),
        (alpha * 255.0).round() as u8,
    )
}

/// The moving parts of a filter, with three left over.
type Filtering = Box<[Motion<4>; 4]>;

/// Moves the parts of a filter to `target` and returns whether they still move.
/// One that is there from the start, when the node `is_new`, does not move in.
fn move_filter(
    motion: &mut Option<Filtering>,
    target: Option<Filter>,
    is_new: bool,
    now: Instant,
    jump: bool,
    spring: Spring,
) -> bool {
    if target.is_none() && motion.is_none() {
        return false;
    }
    let split = |of: Filter| -> [[f64; 4]; 4] {
        std::array::from_fn(|group| {
            std::array::from_fn(|at| {
                f64::from(of.parts.get(group * 4 + at).copied().unwrap_or(0.0))
            })
        })
    };
    let goal = split(target.unwrap_or_default());
    let start = if is_new { goal } else { split(Filter::new()) };
    let motion = motion
        .get_or_insert_with(|| Box::new(start.map(|at| Motion::rest(spring, at, now, COLOR))));
    let mut moves = false;
    for (part, goal) in motion.iter_mut().zip(goal) {
        moves |= !part.step(goal, now, jump, spring).2;
    }
    moves
}

fn filter_at(motion: &Filtering, now: Instant) -> Filter {
    let groups = motion.each_ref().map(|part| part.at(now).0);
    let mut parts = groups.as_flattened().iter().map(|part| *part as f32);
    Filter {
        parts: std::array::from_fn(|_| parts.next().unwrap_or(0.0)),
    }
}

#[cfg(test)]
#[path = "animation_tests.rs"]
mod tests;
