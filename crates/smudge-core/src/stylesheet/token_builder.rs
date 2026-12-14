use std::rc::Rc;

use crate::geometry::Color;
use crate::theme::{ColorScheme, ColorToken, RadiusToken, SpaceToken};

use super::media::MediaFeature;
use super::property::{CssValue, Property};
use super::tokens::TokenKind;
use super::{Declaration, Rule, Stylesheet};

/// Builds typed custom-property declarations for a stylesheet's root scope.
pub struct Tokens<'a> {
    declarations: &'a mut Vec<Declaration>,
    source: Rc<str>,
    line: u32,
}

impl Tokens<'_> {
    /// Sets a color token to an sRGB value.
    pub fn color(&mut self, token: ColorToken, color: Color) -> &mut Self {
        self.insert(
            token.0,
            TokenKind::Color,
            format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                color.r, color.g, color.b, color.a
            ),
        );
        self
    }

    /// Sets a radius token in logical pixels.
    pub fn radius(&mut self, token: RadiusToken, pixels: f32) -> &mut Self {
        self.insert(token.0, TokenKind::Radius, format!("{pixels}px"));
        self
    }

    /// Sets a spacing token in logical pixels.
    pub fn space(&mut self, token: SpaceToken, pixels: f32) -> &mut Self {
        self.insert(token.0, TokenKind::Space, format!("{pixels}px"));
        self
    }

    fn insert(&mut self, name: &str, token_kind: TokenKind, raw: String) {
        let column = u32::try_from(self.declarations.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        self.declarations.push(Declaration {
            property: Property::Custom(format!("--{name}").into()),
            value: CssValue::Raw(raw.into()),
            important: false,
            token_kind: Some(token_kind),
            source: self.source.clone(),
            line: self.line,
            column,
            #[cfg(feature = "devtools")]
            site: Default::default(),
        });
    }
}

fn root_selectors() -> Rc<[super::Selector]> {
    let mut work = super::SELECTOR_WORK_LIMIT;
    super::selector::parse_selectors_with_work(":root", None, &mut work)
        .expect("built-in root selector is valid")
        .into()
}

impl Stylesheet {
    /// Checks a parsed export against the intended custom declarations.
    ///
    /// Expects decoded names without the leading `--` and exact raw value
    /// text in declaration order. Only a single unconditional `:root` rule
    /// without diagnostics, typed builders or priority flags matches.
    #[cfg(feature = "devtools")]
    pub fn matches_root_custom_properties<'a>(
        &self,
        expected: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> bool {
        let [rule] = self.0.rules.as_slice() else {
            return false;
        };
        if !self.diagnostics().is_empty()
            || !rule.media.is_empty()
            || rule.selectors != root_selectors()
        {
            return false;
        }
        let mut expected = expected.into_iter();
        for declaration in &rule.declarations {
            let (Property::Custom(name), CssValue::Raw(value)) =
                (&declaration.property, &declaration.value)
            else {
                return false;
            };
            let Some(name) = name.strip_prefix("--") else {
                return false;
            };
            if declaration.important
                || declaration.token_kind.is_some()
                || expected.next() != Some((name, value.as_ref()))
            {
                return false;
            }
        }
        expected.next().is_none()
    }

    /// Creates an empty stylesheet, ready for typed root declarations.
    pub fn new() -> Self {
        Self::parse("<tokens>", "")
    }

    /// Adds declarations to the root scope for every color scheme.
    pub fn tokens(mut self, set: impl FnOnce(&mut Tokens<'_>)) -> Self {
        self.push_tokens(None, set);
        self
    }

    /// Adds root declarations that apply only in the given color scheme.
    pub fn tokens_for(mut self, scheme: ColorScheme, set: impl FnOnce(&mut Tokens<'_>)) -> Self {
        self.push_tokens(Some(scheme), set);
        self
    }

    fn push_tokens(&mut self, scheme: Option<ColorScheme>, set: impl FnOnce(&mut Tokens<'_>)) {
        let selectors = root_selectors();
        let parsed = Rc::make_mut(&mut self.0);
        let line = u32::try_from(parsed.rules.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        let mut declarations = Vec::new();
        set(&mut Tokens {
            declarations: &mut declarations,
            source: parsed.source.clone(),
            line,
        });
        if declarations.is_empty() {
            return;
        }
        parsed.core_default = false;
        parsed.default_rules.take();
        parsed.rules.push(Rule {
            selectors,
            #[cfg(feature = "devtools")]
            site: None,
            media: scheme.map_or_else(
                || Rc::from([]),
                |scheme| Rc::from([Rc::new(vec![vec![MediaFeature::ColorScheme(scheme)]])]),
            ),
            declarations,
        });
    }
}

impl Default for Stylesheet {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(test, feature = "devtools"))]
#[path = "token_builder_tests.rs"]
mod tests;
