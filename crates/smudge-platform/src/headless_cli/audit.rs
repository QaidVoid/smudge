//! What a headless run finds wrong with a window for a screen reader, a
//! keyboard, a finger or weak eyes.

use std::collections::HashMap;

use smudge_core::app::App;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::inspect::A11yWarningKind;
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::transform::Affine;
use smudge_core::tree::WidgetId;
use smudge_cpu::CpuRenderer;

/// The contrast that text needs to what is behind it.
const LEAST_CONTRAST: f32 = 4.5;

/// The sides that a target of a press needs, in logical pixels.
const LEAST_TARGET: f32 = 24.0;

/// The parts that only a pointer takes. Keys do the same on the control around
/// a part, and a screen reader is told of that one alone. A toast is spoken when
/// it opens, and a press on it only ends it early.
const POINTER_PARTS: [&str; 9] = [
    "combobox-toggle",
    "number-field",
    "number-stepper",
    "number-steppers",
    "scrollbar",
    "scrollbar-thumb",
    "split-divider",
    "table-resize-handle",
    "toast",
];

/// Something that keeps a person from using a node.
#[derive(Debug, PartialEq)]
pub(super) struct Problem {
    node: WidgetId,
    pub(super) kind: &'static str,
    role: Role,
    name: Option<String>,
    message: String,
    bounds: Rect,
}

impl Problem {
    fn new(node: &SemanticsNode, kind: &'static str, message: impl Into<String>) -> Problem {
        Problem {
            node: node.id,
            kind,
            role: node.role,
            name: node.label.clone().or_else(|| node.value.clone()),
            message: message.into(),
            bounds: node.bounds,
        }
    }

    /// Describes the problem as JSON.
    pub(super) fn describe(&self) -> String {
        let mut out = format!(
            "{{\"kind\": \"{}\", \"node\": {}, \"role\": \"{}\"",
            self.kind,
            self.node.as_u64(),
            super::role_name(self.role)
        );
        if let Some(name) = &self.name {
            out.push_str(", \"name\": ");
            super::write_text(&mut out, name);
        }
        out.push_str(", \"message\": ");
        super::write_text(&mut out, &self.message);
        out.push_str(&format!(", \"bounds\": {}}}", numbers(self.bounds)));
        out
    }
}

/// Writes the left, the top, the width and the height of `bounds` as JSON.
pub(super) fn numbers(bounds: Rect) -> String {
    let sides = [bounds.x0, bounds.y0, bounds.width(), bounds.height()];
    let sides = sides.map(|side| if side.is_finite() { side } else { 0.0 });
    format!("[{}, {}, {}, {}]", sides[0], sides[1], sides[2], sides[3])
}

/// Returns the problems of the lent window of `app`, whose last frame
/// `renderer` drew at `scale`. It presses Tab to look for traps, so it changes the app.
pub(super) fn audit(app: &mut App, renderer: &CpuRenderer, scale: f32) -> Vec<Problem> {
    let nodes = app.semantics_nodes();
    let mut problems = Vec::new();
    for warning in app.accessibility_warnings() {
        let (kind, message) = match warning.kind {
            A11yWarningKind::PressableWithoutRole if is_pointer_part(app, warning.id) => continue,
            A11yWarningKind::PressableWithoutRole => {
                ("no-role", "it can be pressed, but it has no role")
            }
            A11yWarningKind::FocusableWithoutName if holds_text(warning.id, &nodes) => continue,
            _ => ("no-name", "it takes the focus, but it has no name"),
        };
        let known = nodes.iter().find(|node| node.id == warning.id);
        problems.push(Problem {
            node: warning.id,
            kind,
            role: known.map_or(Role::Group, |node| node.role),
            name: known.and_then(|node| node.label.clone()),
            message: message.into(),
            bounds: warning.rect,
        });
    }
    problems.extend(nodes.iter().filter_map(|node| {
        let target = target(app, node, &nodes);
        if !is_small(node, target) {
            return None;
        }
        let (width, height) = (target.width(), target.height());
        let message = format!(
            "it is {width} by {height} pixels, and a target needs {LEAST_TARGET} by {LEAST_TARGET}"
        );
        Some(Problem::new(node, "small-target", message))
    }));
    problems.extend(faint(app, renderer, scale, &nodes));
    problems.extend(traps(app, &nodes));
    problems
}

fn is_pointer_part(app: &App, id: WidgetId) -> bool {
    let name = app.node_details(id).and_then(|node| node.styles.name);
    name.is_some_and(|name| POINTER_PARTS.contains(&name))
}

/// Returns whether a text lies in the control `id`, which names it.
fn holds_text(id: WidgetId, nodes: &[SemanticsNode]) -> bool {
    nodes.iter().any(|node| {
        node.parent == Some(id)
            && (node.label.is_some() || node.value.is_some() || holds_text(node.id, nodes))
    })
}

/// Returns where a press reaches `node`. The thumbs of a range slider share the
/// presses of the whole slider.
fn target(app: &App, node: &SemanticsNode, nodes: &[SemanticsNode]) -> Rect {
    let name = app.node_details(node.id).and_then(|node| node.styles.name);
    let slider = nodes
        .iter()
        .find(|slider| name == Some("slider-thumb") && Some(slider.id) == node.parent);
    slider.unwrap_or(node).bounds
}

/// Returns whether a finger can miss `node`, which takes the presses in
/// `target`. A link in a text is as high as its line.
fn is_small(node: &SemanticsNode, target: Rect) -> bool {
    let is_target = match node.role {
        Role::Link => false,
        Role::TextInput | Role::PasswordInput | Role::MultilineTextInput | Role::Slider => true,
        _ => node.pressable,
    };
    is_target
        && !node.disabled
        && !target.is_empty()
        && (target.width() < LEAST_TARGET || target.height() < LEAST_TARGET)
}

/// Returns the nodes that Tab and Shift+Tab do not leave.
fn traps(app: &mut App, nodes: &[SemanticsNode]) -> Vec<Problem> {
    let order = app.focus_info().order;
    if order.len() < 2 {
        return Vec::new();
    }
    let mut problems = Vec::new();
    for (id, _) in order {
        let Some(node) = nodes.iter().find(|node| node.id == id) else {
            continue;
        };
        let mut holds = |shift| {
            if !app.request_focus(id) {
                return false;
            }
            let before = app.focused_stop();
            for pressed in [true, false] {
                app.handle_event(InputEvent::Key(KeyEvent {
                    key: Key::Tab,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers {
                        shift,
                        ..Modifiers::default()
                    },
                    text: None,
                }));
            }
            app.apply_updates();
            app.focused() == Some(id) && app.focused_stop() == before
        };
        if holds(false) && holds(true) {
            let message = "neither Tab nor Shift+Tab leaves it";
            problems.push(Problem::new(node, "focus-trap", message));
        }
    }
    problems
}

/// A stretch of text that the window shows.
struct Shown {
    color: Color,
    /// The part of the window that it can show in.
    area: Rect,
    opacity: f32,
}

/// Returns the text that nothing painted later lies over.
fn shown_text(app: &App) -> Vec<Shown> {
    let everywhere = Rect::new(f32::MIN, f32::MIN, f32::MAX, f32::MAX);
    let (mut offsets, mut clips, mut groups) =
        (vec![Affine::IDENTITY], vec![everywhere], vec![1.0]);
    let mut shown: Vec<Shown> = Vec::new();
    for item in app.display_list().items() {
        let offset = offsets.last().copied().unwrap_or_default();
        let clip = clips.last().copied().unwrap_or(everywhere);
        match item {
            DisplayItem::PushOffset(by) | DisplayItem::PushPlace(by) => {
                offsets.push(Affine::translation(*by).then(offset));
            }
            DisplayItem::PushTransform(map) => offsets.push(map.then(offset)),
            DisplayItem::PopOffset | DisplayItem::PopPlace | DisplayItem::PopTransform => {
                offsets.pop();
            }
            DisplayItem::PushClip(rect) | DisplayItem::PushRoundedClip { rect, .. } => {
                clips.push(clip.intersect(offset.rect(*rect)));
            }
            DisplayItem::PopClip => {
                clips.pop();
            }
            DisplayItem::PushGroup(opacity) => {
                groups.push(groups.last().copied().unwrap_or(1.0) * opacity);
            }
            DisplayItem::PopGroup => {
                groups.pop();
            }
            DisplayItem::Op(op @ PaintOp::Glyphs { brush, run, .. }) if !run.glyphs.is_empty() => {
                shown.push(Shown {
                    area: offset.rect(op.bounds()).intersect(clip),
                    color: brush.stand_in(),
                    opacity: groups.last().copied().unwrap_or(1.0),
                });
            }
            DisplayItem::Op(PaintOp::FillRect { rect, brush, .. }) if brush.draws() => {
                let over = offset.rect(*rect).intersect(clip);
                shown.retain(|text| over.intersect(text.area).is_empty());
            }
            DisplayItem::Op(PaintOp::Image { rect, .. } | PaintOp::External { rect, .. }) => {
                let over = offset.rect(*rect).intersect(clip);
                shown.retain(|text| over.intersect(text.area).is_empty());
            }
            _ => {}
        }
    }
    shown.retain(|text| !text.area.is_empty());
    shown
}

/// Returns the nodes whose text is hard to tell from what is behind it, except
/// for those that are disabled.
fn faint(app: &App, renderer: &CpuRenderer, scale: f32, nodes: &[SemanticsNode]) -> Vec<Problem> {
    let mut worst: HashMap<WidgetId, (f32, &SemanticsNode)> = HashMap::new();
    for text in shown_text(app) {
        let middle = Point {
            x: (text.area.x0 + text.area.x1) / 2.0,
            y: (text.area.y0 + text.area.y1) / 2.0,
        };
        let around = nodes.iter().filter(|node| node.bounds.contains(middle));
        let smallest = around.min_by(|a, b| a.bounds.area().total_cmp(&b.bounds.area()));
        let Some(node) = smallest.filter(|node| !is_disabled(node, nodes)) else {
            continue;
        };
        let Some(behind) = background(renderer, text.area, scale, text.color) else {
            continue;
        };
        let ratio = contrast(over(text.color, text.opacity, behind), behind);
        if ratio < LEAST_CONTRAST && worst.get(&node.id).is_none_or(|(least, _)| ratio < *least) {
            worst.insert(node.id, (ratio, node));
        }
    }
    let mut worst: Vec<_> = worst.into_values().collect();
    worst.sort_by_key(|(_, node)| node.id.as_u64());
    let describe = |(ratio, node): (f32, &SemanticsNode)| {
        let ratio = (ratio * 100.0).floor() / 100.0;
        let message = format!("its text has a contrast of {ratio}:1, and it needs 4.5:1");
        Problem::new(node, "contrast", message)
    };
    worst.into_iter().map(describe).collect()
}

fn is_disabled(node: &SemanticsNode, nodes: &[SemanticsNode]) -> bool {
    let mut next = Some(node);
    while let Some(node) = next {
        if node.disabled {
            return true;
        }
        let parent = |parent| nodes.iter().find(|node| node.id == parent);
        next = node.parent.and_then(parent);
    }
    false
}

/// Returns the color that most pixels of `area` have apart from `ink`, or `ink`
/// where nothing else is to be seen.
fn background(renderer: &CpuRenderer, area: Rect, scale: f32, ink: Color) -> Option<Color> {
    let (width, height) = (renderer.width() as usize, renderer.height() as usize);
    let within = |at: f32, end: usize| ((at * scale).max(0.0) as usize).min(end);
    let (left, right) = (within(area.x0, width), within(area.x1.ceil(), width));
    let mut counts: HashMap<[u8; 3], u32> = HashMap::new();
    for y in within(area.y0, height)..within(area.y1.ceil(), height) {
        let row = &renderer.pixels()[(y * width + left) * 4..(y * width + right) * 4];
        for pixel in row.as_chunks::<4>().0 {
            *counts.entry([pixel[0], pixel[1], pixel[2]]).or_default() += 1;
        }
    }
    let ink = [ink.r, ink.g, ink.b];
    let most = counts
        .iter()
        .max_by_key(|(color, count)| (**color != ink, **count, **color))?;
    Some(Color::rgb(most.0[0], most.0[1], most.0[2]))
}

/// Returns `ink` drawn over `behind` at `opacity`.
fn over(ink: Color, opacity: f32, behind: Color) -> Color {
    let share = f32::from(ink.a) / 255.0 * opacity;
    let mix = |ink: u8, behind: u8| {
        (f32::from(ink) * share + f32::from(behind) * (1.0 - share)).round() as u8
    };
    Color::rgb(
        mix(ink.r, behind.r),
        mix(ink.g, behind.g),
        mix(ink.b, behind.b),
    )
}

/// Returns how far apart two colors are in brightness, from 1 to 21.
fn contrast(a: Color, b: Color) -> f32 {
    let brightness = |color: Color| {
        let linear = |channel: u8| {
            let channel = f32::from(channel) / 255.0;
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let (a, b) = (brightness(a), brightness(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
