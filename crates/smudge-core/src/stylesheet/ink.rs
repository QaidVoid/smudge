//! The non-animated inputs of a paint that reads `currentColor`.

use crate::sort::sort_by_key;
use std::cell::OnceCell;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::{Rc, Weak};

use super::color::{ColorExpr, CssColor};
use super::variables;
use crate::geometry::Color;
use crate::theme::Scope;
use crate::tree::WidgetId;

/// The node whose ink is sampled and only the palette entries the
/// expression actually reads. Inherited paints keep their original owner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Context {
    owner: Option<WidgetId>,
    system: [Color; 2],
}

/// Exact identity of a live ink dependency, not the color it sampled.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Ink {
    #[default]
    Independent,
    Current(WidgetId),
    Mix(Rc<ColorExpr>, Context),
    Recipe(Rc<Recipe>, Context),
}

#[derive(Debug)]
pub(crate) struct Recipe {
    text: Rc<str>,
    selected: Vec<Input>,
    context: Context,
    /// A Rust consumer may interpret a raw declaration as a color.
    /// Its effective channels depend on the selection, not its samples.
    channels: OnceCell<[bool; 3]>,
}

impl PartialEq for Recipe {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text && self.selected == other.selected && self.context == other.context
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Input {
    Plain(Option<Rc<str>>),
    Current(WidgetId),
    Mix(Rc<ColorExpr>, Context),
    Linked(Identity),
    Source(Identity),
    Positions(Box<[Range<usize>]>),
}

impl Input {
    fn nonempty(&self) -> bool {
        match self {
            Self::Plain(value) => value.as_ref().is_some_and(|v| !v.is_empty()),
            Self::Source(_) | Self::Positions(_) => false,
            _ => true,
        }
    }

    fn fragment(&self) -> Option<Rc<Recipe>> {
        let Self::Linked(Identity(link)) = self else {
            return None;
        };
        let recipe = link.upgrade()?;
        matches!(recipe.selected.last(), Some(Self::Positions(_))).then_some(recipe)
    }

    /// Splice only raw fragments, preserving their exact authored source
    /// and definition-site selection even under a different caller scope.
    /// Each stored fragment is already flat. Only nonempty substitutions
    /// propagate, bounding their count by the actual expanded bytes.
    fn project(selected: &mut Vec<Self>, spans: &mut Vec<Range<usize>>) {
        if !selected.iter().any(|item| item.fragment().is_some()) {
            return;
        }
        let mut positions = std::mem::take(spans).into_iter();
        for item in std::mem::take(selected) {
            if !item.nonempty() {
                selected.push(item);
                continue;
            }
            let Some(span) = positions.next() else {
                selected.push(item);
                continue;
            };
            if let Some(fragment) = item.fragment()
                && let Some((Self::Positions(parts), inputs)) = fragment.selected.split_last()
            {
                selected.push(Self::Source(Identity(Rc::downgrade(&fragment))));
                selected.extend(inputs.iter().filter(|input| input.nonempty()).cloned());
                spans.extend(
                    parts
                        .iter()
                        .map(|p| span.start + p.start..span.start + p.end),
                );
            } else {
                selected.push(item);
                spans.push(span);
            }
        }
    }

    /// Select only dynamic inputs inside the winning color, and use the
    /// effective syntax between them for authored literals and weights.
    /// Fragment identities also include inactive substitutions and so
    /// cannot identify the projected color as a whole.
    fn project_color(
        selected: &mut Vec<Self>,
        spans: Vec<Range<usize>>,
        color: &str,
        offset: usize,
        mut mask: Vec<Range<usize>>,
    ) -> Rc<str> {
        let dead = mask.len();
        let mut spans = spans.into_iter();
        let mut next = 0;
        let mut end = 0;
        selected.retain(|item| {
            if !item.nonempty() {
                return false;
            }
            let Some(range) = spans.next() else {
                return false;
            };
            if matches!(item, Self::Plain(_))
                || range.start < offset
                || range.end > offset + color.len()
            {
                return false;
            }
            let range = range.start - offset..range.end - offset;
            while next < dead && mask[next].start <= range.start {
                end = end.max(mask[next].end);
                next += 1;
            }
            if range.end <= end {
                return false;
            }
            mask.push(range);
            true
        });
        sort_by_key(&mut mask, |range| range.start);
        let mut key = String::with_capacity(color.len());
        let mut cursor = 0;
        for range in mask {
            if cursor <= range.start {
                key.push_str(&color[cursor..range.start]);
                key.push('\0');
            }
            cursor = cursor.max(range.end);
        }
        key.push_str(&color[cursor..]);
        key.into()
    }
}

/// The variable resolver visits dependencies first. Reusing the previous
/// recipe on equality lets downstream consumers compare one layer only,
/// without copying, walking or recursively dropping an alias graph.
#[derive(Clone, Debug)]
struct Identity(Weak<Recipe>);

impl PartialEq for Identity {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Context {
    fn new(inputs: [bool; 3], owner: WidgetId, system: [Color; 2]) -> Self {
        Self {
            owner: inputs[0].then_some(owner),
            system: std::array::from_fn(|i| {
                if inputs[i + 1] {
                    system[i]
                } else {
                    Color::TRANSPARENT
                }
            }),
        }
    }
}

impl Ink {
    pub(super) fn at_consumer(
        &self,
        owner: WidgetId,
        system: [Color; 2],
        channels: impl FnOnce() -> [bool; 3],
    ) -> Self {
        let Self::Recipe(recipe, _) = self else {
            return self.clone();
        };
        let inputs = *recipe.channels.get_or_init(channels);
        Self::Recipe(recipe.clone(), Context::new(inputs, owner, system))
    }

    pub(super) fn color(color: &CssColor, owner: WidgetId, system: [Color; 2]) -> (Self, Context) {
        let inputs = color.inputs();
        let context = Context::new(inputs, owner, system);
        let ink = match color {
            CssColor::CurrentColor => Self::Current(owner),
            CssColor::Deferred(expr) if inputs[0] => Self::Mix(expr.clone(), context),
            _ => Self::Independent,
        };
        (ink, context)
    }

    /// Visit the ink owners a winning expression reads. Variable aliases
    /// can form a diamond, so follow each selected recipe at most once.
    /// Direct references and simple mixes need no worklist.
    pub(crate) fn visit_sources(&self, visit: &mut dyn FnMut(WidgetId)) {
        let mut recipe = match self {
            Self::Independent => return,
            Self::Current(owner) => return visit(*owner),
            Self::Mix(_, context) => return context.owner.into_iter().for_each(visit),
            Self::Recipe(recipe, site) => {
                if let Some(owner) = site.owner {
                    visit(owner);
                }
                recipe.clone()
            }
        };
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        loop {
            if let Some(owner) = recipe.context.owner {
                visit(owner);
            }
            for input in &recipe.selected {
                match input {
                    Input::Plain(_) | Input::Source(_) | Input::Positions(_) => {}
                    Input::Current(owner) => visit(*owner),
                    Input::Mix(_, context) => {
                        if let Some(owner) = context.owner {
                            visit(owner);
                        }
                    }
                    Input::Linked(Identity(link)) => {
                        if seen.insert(link.as_ptr())
                            && let Some(next) = link.upgrade()
                        {
                            pending.push(next);
                        }
                    }
                }
            }
            let Some(next) = pending.pop() else { break };
            recipe = next;
        }
    }

    /// Canonical typed tokens substitute a literal, erasing any expression
    /// that produced it. Retain only references actually selected by `var`.
    pub(super) fn substituted(
        self,
        text: &Rc<str>,
        scope: &Scope,
        context: Context,
        previous: Option<&Self>,
        raw: Option<&str>,
        border: bool,
    ) -> Self {
        if scope.text_tokens.is_empty() {
            return self;
        }
        let mut selected = Vec::new();
        let mut linked = None;
        let mut check_stops = super::color::may_discard_stop(text);
        let alias = variables::visit_references(text, |name| {
            let value = scope.raw.get(name).and_then(Option::as_ref);
            check_stops =
                check_stops || value.is_some_and(|raw| super::color::may_discard_stop(raw));
            let origin = value.and_then(|_| scope.text_tokens.get(&name[2..]));
            if let Some(origin) = origin {
                linked = Some(origin);
            }
            selected.push(match origin {
                Some(Self::Current(owner)) => Input::Current(*owner),
                Some(Self::Mix(expr, context)) => Input::Mix(expr.clone(), *context),
                Some(Self::Recipe(other, _)) => Input::Linked(Identity(Rc::downgrade(other))),
                _ => Input::Plain(value.cloned()),
            });
            value.is_some()
        });
        let Some(linked) = linked else {
            return self;
        };
        if alias && !border && context == Context::default() {
            return linked.clone();
        }
        let fragment = raw.is_some_and(super::color::needs_positions);
        let mut key = text.clone();
        if (check_stops || fragment || border)
            && let Ok((expanded, mut spans)) = variables::substitution_spans(text, &scope.raw)
        {
            Input::project(&mut selected, &mut spans);
            if fragment {
                let leading = expanded.len() - expanded.trim_start().len();
                for span in &mut spans {
                    span.start = span.start.saturating_sub(leading);
                    span.end = span.end.saturating_sub(leading);
                }
                selected.push(Input::Positions(spans.into_boxed_slice()));
            } else {
                let color = if border {
                    super::property::border_color_part(&expanded).unwrap_or(&expanded)
                } else {
                    &expanded
                };
                let ignored = if check_stops {
                    super::color::inactive_stops(color)
                } else {
                    Vec::new()
                };
                if border || !ignored.is_empty() {
                    let offset = color.as_ptr().addr() - expanded.as_ptr().addr();
                    key = Input::project_color(&mut selected, spans, color, offset, ignored);
                    if selected.is_empty() {
                        return self;
                    }
                    if context == Context::default() && &*key == "\0" {
                        match selected.as_slice() {
                            [Input::Current(owner)] => return Self::Current(*owner),
                            [Input::Mix(expr, context)] => {
                                return Self::Mix(expr.clone(), *context);
                            }
                            [Input::Linked(Identity(link))]
                                if let Some(recipe) = link.upgrade() =>
                            {
                                return Self::Recipe(recipe, Context::default());
                            }
                            _ => {}
                        }
                    }
                }
                if context.owner.is_none()
                    && selected
                        .iter()
                        .all(|item| matches!(item, Input::Plain(_) | Input::Source(_)))
                {
                    return Self::Independent;
                }
            }
        }
        let recipe = Recipe {
            text: key,
            selected,
            context,
            channels: OnceCell::new(),
        };
        if let Some(Self::Recipe(old, _)) = previous
            && **old == recipe
        {
            return Self::Recipe(old.clone(), Context::default());
        }
        Self::Recipe(Rc::new(recipe), Context::default())
    }
}
