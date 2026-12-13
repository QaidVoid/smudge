use std::collections::HashMap;
use std::rc::Rc;

use crate::geometry::Color;
use crate::theme::{ColorScheme, ColorToken, ColorValue, RadiusToken, Scope, SpaceToken, Theme};

use super::color::{CssColor, parse_color};
use super::media::MediaEnvironment;
use super::property::{CssValue, Property};
use super::value::{CssLength, comment_boundaries, length, trim_trivia};
use super::{Declaration, Stylesheet, variables};

const CORE_DEFAULT: &str = include_str!("../default.css");

thread_local! {
    static DEFAULTS: Stylesheet = {
        let mut sheet = Stylesheet::parse("smudge-core/default.css", CORE_DEFAULT);
        Rc::get_mut(&mut sheet.0).expect("new stylesheet has no other owners").core_default = true;
        sheet
    };
    static LIGHT: Theme = palette(ColorScheme::Light);
    static DARK: Theme = palette(ColorScheme::Dark);
}

pub(crate) fn default_sheet() -> Stylesheet {
    DEFAULTS.with(Clone::clone)
}

pub(crate) fn default_palette(scheme: ColorScheme) -> Theme {
    match scheme {
        ColorScheme::Light => LIGHT.with(Clone::clone),
        ColorScheme::Dark => DARK.with(Clone::clone),
    }
}

fn palette(scheme: ColorScheme) -> Theme {
    DEFAULTS.with(|sheet| {
        let env = MediaEnvironment::new(scheme, false);
        let mut winners = Winners::default();
        for rule in &sheet.0.rules {
            if rule.media.iter().all(|media| env.matches(media)) {
                for declaration in &rule.declarations {
                    if let Property::Custom(name) = &declaration.property {
                        winners.record(name, declaration);
                    }
                }
            }
        }
        let blank = Theme::from_scope(Rc::new(Scope::default()));
        apply(
            &blank,
            &blank,
            |_| Color::BLACK,
            &mut winners.rows,
            |decl, reason| {
                crate::diagnostics::warn(&format!(
                    "{}:{}:{}: {reason}",
                    decl.source, decl.line, decl.column
                ));
            },
        )
        .0
    })
}

#[derive(Default)]
pub(super) struct Winners<'a> {
    indexes: HashMap<&'a str, usize>,
    pub(super) rows: Vec<Winner<'a>>,
}

pub(super) struct Winner<'a> {
    name: &'a Rc<str>,
    declaration: &'a Declaration,
    computed_locally: bool,
}

impl<'a> Winners<'a> {
    /// Custom properties used to compute the node's own color must sample
    /// inherited color rather than feed that computed color back into itself.
    /// Recovered tokens satisfy substitutions, but their rejected local
    /// declarations contribute no dependencies.
    pub(super) fn color_dependencies(
        &self,
        color: Option<ColorValue>,
        source: Option<&Declaration>,
        theme: &Theme,
    ) -> Vec<bool> {
        let mut seen = vec![false; self.rows.len()];
        let mut pending = Vec::new();
        let record = |name: &str, queue: &mut Vec<usize>| {
            if theme.scope().raw.get(name).is_none_or(Option::is_none) {
                return false;
            }
            if let Some(&i) = self.indexes.get(name)
                && self.rows[i].computed_locally
            {
                queue.push(i);
            }
            true
        };
        if let Some(ColorValue::Token(token)) = color {
            record(&format!("--{}", token.0), &mut pending);
        } else if let Some(Declaration {
            value: CssValue::Deferred(text),
            ..
        }) = source
        {
            variables::visit_references(text, |name| record(name, &mut pending));
        }
        while let Some(i) = pending.pop() {
            if !std::mem::replace(&mut seen[i], true)
                && let CssValue::Raw(text) = &self.rows[i].declaration.value
            {
                variables::visit_references(text, |name| record(name, &mut pending));
            }
        }
        seen
    }

    pub(super) fn record(&mut self, name: &'a Rc<str>, declaration: &'a Declaration) {
        match self.indexes.entry(name) {
            std::collections::hash_map::Entry::Occupied(entry) => {
                self.rows[*entry.get()].declaration = declaration;
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(self.rows.len());
                self.rows.push(Winner {
                    name,
                    declaration,
                    computed_locally: false,
                });
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TokenKind {
    Color,
    Radius,
    Space,
}

fn builtin_kind(name: &str) -> Option<TokenKind> {
    if ColorToken::builtin(name) {
        Some(TokenKind::Color)
    } else if RadiusToken::builtin(name) {
        Some(TokenKind::Radius)
    } else if SpaceToken::builtin(name) {
        Some(TokenKind::Space)
    } else {
        None
    }
}

enum Typed {
    Color(Color),
    Radius(f32),
    Space(f32),
    Raw,
}

pub(crate) fn token_color(
    text: &str,
    text_color: Color,
    accent: Color,
    accent_text: Color,
) -> Result<Color, &'static str> {
    Ok(parse_token_color(text)?.resolve(text_color, accent, accent_text))
}

fn parse_token_color(text: &str) -> Result<CssColor, &'static str> {
    let color = comment_boundaries(trim_trivia(text)?)?;
    parse_color(&color)
}

pub(crate) fn token_length(text: &str) -> Result<f32, &'static str> {
    let text = trim_trivia(text)?;
    match length(text, false, false, false)? {
        CssLength::Px(value) => Ok(value),
        _ => Err("theme lengths need pixels or zero"),
    }
}

pub(super) fn apply(
    inherited: &Theme,
    system: &Theme,
    text_color: impl Fn(usize) -> Color,
    winners: &mut [Winner<'_>],
    mut invalid: impl FnMut(&Declaration, &'static str),
) -> (Theme, bool) {
    if winners.is_empty() {
        return (inherited.clone(), false);
    }
    let declarations: Vec<_> = winners
        .iter_mut()
        .map(|winner| {
            winner.computed_locally = false;
            let CssValue::Raw(raw) = &winner.declaration.value else {
                unreachable!("custom declarations keep their raw component values");
            };
            (winner.name.clone(), raw.clone())
        })
        .collect();
    let mut next = inherited.scope().clone();
    let mut contextual = false;
    let accent = system
        .scope()
        .colors
        .get("accent")
        .copied()
        .unwrap_or(Color::BLACK);
    let accent_text = system
        .scope()
        .colors
        .get("accent-text")
        .copied()
        .unwrap_or(Color::WHITE);
    let mut errors = Vec::new();
    let raw = variables::resolve(
        &declarations,
        |name| inherited.scope().raw.get(name).cloned().flatten(),
        |i, value| {
            let name = &declarations[i].0[2..];
            let kind = builtin_kind(name).or(winners[i].declaration.token_kind);
            let typed = if kind == Some(TokenKind::Color) {
                let color = parse_token_color(value)?;
                contextual |= matches!(color, CssColor::CurrentColor | CssColor::Deferred(_));
                Typed::Color(color.resolve(text_color(i), accent, accent_text))
            } else if kind == Some(TokenKind::Radius) {
                Typed::Radius(token_length(value)?)
            } else if kind == Some(TokenKind::Space) {
                Typed::Space(token_length(value)?)
            } else {
                Typed::Raw
            };
            winners[i].computed_locally = true;
            let canonical = match typed {
                Typed::Color(value) => {
                    next.colors.insert(Rc::from(name), value);
                    format!(
                        "#{:02x}{:02x}{:02x}{:02x}",
                        value.r, value.g, value.b, value.a
                    )
                }
                Typed::Radius(value) => {
                    next.radii.insert(Rc::from(name), value);
                    format!("{value}px")
                }
                Typed::Space(value) => {
                    next.spaces.insert(Rc::from(name), value);
                    format!("{value}px")
                }
                Typed::Raw => {
                    next.raw_system_colors = (accent, accent_text);
                    next.contextual_raw |= value
                        .as_bytes()
                        .windows(b"currentcolor".len())
                        .any(|part| part.eq_ignore_ascii_case(b"currentcolor"));
                    return Ok(None);
                }
            };
            Ok(Some(canonical.into()))
        },
        |i| {
            let name = &declarations[i].0;
            builtin_kind(&name[2..])
                .and_then(|_| inherited.scope().raw.get(name).cloned().flatten())
        },
        |i, reason| errors.push((i, reason)),
    );
    for (i, reason) in errors {
        invalid(winners[i].declaration, reason);
    }
    for winner in winners {
        let name = &winner.name[2..];
        if winner.declaration.token_kind.is_none()
            && builtin_kind(name).is_none()
            && (winner.computed_locally || raw.get(winner.name).is_none_or(Option::is_none))
        {
            next.colors.remove(name);
            next.radii.remove(name);
            next.spaces.remove(name);
        }
    }
    next.raw.extend(raw);
    let theme = if &next == inherited.scope() {
        inherited.clone()
    } else {
        Theme::from_scope(Rc::new(next))
    };
    (theme, contextual)
}
