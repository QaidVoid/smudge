use std::collections::HashMap;
use std::rc::Rc;

use crate::geometry::Color;
use crate::theme::{ColorScheme, ColorToken, ColorValue, RadiusToken, Scope, SpaceToken, Theme};
use crate::tree::WidgetId;

use super::Ink;
use super::color::{CssColor, contrast_color, parse_color};
use super::media::MediaEnvironment;
use super::property::{CssValue, Property};
use super::value::{CssLength, comment_boundaries, length, trim_trivia};
use super::{Declaration, Stylesheet, variables};

const CORE_DEFAULT: &str = include_str!("../default.css");

thread_local! {
    static DEFAULTS: Stylesheet = {
        let mut sheet = Stylesheet::embedded("smudge-core/default.css", CORE_DEFAULT);
        let parsed = Rc::get_mut(&mut sheet.0).expect("new stylesheet has no other owners");
        parsed.core_default = true;
        for rule in &mut parsed.rules {
            for decl in &mut rule.declarations {
                if let CssValue::Deferred(raw) = &decl.value {
                    let token = match (&decl.property, &**raw) {
                        (Property::Color, "var(--text)") => ColorToken::TEXT,
                        (Property::Color, "var(--text-muted)") => ColorToken::TEXT_MUTED,
                        (Property::Color, "var(--link)") => ColorToken::LINK,
                        (Property::BackgroundColor, "var(--selection)") => ColorToken::SELECTION,
                        _ => continue,
                    };
                    decl.value = CssValue::ColorToken(token);
                }
            }
        }
        parsed.defaults();
        sheet
    };
    static LIGHT: Theme = palette(ColorScheme::Light, None, false);
    static DARK: Theme = palette(ColorScheme::Dark, None, false);
}

pub(crate) fn default_sheet() -> Stylesheet {
    DEFAULTS.with(Clone::clone)
}

pub(crate) fn default_palette(
    scheme: ColorScheme,
    accent: Option<Color>,
    more_contrast: bool,
) -> Theme {
    if accent.is_some() || more_contrast {
        return palette(scheme, accent, more_contrast);
    }
    match scheme {
        ColorScheme::Light => LIGHT.with(Clone::clone),
        ColorScheme::Dark => DARK.with(Clone::clone),
    }
}

fn palette(scheme: ColorScheme, accent: Option<Color>, more_contrast: bool) -> Theme {
    DEFAULTS.with(|sheet| {
        let env = MediaEnvironment::new(scheme, false, more_contrast, false);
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
        let accent = accent.unwrap_or(match scheme {
            ColorScheme::Light => Color::rgb(0, 95, 204),
            ColorScheme::Dark => Color::rgb(77, 163, 255),
        });
        let blank = Theme::from_scope(Rc::new(Scope {
            system_colors: (accent, contrast_color(accent)),
            ..Scope::default()
        }));
        apply(
            &blank,
            &|_| (Color::BLACK, WidgetId::default(), &blank),
            &mut winners.rows,
            None,
            &mut |decl, reason| {
                crate::diagnostics::warn(&format!(
                    "{}:{}:{}: {reason}",
                    decl.source, decl.line, decl.column
                ));
            },
        )
        .0
    })
}

#[derive(Clone, Default)]
pub(super) struct Winners<'a> {
    indexes: HashMap<&'a str, usize>,
    pub(super) rows: Vec<Winner<'a>>,
}

#[derive(Clone)]
pub(super) struct Winner<'a> {
    name: &'a Rc<str>,
    declaration: &'a Declaration,
    computed_locally: bool,
}

impl<'a> Winners<'a> {
    /// A scope can be shared with its parent even when a local declaration
    /// set the same value. Replay validation only on inspection so inheritance
    /// and rejected built-in tokens keep their original owner without storing
    /// node identities in shared scopes.
    #[cfg(feature = "devtools")]
    pub(super) fn local_names(
        &mut self,
        inherited: &Theme,
        here: &Theme,
        color: Color,
        id: WidgetId,
    ) -> impl Iterator<Item = &'a str> + '_ {
        apply(
            inherited,
            &|_| (color, id, here),
            &mut self.rows,
            None,
            &mut |_, _| {},
        );
        self.rows
            .iter()
            .filter(|row| row.computed_locally)
            .map(|row| row.name.as_ref())
    }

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

    /// Resolve the displaced app values without typing a CSS variable
    /// from a declaration that lost. Only a desktop shadow or a descendant
    /// changing its scope needs this parallel set of computed variables.
    pub(super) fn app_fallback(
        &self,
        app: Option<&mut Self>,
        inherited: &Theme,
        sample: (Color, WidgetId, &Theme),
    ) -> Option<Rc<Scope>> {
        if self.rows.is_empty() {
            return None;
        }
        let parent = inherited
            .scope()
            .app
            .as_ref()
            .map(|scope| Theme::from_scope(scope.clone()));
        let mut local;
        let app = match app {
            Some(app) => app,
            None if parent.is_some() => {
                local = self.clone();
                &mut local
            }
            None => return None,
        };
        if parent.is_none()
            && self.rows.iter().all(|row| {
                builtin_kind(&row.name[2..]).is_some()
                    || app
                        .indexes
                        .get(row.name.as_ref())
                        .is_some_and(|&i| std::ptr::eq(app.rows[i].declaration, row.declaration))
            })
        {
            return None;
        }
        let (theme, _) = apply(
            parent.as_ref().unwrap_or(inherited),
            &|_| sample,
            &mut app.rows,
            None,
            &mut |_, _| {},
        );
        Some(theme.into_scope())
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

pub(super) fn token_ink(theme: &Theme, token: ColorToken, owner: WidgetId) -> Ink {
    let scope = theme.scope();
    let raw_color = || theme.typed_raw(token.0, |raw| parse_token_color(raw).ok());
    let (accent, text) = scope.system_colors;
    if !scope.text_tokens.is_empty()
        && let Some(ink) = scope.text_tokens.get(token.0)
    {
        if scope.colors.contains_key(token.0) {
            return ink.clone();
        }
        return ink.at_consumer(owner, [accent, text], || {
            raw_color().map_or([false; 3], |color| color.inputs())
        });
    }
    if scope.contextual_raw
        && !scope.colors.contains_key(token.0)
        && let Some(color) = raw_color()
    {
        return Ink::color(&color, owner, [accent, text]).0;
    }
    Ink::Independent
}

pub(super) fn apply<'a>(
    inherited: &Theme,
    sample: &dyn Fn(usize) -> (Color, WidgetId, &'a Theme),
    winners: &mut [Winner<'_>],
    app: Option<&Rc<Scope>>,
    invalid: &mut dyn FnMut(&Declaration, &'static str),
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
    let (accent, accent_text) = next.system_colors;
    let mut errors = Vec::new();
    let mut text_order = Vec::new();
    let raw = variables::resolve(
        &declarations,
        |name| inherited.scope().raw.get(name).cloned().flatten(),
        |i, value| {
            let name = &declarations[i].0[2..];
            let kind = builtin_kind(name).or(winners[i].declaration.token_kind);
            let mut ink = Ink::Independent;
            let mut context = Default::default();
            let typed = if kind == Some(TokenKind::Color) {
                let color = parse_token_color(value)?;
                let (current, owner, _) = sample(i);
                (ink, context) = Ink::color(&color, owner, [accent, accent_text]);
                contextual |= ink != Ink::Independent;
                Typed::Color(color.resolve(current, accent, accent_text))
            } else if kind == Some(TokenKind::Radius) {
                Typed::Radius(token_length(value)?)
            } else if kind == Some(TokenKind::Space) {
                Typed::Space(token_length(value)?)
            } else {
                Typed::Raw
            };
            winners[i].computed_locally = true;
            if ink != Ink::Independent || !text_order.is_empty() || !next.text_tokens.is_empty() {
                text_order.push((i, ink, context));
            }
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
        if raw.get(winner.name).is_none_or(Option::is_none) {
            next.text_tokens.remove(name);
        }
        if winner.declaration.token_kind.is_none()
            && builtin_kind(name).is_none()
            && (winner.computed_locally || raw.get(winner.name).is_none_or(Option::is_none))
        {
            next.colors.remove(name);
            next.radii.remove(name);
            next.spaces.remove(name);
            if let Some(app) = app {
                let value = raw.get(winner.name).and_then(Option::as_deref);
                let wrong_color = app.colors.contains_key(name)
                    && value.is_none_or(|v| parse_token_color(v).is_err());
                let wrong_length = (app.radii.contains_key(name) || app.spaces.contains_key(name))
                    && value.is_none_or(|v| token_length(v).is_err());
                if wrong_color || wrong_length {
                    invalid(
                        winner.declaration,
                        "desktop value is incompatible with a typed app token, keeping the app value for Rust",
                    );
                }
            }
        }
    }
    if let Some(app) = app {
        next.contextual_raw |= app.contextual_raw;
        next.app = Some(app.clone());
    }
    next.raw.extend(raw);
    for (i, ink, context) in text_order {
        let (key, value) = &declarations[i];
        let name = &key[2..];
        let (_, _, previous) = sample(i);
        let ink = ink.substituted(
            value,
            &next,
            context,
            previous.scope().text_tokens.get(name),
            next.raw.get(key).and_then(Option::as_deref),
            false,
        );
        if ink != Ink::Independent {
            next.text_tokens.insert(Rc::from(name), ink);
        } else {
            next.text_tokens.remove(name);
        }
    }
    let theme = if &next == inherited.scope() {
        inherited.clone()
    } else {
        Theme::from_scope(Rc::new(next))
    };
    (theme, contextual)
}
