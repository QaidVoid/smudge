use crate::theme::ColorScheme;

use super::{MediaEnvironment, MediaFeature, SizeFeature, parse_container, parse_media};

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
        "(min-width: 100)".into(),
        "(min-width: 10em)".into(),
        "(min-width: 50%)".into(),
        "(min-width: px)".into(),
        "(min-width: infpx)".into(),
        "(min-width: 100px".into(),
        "side (min-width: 100px)".into(),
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
fn a_query_for_reduced_transparency_follows_the_setting() {
    let [reduce, free] = ["reduce", "no-preference"]
        .map(|value| parse_media(&format!("(prefers-reduced-transparency: {value})")).unwrap());
    for reduced in [false, true] {
        let env = MediaEnvironment::new(ColorScheme::Light, false, false, reduced);
        assert_eq!(env.matches(&reduce), reduced);
        assert_eq!(env.matches(&free), !reduced);
    }
    assert!(parse_media("(prefers-reduced-transparency: yes)").is_err());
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

#[test]
fn sizes_are_bounds_in_pixels_on_the_window_or_a_named_container() {
    let bound = |container: Option<&str>, height, max, length| {
        MediaFeature::Size(SizeFeature {
            container: container.map(Into::into),
            height,
            max,
            length,
        })
    };
    let media = parse_media("(MIN-width: 600px) and (max-height:/**/0), (min-height: 1.5PX)");
    assert_eq!(
        media.unwrap(),
        vec![
            vec![
                bound(None, false, false, 600.0),
                bound(None, true, true, 0.0)
            ],
            vec![bound(None, true, false, 1.5)],
        ],
    );
    let container = parse_container(" side-bar (max-width: 200px) and (min-height: 10px)");
    let side = Some("side-bar");
    assert_eq!(
        container.unwrap(),
        vec![vec![
            bound(side, false, true, 200.0),
            bound(side, true, false, 10.0)
        ]],
    );
    for source in [
        "",
        "(min-width: 100px)",
        "side",
        "side (prefers-contrast: more)",
        "side (min-width: 100px) main (min-width: 1px)",
    ] {
        assert!(parse_container(source).is_err(), "{source}");
    }
}

#[test]
fn a_motion_preference_beside_a_size_is_observed() {
    let observes =
        |source| MediaEnvironment::observes_motion(&[parse_media(source).unwrap().into()]);
    assert!(observes(
        "(min-width: 1px) and (prefers-reduced-motion: reduce)"
    ));
    assert!(observes(
        "(min-width: 1px), (prefers-reduced-motion: reduce)"
    ));
    assert!(!observes("(min-width: 1px)"));
}
