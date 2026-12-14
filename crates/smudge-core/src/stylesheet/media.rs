use crate::theme::ColorScheme;

use super::selector::{Cursor, unknown_name};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaFeature {
    ColorScheme(ColorScheme),
    ReducedMotion(bool),
    MoreContrast(bool),
}

/// A comma list is a disjunction of conjunctions. The options stay unevaluated.
pub(crate) type Media = Vec<Vec<MediaFeature>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MediaEnvironment(u8);

impl MediaEnvironment {
    pub(crate) fn new(scheme: ColorScheme, reduced_motion: bool, more_contrast: bool) -> Self {
        Self(
            u8::from(scheme == ColorScheme::Dark)
                | (u8::from(reduced_motion) << 1)
                | (u8::from(more_contrast) << 2),
        )
    }

    pub(super) fn matches(self, alternatives: &Media) -> bool {
        alternatives.iter().any(|features| {
            features.iter().all(|feature| match feature {
                MediaFeature::ColorScheme(scheme) => {
                    (*scheme == ColorScheme::Dark) == (self.0 & 1 != 0)
                }
                MediaFeature::ReducedMotion(reduce) => *reduce == (self.0 & 2 != 0),
                MediaFeature::MoreContrast(more) => *more == (self.0 & 4 != 0),
            })
        })
    }

    pub(super) fn observes_motion(queries: &[std::rc::Rc<Media>]) -> bool {
        let includes = |bits| queries.iter().all(|query| Self(bits).matches(query));
        [0, 1, 4, 5]
            .into_iter()
            .any(|bits| includes(bits) != includes(bits | 2))
    }
}

/// Parses a media rule's prelude without reading any platform state.
pub(crate) fn parse_media(input: &str) -> Result<Media, String> {
    let mut cursor = Cursor::new(input);
    let mut alternatives = Vec::new();
    cursor.spaces()?;
    loop {
        let mut conjunction = vec![feature(&mut cursor)?];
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
            conjunction.push(feature(&mut cursor)?);
        }
    }
}

fn feature(cursor: &mut Cursor<'_>) -> Result<MediaFeature, String> {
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
    let value = cursor.ident()?.ok_or("expected a media feature value")?;
    cursor.spaces()?;
    if !cursor.take(')') {
        return Err("expected ')' after the media feature value".into());
    }

    match name.to_ascii_lowercase().as_str() {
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
        _ => Err(unknown_name(
            "media feature",
            &name,
            &[
                "prefers-color-scheme",
                "prefers-reduced-motion",
                "prefers-contrast",
            ],
        )),
    }
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod tests;
