use std::rc::Rc;

use super::cascade::Contained;
use super::token_length;
use crate::theme::ColorScheme;

use super::selector::{Cursor, unknown_name};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MediaFeature {
    ColorScheme(ColorScheme),
    ReducedMotion(bool),
    MoreContrast(bool),
    ReducedTransparency(bool),
    Size(SizeFeature),
}

/// A bound on the size of the window, or of the nearest container of a name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SizeFeature {
    /// The container, or `None` for the window.
    pub(crate) container: Option<Rc<str>>,
    /// Whether it bounds the height.
    pub(crate) height: bool,
    /// Whether the size has to be at most `length`, not at least.
    pub(crate) max: bool,
    pub(crate) length: f32,
}

impl SizeFeature {
    /// Returns whether the size that a container has on the side of the bound is
    /// in it. No size is in none.
    #[inline(never)]
    pub(super) fn holds(&self, contained: Contained) -> bool {
        contained.side(self).is_some_and(|size| {
            if self.max {
                size <= self.length
            } else {
                size >= self.length
            }
        })
    }
}

/// A comma list is a disjunction of conjunctions. The options stay unevaluated.
pub(crate) type Media = Vec<Vec<MediaFeature>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MediaEnvironment(u8);

impl MediaEnvironment {
    pub(crate) fn new(
        scheme: ColorScheme,
        reduced_motion: bool,
        more_contrast: bool,
        reduced_transparency: bool,
    ) -> Self {
        Self(
            u8::from(scheme == ColorScheme::Dark)
                | (u8::from(reduced_motion) << 1)
                | (u8::from(more_contrast) << 2)
                | (u8::from(reduced_transparency) << 3),
        )
    }

    /// Returns whether a query holds when no size does.
    pub(super) fn matches(self, alternatives: &Media) -> bool {
        self.matches_with(alternatives, &|_| false)
    }

    /// Returns whether a query holds, where `size` tells which sizes do.
    pub(super) fn matches_with(
        self,
        alternatives: &Media,
        size: &dyn Fn(&SizeFeature) -> bool,
    ) -> bool {
        alternatives.iter().any(|features| {
            features.iter().all(|feature| match feature {
                MediaFeature::ColorScheme(scheme) => {
                    (*scheme == ColorScheme::Dark) == (self.0 & 1 != 0)
                }
                MediaFeature::ReducedMotion(reduce) => *reduce == (self.0 & 2 != 0),
                MediaFeature::MoreContrast(more) => *more == (self.0 & 4 != 0),
                MediaFeature::ReducedTransparency(reduce) => *reduce == (self.0 & 8 != 0),
                MediaFeature::Size(bound) => size(bound),
            })
        })
    }

    pub(super) fn observes_motion(queries: &[std::rc::Rc<Media>]) -> bool {
        [false, true].into_iter().any(|sizes| {
            let includes = |bits| {
                queries
                    .iter()
                    .all(|query| Self(bits).matches_with(query, &|_| sizes))
            };
            [0, 1, 4, 5, 8, 9, 12, 13]
                .into_iter()
                .any(|bits| includes(bits) != includes(bits | 2))
        })
    }
}

/// Parses a media rule's prelude without reading any platform state.
pub(crate) fn parse_media(input: &str) -> Result<Media, String> {
    parse_features(Cursor::new(input), None)
}

/// Parses the prelude of a container rule, a name and the sizes it asks for.
pub(crate) fn parse_container(input: &str) -> Result<Media, String> {
    let mut cursor = Cursor::new(input);
    cursor.spaces()?;
    let name = cursor
        .ident()?
        .ok_or("expected the name of a container before its size")?;
    parse_features(cursor, Some(name.into()))
}

fn parse_features(mut cursor: Cursor<'_>, container: Option<Rc<str>>) -> Result<Media, String> {
    let mut alternatives = Vec::new();
    cursor.spaces()?;
    loop {
        let mut conjunction = vec![feature(&mut cursor, &container)?];
        loop {
            cursor.spaces()?;
            if cursor.rest.is_empty() {
                alternatives.push(conjunction);
                return Ok(alternatives);
            }
            if cursor.take(',') {
                cursor.spaces()?;
                alternatives.push(conjunction);
                break;
            }
            let operator = cursor
                .ident()?
                .ok_or("expected 'and' or ',' between media features")?;
            if !operator.eq_ignore_ascii_case("and") {
                return Err(unknown_name("media operator", &operator, &["and"]));
            }
            let before_trivia = cursor.rest.len();
            cursor.spaces()?;
            if cursor.rest.len() == before_trivia {
                return Err("expected separation after 'and' between media features".into());
            }
            conjunction.push(feature(&mut cursor, &container)?);
        }
    }
}

fn feature(cursor: &mut Cursor<'_>, container: &Option<Rc<str>>) -> Result<MediaFeature, String> {
    if !cursor.take('(') {
        return Err("expected a parenthesized media feature".into());
    }
    cursor.spaces()?;
    let name = cursor.ident()?.ok_or("expected a media feature name")?;
    cursor.spaces()?;
    if !cursor.take(':') {
        return Err("expected ':' after the media feature name".into());
    }
    cursor.spaces()?;
    let name = name.to_ascii_lowercase();
    if let "min-width" | "max-width" | "min-height" | "max-height" = name.as_str() {
        let (length, rest) = cursor
            .rest
            .split_once(')')
            .ok_or("expected ')' after the media feature value")?;
        cursor.rest = rest;
        return Ok(MediaFeature::Size(SizeFeature {
            container: container.clone(),
            height: name.ends_with("height"),
            max: name.starts_with("max"),
            length: token_length(length)?,
        }));
    }
    if container.is_some() {
        return Err(
            "a container rule asks for min-width, max-width, min-height or max-height".into(),
        );
    }
    let value = cursor.ident()?.ok_or("expected a media feature value")?;
    cursor.spaces()?;
    if !cursor.take(')') {
        return Err("expected ')' after the media feature value".into());
    }

    match name.as_str() {
        "prefers-color-scheme" => match value.to_ascii_lowercase().as_str() {
            "light" => Ok(MediaFeature::ColorScheme(ColorScheme::Light)),
            "dark" => Ok(MediaFeature::ColorScheme(ColorScheme::Dark)),
            _ => Err(unknown_name("color scheme", &value, &["light", "dark"])),
        },
        "prefers-reduced-motion" => match value.to_ascii_lowercase().as_str() {
            "reduce" => Ok(MediaFeature::ReducedMotion(true)),
            "no-preference" => Ok(MediaFeature::ReducedMotion(false)),
            _ => Err(unknown_name(
                "motion preference",
                &value,
                &["reduce", "no-preference"],
            )),
        },
        "prefers-contrast" => match value.to_ascii_lowercase().as_str() {
            "more" => Ok(MediaFeature::MoreContrast(true)),
            "no-preference" => Ok(MediaFeature::MoreContrast(false)),
            _ => Err(unknown_name(
                "contrast preference",
                &value,
                &["more", "no-preference"],
            )),
        },
        "prefers-reduced-transparency" => match value.to_ascii_lowercase().as_str() {
            "reduce" => Ok(MediaFeature::ReducedTransparency(true)),
            "no-preference" => Ok(MediaFeature::ReducedTransparency(false)),
            _ => Err(unknown_name(
                "transparency preference",
                &value,
                &["reduce", "no-preference"],
            )),
        },
        _ => Err(unknown_name(
            "media feature",
            &name,
            &[
                "prefers-color-scheme",
                "prefers-reduced-motion",
                "prefers-contrast",
                "prefers-reduced-transparency",
                "min-width",
                "max-width",
                "min-height",
                "max-height",
            ],
        )),
    }
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod tests;
