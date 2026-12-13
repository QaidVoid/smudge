use crate::theme::ColorScheme;

use super::{MediaFeature, parse_media};

#[test]
fn media_features_keep_conjunctions_and_comma_alternatives_unevaluated() {
    let parsed = parse_media(
        "(prefers-color-scheme: DARK) and (prefers-reduced-motion: reduce), \
         (prefers-contrast: more) AND (prefers-color-scheme: light), \
         (prefers-reduced-motion: no-preference) and (prefers-contrast: no-preference)",
    )
    .unwrap();
    assert_eq!(
        parsed,
        vec![
            vec![
                MediaFeature::ColorScheme(ColorScheme::Dark),
                MediaFeature::ReducedMotion(true)
            ],
            vec![
                MediaFeature::MoreContrast(true),
                MediaFeature::ColorScheme(ColorScheme::Light)
            ],
            vec![
                MediaFeature::ReducedMotion(false),
                MediaFeature::MoreContrast(false)
            ],
        ],
    );
}

#[test]
fn malformed_or_unsupported_media_produces_diagnostics() {
    let rule = "(prefers-color-scheme: dark)";
    for source in [
        String::new(),
        "screen".into(),
        "(width: 100px)".into(),
        "(prefers-contrast)".into(),
        "(prefers-color-scheme: dark light)".into(),
        "(prefers-reduced-motion: always)".into(),
        format!("{rule} or {rule}"),
        format!("{rule} and{rule}"),
        format!("{rule} {rule}"),
        format!("{rule},"),
    ] {
        assert!(parse_media(&source).is_err(), "{source}");
    }
    let error = parse_media("(prefers-color-scheme: drak)").unwrap_err();
    assert!(error.contains("'dark'"));
}

#[test]
fn media_comments_separate_tokens_without_changing_the_condition() {
    let media =
        parse_media("(prefers-color-scheme/**/:dark)and/**/(prefers-contrast:more)").unwrap();
    assert_eq!(
        media,
        vec![vec![
            MediaFeature::ColorScheme(ColorScheme::Dark),
            MediaFeature::MoreContrast(true)
        ]]
    );
}
