use crate::stylesheet::Stylesheet;

#[test]
fn exported_properties_match_the_complete_ordered_list_of_decoded_names_and_raw_values() {
    let sheet = Stylesheet::parse(
        "theme.css",
        r#":root { --brand\21 ink: "red; --accent: blue"; --gap: 2px/**/ 4px; --empty: ; }"#,
    );
    let expected = [
        ("brand!ink", r#""red; --accent: blue""#),
        ("gap", "2px/**/ 4px"),
        ("empty", ""),
    ];
    assert!(sheet.matches_root_custom_properties(expected));
    assert!(!sheet.matches_root_custom_properties(expected[..2].iter().copied()));
    assert!(!sheet.matches_root_custom_properties(expected.into_iter().chain([("extra", "0")])));
    assert!(!sheet.matches_root_custom_properties(expected.into_iter().rev()));
    assert!(!sheet.matches_root_custom_properties([expected[0], ("gap", "2px 4px"), expected[2]]));
    assert!(!sheet.matches_root_custom_properties([
        expected[0],
        ("--gap", expected[1].1),
        expected[2]
    ]));
}

#[test]
fn an_exported_value_cannot_add_another_declaration() {
    for value in ["red; --accent: blue", "red; color: blue"] {
        let sheet = Stylesheet::parse("theme.css", &format!(":root {{ --z: {value}; }}"));
        assert!(sheet.diagnostics().is_empty(), "{value}");
        assert!(
            !sheet.matches_root_custom_properties([("z", value)]),
            "{value}"
        );
        assert!(
            !sheet.matches_root_custom_properties([("z", "red")]),
            "{value}"
        );
    }
}

#[test]
fn a_priority_flag_cannot_replace_part_of_an_exported_value() {
    let sheet = Stylesheet::parse("theme.css", ":root { --z: red !important; }");
    assert!(sheet.diagnostics().is_empty());
    assert!(!sheet.matches_root_custom_properties([("z", "red")]));
    assert!(!sheet.matches_root_custom_properties([("z", "red !important")]));
}

#[test]
fn an_export_requires_one_unconditional_root_rule_with_no_parse_errors() {
    for css in [
        ".tile { --x: red }",
        ":root:hover { --x: red }",
        ":root:root { --x: red }",
        "panel :root { --x: red }",
        ":root, .tile { --x: red }",
        "@media (prefers-color-scheme: dark) { :root { --x: red } }",
        ":root { --x: red } :root { --x: red }",
        ":root { --x: red; unknown: value }",
        ":root { --x: red; color: blue }",
    ] {
        let sheet = Stylesheet::parse("theme.css", css);
        assert!(
            !sheet.matches_root_custom_properties([("x", "red")]),
            "{css}"
        );
    }
}

#[test]
fn only_a_parsed_css_declaration_matches_an_exported_literal() {
    use crate::geometry::Color;
    use crate::theme::ColorToken;

    let expected = [("text", "#000000ff")];
    let sheet = Stylesheet::parse("theme.css", ":root { --text: #000000ff; }");
    assert!(sheet.matches_root_custom_properties(expected));
    let builder = Stylesheet::new().tokens(|tokens| {
        tokens.color(ColorToken::TEXT, Color::BLACK);
    });
    assert!(!builder.matches_root_custom_properties(expected));
}
