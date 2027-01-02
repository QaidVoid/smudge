use crate::geometry::Color;

use super::{CssColor, CssFamily, CssLength, CssValue, Property, Track, TrackSize, parse_property};

#[test]
fn edge_shorthands_expand_in_their_physical_order() {
    assert_eq!(
        parse_property("padding", "2px 5% 3em").unwrap(),
        [
            (Property::PaddingTop, CssValue::Length(CssLength::Px(2.0))),
            (
                Property::PaddingRight,
                CssValue::Length(CssLength::Percent(5.0))
            ),
            (
                Property::PaddingBottom,
                CssValue::Length(CssLength::Em(3.0))
            ),
            (
                Property::PaddingLeft,
                CssValue::Length(CssLength::Percent(5.0))
            ),
        ]
    );
    assert_eq!(
        parse_property("inset", "0 -2px auto 20%").unwrap()[1],
        (Property::Right, CssValue::Length(CssLength::Px(-2.0)))
    );
    assert_eq!(
        parse_property("BoRdEr-RaDiUs", "3px 5px").unwrap()[2],
        (
            Property::BorderBottomRightRadius,
            CssValue::Length(CssLength::Px(3.0))
        )
    );
    assert!(parse_property("border-radius", "25%").is_err());
    assert!(parse_property("padding", "-1px").is_err());
}

#[test]
fn a_deferred_shorthand_retains_the_property_and_expands_after_substitution() {
    let deferred = parse_property("padding", "1px var(--spaces, 3px 4px)").unwrap();
    assert_eq!(
        deferred,
        [(
            Property::Padding,
            CssValue::Deferred("1px var(--spaces, 3px 4px)".into())
        )]
    );
    assert_eq!(
        parse_property(deferred[0].0.name(), "1px 3px 4px").unwrap()[3],
        (Property::PaddingLeft, CssValue::Length(CssLength::Px(3.0)))
    );
    assert!(parse_property("width", "var(no-custom-name, 2px)").is_err());
    assert!(parse_property("width", "var(--a 2px)").is_err());
    assert!(parse_property("width", "my-var(--a)").is_err());
    assert!(parse_property("width", r"my\2d var(--a)").is_err());
    assert_eq!(
        parse_property("width", r"v\61r(--a)").unwrap(),
        [(Property::Width, CssValue::Deferred(r"v\61r(--a)".into()))]
    );
    assert!(parse_property("width", "var(--a,)").is_ok());
    assert_eq!(
        parse_property("--Icon-Name", "var(--other) [[opaque]]").unwrap(),
        [(
            Property::Custom("--Icon-Name".into()),
            CssValue::Raw("var(--other) [[opaque]]".into()),
        )]
    );
}

#[test]
fn the_calc_parser_keeps_units_and_operator_precedence() {
    assert_eq!(
        parse_property("width", "calc(12px + (2 * 4px) / 2)").unwrap(),
        [(Property::Width, CssValue::Length(CssLength::Px(16.0)))]
    );
    assert_eq!(
        parse_property("line-height", "calc(1 + 3 / 2)").unwrap(),
        [(Property::LineHeight, CssValue::Number(2.5))]
    );
    assert!(
        parse_property("width", "calc(50% + 4px)")
            .unwrap_err()
            .contains("percentages")
    );
    assert!(parse_property("width", "calc(3px+2px)").is_err());
    assert!(parse_property("width", "calc(2px * 2px)").is_err());
    assert!(parse_property("width", "calc(2px / 0)").is_err());
    assert!(parse_property("width", "calc(2px + 1)").is_err());
    assert!(parse_property("width", "calc(1e40px)").is_err());
}

#[test]
fn text_align_takes_the_sides_that_follow_the_writing_direction() {
    use crate::style::TextAlign;

    for (value, align) in [
        ("start", TextAlign::Start),
        ("CENTER", TextAlign::Center),
        ("end", TextAlign::End),
    ] {
        assert_eq!(
            parse_property("text-align", value).unwrap(),
            [(Property::TextAlign, CssValue::TextAlign(align))]
        );
    }
    for value in ["left", "justify"] {
        assert!(
            parse_property("text-align", value)
                .unwrap_err()
                .contains("expected start, center or end")
        );
    }
}

#[test]
fn stroke_properties_take_their_keywords_and_a_length() {
    use crate::path::{LineCap, LineJoin};

    for (name, value, parsed) in [
        ("stroke-linecap", "butt", CssValue::LineCap(LineCap::Butt)),
        ("stroke-linecap", "ROUND", CssValue::LineCap(LineCap::Round)),
        (
            "stroke-linecap",
            "square",
            CssValue::LineCap(LineCap::Square),
        ),
        (
            "stroke-linejoin",
            "miter",
            CssValue::LineJoin(LineJoin::Miter),
        ),
        (
            "stroke-linejoin",
            "round",
            CssValue::LineJoin(LineJoin::Round),
        ),
        (
            "stroke-linejoin",
            "bevel",
            CssValue::LineJoin(LineJoin::Bevel),
        ),
        (
            "stroke-width",
            "2.5px",
            CssValue::Length(CssLength::Px(2.5)),
        ),
        (
            "stroke-width",
            "0.2em",
            CssValue::Length(CssLength::Em(0.2)),
        ),
    ] {
        let declarations = parse_property(name, value).unwrap();
        assert_eq!(declarations.len(), 1);
        assert_eq!(
            (declarations[0].0.name(), &declarations[0].1),
            (name, &parsed)
        );
    }
    for (name, value, message) in [
        ("stroke-linecap", "flat", "expected butt, round or square"),
        ("stroke-linecap", "buttt", "did you mean 'butt'"),
        ("stroke-linejoin", "arcs", "expected miter, round or bevel"),
        ("stroke-width", "-1px", "stroke-width"),
        ("stroke-width", "10%", "stroke-width"),
        ("stroke-width", "thin", "stroke-width"),
    ] {
        let error = parse_property(name, value).unwrap_err();
        assert!(error.contains(message), "{error}");
        assert!(error.contains(name), "{error}");
    }
}

#[test]
fn a_time_needs_its_unit_and_no_sign() {
    let time = |value: &str| match parse_property("animation-duration", value).unwrap()[0].1 {
        CssValue::Duration(duration) => duration,
        ref other => panic!("{other:?}"),
    };
    let ms = std::time::Duration::from_millis;
    assert_eq!(time("0.8s"), ms(800));
    assert_eq!(time("530ms"), ms(530));
    assert_eq!(time(" 1.5E3MS "), ms(1500));
    assert_eq!(time("0s"), ms(0));
    for (value, message) in [
        ("0", "expected a time in s or ms"),
        ("1", "expected a time in s or ms"),
        ("1px", "expected a time in s or ms"),
        ("none", "expected a time in s or ms"),
        ("1s 2s", "expected a time in s or ms"),
        ("-1s", "cannot be negative"),
        ("1e300s", "too long"),
    ] {
        let error = parse_property("animation-duration", value).unwrap_err();
        assert!(error.contains(message), "{value}: {error}");
    }
}

#[test]
fn a_fade_takes_a_spring_as_a_transition_does() {
    for value in ["none", "spring(smooth)", "spring(200 20 1)"] {
        let [fade, transition] =
            ["fade", "transition"].map(|name| parse_property(name, value).unwrap()[0].1.clone());
        assert_eq!(fade, transition, "{value}");
    }
    assert!(parse_property("fade", "0.3s").is_err());
}

#[test]
fn a_fade_transform_takes_what_a_transform_takes() {
    for value in ["none", "translate(0, -6px) scale(0.97)", "rotate(4deg)"] {
        let [fade, transform] = ["fade-transform", "transform"]
            .map(|name| parse_property(name, value).unwrap()[0].1.clone());
        assert_eq!(fade, transform, "{value}");
    }
    assert!(parse_property("fade-transform", "spring(smooth)").is_err());
}

#[test]
fn a_mark_path_takes_path_data_and_how_to_draw_it() {
    let filled = |value: &str| {
        let declarations = parse_property("mark-path", value).unwrap();
        match &declarations[0].1 {
            CssValue::Mark(mark) => {
                assert_eq!(mark.path.segments().len(), 2, "{value}");
                mark.filled
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(filled("path(\"M1 2 3 4\")"), None);
    assert_eq!(filled("PATH( /* a line */ 'M1 2\\a 3 4' )"), None);
    assert_eq!(filled("path('M1 2 3 4') fill"), Some(true));
    assert_eq!(filled("path('M1 2 3 4')  Stroke"), Some(false));
    for (value, message) in [
        ("none", "expected path("),
        ("M1 2", "expected path("),
        ("url('check.svg')", "expected path("),
        ("path()", "expected a quoted string"),
        ("path(M1 2)", "expected a quoted string"),
        ("path('M1 2', 'M1 2')", "end of the value after the string"),
        ("path('M1 2') dashed", "expected path("),
        ("path('M1 2') fill stroke", "expected path("),
        ("path('L1 2')", "starts with M"),
    ] {
        let error = parse_property("mark-path", value).unwrap_err();
        assert!(error.contains(message), "{value}: {error}");
        assert!(error.contains("mark-path"), "{error}");
    }
}

#[test]
fn content_takes_one_short_string() {
    let text = |value: &str| match &parse_property("content", value).unwrap()[0].1 {
        CssValue::Text(text) => text.to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(text("'\\2715'"), "\u{2715}");
    assert_eq!(text("\"\""), "");
    assert_eq!(text(&format!("'{}'", "é".repeat(64))), "é".repeat(64));
    for (value, message) in [
        ("none", "expected a quoted string"),
        ("'a' 'b'", "end of the value after the string"),
        (&*format!("'{}'", "é".repeat(65)), "64 characters"),
    ] {
        let error = parse_property("content", value).unwrap_err();
        assert!(error.contains(message), "{value}: {error}");
    }
}

#[test]
fn arbitrary_css_spellings_get_diagnostics_instead_of_silent_fallbacks() {
    assert!(
        parse_property("display", "none")
            .unwrap_err()
            .contains("Element::hidden")
    );
    assert!(
        parse_property("direction", "rtl")
            .unwrap_err()
            .contains("Element::writing_direction")
    );
    assert!(
        parse_property("bordr-color", "black")
            .unwrap_err()
            .contains("border-color")
    );
    assert!(
        parse_property("border-style", "dashed")
            .unwrap_err()
            .contains("border-dash")
    );
    assert!(
        parse_property("box-shadow", "inset 1px 2px inset")
            .unwrap_err()
            .contains("duplicate inset")
    );
    assert!(parse_property("font-weight", "900.5").is_err());
    assert!(parse_property("flex-direction", "row-reverse").is_err());
}

#[test]
fn global_keywords_write_every_longhand_but_do_not_parse_a_custom_property() {
    let result = parse_property("gap", "initial").unwrap();
    assert_eq!(
        result,
        [
            (Property::RowGap, CssValue::Initial),
            (Property::ColumnGap, CssValue::Initial)
        ]
    );
    assert_eq!(
        parse_property("border", "inherit").unwrap(),
        [
            (Property::BorderTopWidth, CssValue::Inherit),
            (Property::BorderRightWidth, CssValue::Inherit),
            (Property::BorderBottomWidth, CssValue::Inherit),
            (Property::BorderLeftWidth, CssValue::Inherit),
            (Property::BorderDash, CssValue::Inherit),
            (Property::BorderColor, CssValue::Inherit),
        ]
    );
    let result = parse_property("--Literal", "inherit").unwrap();
    assert!(result[0].0.inherits());
    assert_eq!(result[0].1, CssValue::Raw("inherit".into()));
}

#[test]
fn font_families_decode_escapes_and_distinguish_named_families_from_generics() {
    assert_eq!(
        parse_property(
            "font-family",
            r#""M\fc nchen \"Sans\"", "var(--literal)", "serif", Family\20 Name, MONOSPACE"#
        )
        .unwrap(),
        [(
            Property::FontFamily,
            CssValue::FontFamilies(
                [
                    CssFamily::Named("München \"Sans\"".into()),
                    CssFamily::Named("var(--literal)".into()),
                    CssFamily::Named("serif".into()),
                    CssFamily::Named("Family Name".into()),
                    CssFamily::Monospace,
                ]
                .into(),
            )
        )],
    );
    assert!(parse_property("font-family", "\"a\" garbage").is_err());
    assert!(parse_property("font-family", "Foo,").is_err());
}

#[test]
fn shadow_lists_keep_inner_commas_and_default_to_current_color() {
    let result = parse_property("box-shadow", "rgb(250, 20, 30) 1px -2px 3px 4px, 0 2em").unwrap();
    let CssValue::Shadows(shadows) = &result[0].1 else {
        panic!("expected shadows");
    };
    assert_eq!(shadows.len(), 2);
    assert_eq!(shadows[0].y, CssLength::Px(-2.0));
    assert_eq!(shadows[0].spread, CssLength::Px(4.0));
    assert_eq!(shadows[0].color, CssColor::Literal(Color::rgb(250, 20, 30)));
    assert_eq!(shadows[1].color, CssColor::CurrentColor);
    assert!(parse_property("box-shadow", "1px black 2px").is_err());
    assert!(parse_property("box-shadow", "1px 2px -2px").is_err());
}

#[test]
fn grid_tracks_and_spans_keep_their_distinct_layout_types() {
    let result = parse_property(
        "grid-template-columns",
        "minmax(10px, 2fr) auto min-content",
    )
    .unwrap();
    assert_eq!(result[0].0, Property::GridTemplateColumns);
    assert!(!result[0].0.is_appearance());
    assert_eq!(
        result[0].1,
        CssValue::Tracks(
            [
                Track::MinMax(TrackSize::Px(10.0), TrackSize::Fr(2.0)),
                Track::Auto,
                Track::MinContent
            ]
            .into(),
        )
    );
    assert_eq!(
        parse_property("grid-row", "span 12").unwrap(),
        [(Property::GridRow, CssValue::Span(12))]
    );
    assert!(parse_property("grid-row", "span 0").is_err());
    assert!(parse_property("grid-template-columns", "minmax(2fr, 10px)").is_err());
}

#[test]
fn comments_never_supply_calc_addition_or_subtraction_whitespace() {
    for input in [
        "calc(1px/**/+/**/2px)",
        "calc(1px /**/+/**/2px)",
        "calc(3px/**/- 2px)",
        "calc(1px +/**/2px)",
    ] {
        assert!(parse_property("width", input).is_err(), "{input}");
    }
    for input in [
        "calc(1px /*a*/ + /*b*/ 2px)",
        "calc(1px/**/ +/**/ 2px)",
        "calc(5px /*a*/ - /*b*/ 2px)",
        "calc(6px/**/ / /**/2)",
        "calc(1.5px/**/*/**/2)",
    ] {
        assert_eq!(
            parse_property("width", input).unwrap(),
            [(Property::Width, CssValue::Length(CssLength::Px(3.0)))],
            "{input}"
        );
    }
}

#[test]
fn comments_keep_tokens_apart_and_stay_opaque_inside_strings() {
    assert!(parse_property("color", "r/**/ed").is_err());
    assert!(parse_property("color", "rgb/**/(2 3 4)").is_err());
    assert!(parse_property("width", "1/**/px").is_err());
    assert!(parse_property("width", "var/**/(--unit)").is_err());
    assert_eq!(
        parse_property(
            "color",
            "/* first /* inside */ rgb(8, /*alpha?*/ 9, 10) /**/"
        )
        .unwrap(),
        [(
            Property::Color,
            CssValue::Color(CssColor::Literal(Color::rgb(8, 9, 10)))
        )]
    );
    assert_eq!(
        parse_property("font-family", r#""A/**/ B" /**/, Unquoted/**/Family"#).unwrap(),
        [(
            Property::FontFamily,
            CssValue::FontFamilies(
                [
                    CssFamily::Named("A/**/ B".into()),
                    CssFamily::Named("Unquoted Family".into()),
                ]
                .into(),
            ),
        )]
    );

    let raw = "/**/[/*unclosed(*/ var(/*x*/--name, 1/**/px)]/**/";
    assert_eq!(
        parse_property("--raw", raw).unwrap(),
        [(Property::Custom("--raw".into()), CssValue::Raw(raw.into()))]
    );
    let input = "/**/var(/*x*/--w/*y*/, calc(1px/**/+/**/2px))/**/";
    assert_eq!(
        parse_property("width", input).unwrap(),
        [(Property::Width, CssValue::Deferred(input.into()))]
    );
}

#[test]
fn close_keyword_spellings_suggest_a_supported_value() {
    assert!(
        parse_property("display", "flexx")
            .unwrap_err()
            .contains("did you mean 'flex'?")
    );
    assert!(
        parse_property("background-color", "redd")
            .unwrap_err()
            .contains("did you mean 'red'?")
    );
    assert!(parse_property("border-color", "rebeccapurple").is_ok());
    assert!(
        !parse_property("background-color", "rgb(nan 0 0)")
            .unwrap_err()
            .contains("did you mean")
    );
}
