use proptest::prelude::*;

use super::{Rule, Stylesheet, TEXT_LIMIT};

fn stylesheet_fixture(input: &str) -> String {
    let sheet = Stylesheet::parse("valid.css", input);
    assert!(
        sheet.diagnostics().is_empty(),
        "{}",
        sheet
            .diagnostics()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
    tree_dump(&sheet.0.rules)
}

fn tree_dump(rules: &[Rule]) -> String {
    use std::fmt::Write;

    let mut out = String::new();
    for rule in rules {
        for selector in &*rule.selectors {
            writeln!(out, "{selector:?}").unwrap();
        }
        if !rule.media.is_empty() {
            writeln!(out, "  media: {:?}", rule.media).unwrap();
        }
        for declaration in &rule.declarations {
            writeln!(
                out,
                "  {:?}: {:?}{}",
                declaration.property,
                declaration.value,
                if declaration.important {
                    " !important"
                } else {
                    ""
                }
            )
            .unwrap();
        }
    }
    out
}

#[test]
fn parses_the_supported_selector_and_value_corpus() {
    let tree = stylesheet_fixture(
        r#"
/* Shared defaults */
:root, * {
  --accent: var(--brand, #145896);
  --blob: { one: [alpha]; two: "not !important"; };
  color: var(--accent);
  opacity: .65;
  border-dash: 2px 3px;
}
button.primary:hover:active, panel .target:drop-target {
  background: #369a;
  border: 2px solid rgb(17, 68, 153);
  border-width: 1px 2px 3px 4px;
  border-color: rgba(0, 128, 220, 0.5);
  border-style: solid;
  border-dash: none;
  border-top-width: 1px;
  border-right-width: 2px;
  border-bottom-width: 3px;
  border-left-width: 4px;
  border-radius: 1px 2px 3px 4px;
  border-top-left-radius: 5px;
  border-top-right-radius: 6px;
  border-bottom-right-radius: 7px;
  border-bottom-left-radius: 8px;
  box-shadow: 1px 2px 4px #0008;
  padding: 1px 2px 3px 4px;
  padding-top: 1em;
  padding-right: 3%;
  padding-bottom: 0;
  padding-left: calc((2px + 3px) * 2);
  margin: 2px 4px;
  margin-top: 1px;
  margin-right: 2px;
  margin-bottom: 3px;
  margin-left: 4px;
  gap: 6px 7px;
  row-gap: 8px;
  column-gap: 9px;
  min-width: 10px;
  min-height: 4em;
  font-family: "Open Sans", serif, 'Noto\20 Sans';
  font-size: 1.2em;
  font-weight: 800;
  font-style: italic;
  line-height: 1.3;
  text-decoration: underline;
  text-decoration-line: none;
  transition: spring(300 24 1);
  &.quiet:invalid:focus-visible:disabled {
    color: hsl(214 77% 53% / 90%);
    transition: spring(snappy);
  }
  card > label::link { color: AccentColor; }
  &::selection { background-color: color-mix(in oklab, #1234 20%, currentColor); }
  &::placeholder { color: initial; }
}
.check:checked, .check:indeterminate, tab:selected, menu:expanded {
  display: flex;
  flex-direction: row;
  flex-wrap: wrap;
  flex-grow: 2;
  flex-shrink: 0;
  flex-basis: 20%;
  align-items: center;
  align-self: stretch;
  justify-content: space-between;
  position: absolute;
  inset: 0 2px 3px 4px;
  top: 5px;
  right: 6%;
  bottom: 7px;
  left: 8px;
  width: calc(1px + 6px / 3);
  height: auto;
  max-width: 100%;
  max-height: 100px;
  overflow: clip;
  font-style: normal;
}
@media (prefers-color-scheme: dark) and (prefers-reduced-motion: no-preference),
       (prefers-contrast: more) {
  grid {
    display: grid;
    grid-template-columns: 14px 1fr auto minmax(min-content, 2fr);
    grid-template-rows: max-content auto;
    grid-column: span 2;
    grid-row: span 3;
    color: contrast-color(AccentColor);
    background-color: oklab(.6 .05 -.09);
  }
  panel { display: block; color: oklch(.62 .15 250 / .8) !important; }
  text { color: color-mix(in srgb-linear, transparent, AccentColorText 60%); }
  named { color: color-mix(in srgb, rebeccapurple, currentColor); }
  another { color: hsla(204, 80%, 50%, 20%); border-style: none; }
}
"#,
    );
    insta::assert_snapshot!(tree);
}

#[test]
fn drops_bad_rules_and_values_with_source_coordinates_and_hints() {
    let sheet = Stylesheet::parse(
        "theme.css",
        r#"@import "system.css";
bad[attribute] { color: red; }
@unknown { * { color: red; } }
panel {
  backgound-color: red;
  width: 10px;
  color: hsl(blue);
  display: none;
  direction: rtl;
  box-shadow: inset 1px 2px 0 inset;
  border-style: dashed;
  inset: calc(2% + 1px);
  opacity: .5 !incorrect;
  color: rgb(12;
  background-color: #246;
}
panel::link label { color: red; }
@media (prefers-color-scheme: sepia) { panel { color: red } }
"#,
    );
    assert!(
        sheet
            .0
            .rules
            .iter()
            .any(|rule| !rule.declarations.is_empty())
    );
    let notes = sheet
        .diagnostics()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    insta::assert_snapshot!(notes);
}

#[test]
fn loads_imports_at_their_position_and_recovers_from_cycles_and_read_errors() {
    let mut calls = Vec::new();
    let sheet = Stylesheet::parse_with_imports(
        "root",
        r#"@import 'child\2e css'; @import "absent"; root { width: 1px; }"#,
        &mut |from, path| {
            calls.push((from.to_owned(), path.to_owned()));
            match path {
                "child.css" => Ok((
                    "child".into(),
                    r#"@import 'parent'; child { color: blue; }"#.into(),
                )),
                "parent" => Ok(("root".into(), "never { color: red; }".into())),
                _ => Err("not readable".into()),
            }
        },
    );
    assert_eq!(
        calls,
        [
            ("root".to_string(), "child.css".to_string()),
            ("child".into(), "parent".into()),
            ("root".into(), "absent".into()),
        ]
    );
    assert_eq!(sheet.0.rules.len(), 2);
    assert_eq!(sheet.0.rules[0].declarations[0].source.as_ref(), "child");
    assert_eq!(sheet.0.rules[1].declarations[0].source.as_ref(), "root");
    assert_eq!(sheet.diagnostics().len(), 2);
    assert!(
        sheet.diagnostics()[0]
            .to_string()
            .contains("child:1:1: import cycle")
    );
    assert!(sheet.diagnostics()[1].to_string().contains("not readable"));
}

#[test]
fn embedded_and_loaded_defaults_order_only_the_complete_utf8_prefix() {
    static CSS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let mut css = String::from("tile { opacity: 1; }");
        css.extend(std::iter::repeat_n(' ', TEXT_LIMIT - 1 - css.len()));
        css.push('é');
        css
    });
    let loaded = Stylesheet::parse("cap.css", &CSS);
    let embedded = Stylesheet::parse_default("cap.css", &CSS);
    let expected = [("cap.css", &CSS[..TEXT_LIMIT - 1])];
    assert!(loaded.0.sources().eq(expected));
    assert!(embedded.0.sources().eq(expected));
    assert_eq!(loaded.diagnostics().len(), 1);
    assert!(loaded.diagnostics()[0].message.contains("text limit"));
    assert_eq!(embedded.diagnostics(), loaded.diagnostics());
    assert_eq!(embedded.0.rules, loaded.0.rules);
}

#[test]
fn diagnoses_each_limit_without_discarding_preceding_complete_rules() {
    let early = "first { color: red; }";
    let value = format!(
        "{early}.large {{ width: calc({}1px{}); }}",
        "(".repeat(32),
        ")".repeat(32)
    );
    let nested = format!("{early}{}color: red;{}", "x { ".repeat(33), "}".repeat(33));
    let volume = format!("{early}{}a {{ color: blue; }}", " ".repeat(TEXT_LIMIT));
    for (text, sought) in [
        (value, "value nesting"),
        (nested, "rule nesting"),
        (volume, "text limit"),
    ] {
        let sheet = Stylesheet::parse("limit", &text);
        assert_eq!(sheet.0.rules.len(), 1, "{sought}");
        assert!(
            sheet
                .diagnostics()
                .iter()
                .any(|d| d.message.contains(sought)),
            "{sought}"
        );
    }
    let mut index = 0;
    let sheet = Stylesheet::parse_with_imports("root", "@import 'next';", &mut |_, _| {
        index += 1;
        Ok((index.to_string(), "@import 'next';".to_owned()))
    });
    assert_eq!(index, 8);
    assert!(sheet.diagnostics()[0].message.contains("import nesting"));
}

#[test]
fn comments_preserve_unicode_columns_and_line_breaks() {
    let sheet = Stylesheet::parse(
        "loc",
        "/*🙂*/ label { colur: red; }\r\n/*x*/label{color:nonsense;}\r*{opacity:oh}",
    );
    let positions = sheet
        .diagnostics()
        .iter()
        .map(|d| (d.line, d.column))
        .collect::<Vec<_>>();
    assert_eq!(positions, [(1, 15), (2, 18), (3, 11)]);
}

#[test]
fn broken_rules_do_not_apply_and_do_not_hide_prior_complete_rules() {
    let sheet = Stylesheet::parse("input", "first { color: red; } second { color: blue;");
    assert_eq!(sheet.0.rules.len(), 1);
    assert!(sheet.diagnostics()[0].message.contains("unclosed"));
}

#[test]
fn near_miss_at_rule_reports_the_supported_spelling_and_keeps_later_rules() {
    let sheet = Stylesheet::parse(
        "app",
        "@meda (prefers-contrast: more) { * { color: red } } p { color: blue }",
    );
    assert_eq!(sheet.0.rules.len(), 1);
    assert!(
        sheet.diagnostics()[0]
            .message
            .contains("did you mean '@media'?")
    );
}

#[test]
fn selector_and_media_comments_preserve_token_boundaries_during_document_parse() {
    let sheet = Stylesheet::parse(
        "app",
        "@media (prefers-contrast/**/:more) { button/**/.primary { color: red; } }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    assert_eq!(sheet.0.rules.len(), 1);
    let selector = &sheet.0.rules[0].selectors[0];
    assert_eq!(selector.compounds.len(), 1);
    assert_eq!(selector.compounds[0].name.as_deref(), Some("button"));
    assert_eq!(selector.compounds[0].classes[0].as_ref(), "primary");
}

proptest! {
    #[test]
    fn arbitrary_text_stays_bounded(text in ".{0,512}") {
        let sheet = Stylesheet::parse("generated", &text);
        prop_assert!(sheet.0.rules.len() <= text.len());
        prop_assert!(sheet.diagnostics().len() <= text.len().saturating_mul(3).saturating_add(1));
    }

    #[test]
    fn normalized_generated_styles_parse_to_the_same_rules(
        class in "[a-z]{1,12}",
        size in 0u16..1024,
        red in any::<u8>(),
        green in any::<u8>(),
        blue in any::<u8>(),
    ) {
        let human = format!(".{class} {{ padding: {size}px; color: rgb({red} {green} {blue}); }}");
        let printed = format!(".{class}{{ padding: {size}px; color: #{red:02x}{green:02x}{blue:02x}; }}");
        prop_assert_eq!(stylesheet_fixture(&human), stylesheet_fixture(&printed));
    }
}

#[test]
fn escaped_custom_property_names_do_not_move_the_separator_or_break_raw_blocks() {
    let sheet = Stylesheet::parse(
        "app",
        r#"pane { --a\:b: red; \2d -foo: { x: y; }; color: var(--a\:b); }"#,
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let declarations = &sheet.0.rules[0].declarations;
    assert_eq!(declarations.len(), 3);
    assert_eq!(declarations[0].property.name(), "--a:b");
    assert_eq!(declarations[1].property.name(), "--foo");
}

#[test]
fn a_discarded_rule_does_not_swallow_later_rules_after_a_lone_cr_or_form_feed() {
    for line_break in ['\r', '\u{c}'] {
        let css = format!(
            "@not-a-rule {{ p {{ font-family: 'bad{line_break} /* }} */ }} }} p {{ color: red; }}"
        );
        let sheet = Stylesheet::parse("app", &css);
        assert_eq!(
            sheet.0.rules.len(),
            1,
            "later rule lost after {line_break:?}"
        );
        assert_eq!(sheet.diagnostics().len(), 1);
    }
}

#[test]
fn malformed_openers_cannot_overflow_the_skip_depth() {
    let css = format!(
        "stable {{ color: blue; }}{}bad) {{{}",
        "panel { ".repeat(32),
        "{".repeat(230)
    );
    let sheet = Stylesheet::parse("app", &css);
    assert_eq!(sheet.0.rules.len(), 1);
    assert!(
        sheet
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("rule nesting"))
    );
}

#[test]
fn nonbreaking_spaces_remain_part_of_names_and_at_keywords() {
    let sheet = Stylesheet::parse(
        "app",
        "\u{a0}.notice { color: red } @media\u{a0}(prefers-contrast: more) { banner { color: blue } }",
    );
    assert_eq!(sheet.0.rules.len(), 1);
    assert_eq!(
        sheet.0.rules[0].selectors[0].compounds[0].name.as_deref(),
        Some("\u{a0}")
    );
    assert!(
        sheet.diagnostics()[0]
            .message
            .contains("unsupported at-rule")
    );
}

#[test]
fn a_dashed_type_name_at_rule_level_is_not_a_custom_declaration() {
    let sheet = Stylesheet::parse(
        "app",
        "--notice:hover { color: red } @media (prefers-contrast: more) { --panel:active { color: red } }",
    );
    assert_eq!(sheet.0.rules.len(), 2, "{:?}", sheet.diagnostics());
    assert!(sheet.diagnostics().is_empty());
    assert_eq!(
        sheet.0.rules[0].selectors[0].compounds[0].name.as_deref(),
        Some("--notice")
    );
}

#[test]
fn arithmetic_whitespace_and_value_advice_survive_document_tokenization() {
    let sheet = Stylesheet::parse(
        "app",
        "p { width: calc(1px/**/+/**/2px); height: calc(1px /* a */ + /* b */ 2px); display: flexx; color: redd; }",
    );
    let names: Vec<_> = sheet.0.rules[0]
        .declarations
        .iter()
        .map(|entry| entry.property.name())
        .collect();
    assert_eq!(names, ["height"]);
    let messages = sheet
        .diagnostics()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(messages.contains("did you mean 'flex'?"), "{messages}");
    assert!(messages.contains("did you mean 'red'?"), "{messages}");
}

#[test]
fn selector_expansion_exhaustion_stops_the_sheet_without_retrying_later_rules() {
    let parents = (0..96)
        .map(|id| format!(".p{id}"))
        .collect::<Vec<_>>()
        .join(",");
    let css = format!(
        "first {{ color: red; }} {parents} {{ & & & {{ color: blue; }} }} last {{ color: green; }}"
    );
    let sheet = Stylesheet::parse("app", &css);
    assert_eq!(sheet.0.rules.len(), 1);
    assert!(
        sheet
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("selector expansion exceeds"))
    );
}

#[test]
fn malformed_custom_values_do_not_swallow_the_next_qualified_rule() {
    for unfinished in ["[abc", "calc(1px"] {
        let sheet = Stylesheet::parse(
            "app",
            &format!("p {{ --broken: {unfinished} }} q {{ color: blue; }}"),
        );
        assert_eq!(sheet.0.rules.len(), 1, "lost q after {unfinished}");
        assert_eq!(
            sheet.0.rules[0].selectors[0].compounds[0].name.as_deref(),
            Some("q")
        );
        assert_eq!(sheet.diagnostics().len(), 1);
    }
}

#[test]
fn semicolons_inside_balanced_custom_components_stay_in_the_value() {
    let sheet = Stylesheet::parse("app", "pane { --x: some(a; b); --y: [a; b]; color: red; }");
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let declarations = &sheet.0.rules[0].declarations;
    assert_eq!(declarations.len(), 3);
    assert_eq!(declarations[0].property.name(), "--x");
    assert_eq!(declarations[1].property.name(), "--y");
}

#[test]
fn nested_media_rules_share_the_outside_query_instead_of_copying_it() {
    let outside = std::iter::repeat_n("(prefers-contrast:more)", 128)
        .collect::<Vec<_>>()
        .join(",");
    let inside = "@media (prefers-color-scheme:light) { p { color: red } }".repeat(128);
    let sheet = Stylesheet::parse("app", &format!("@media {outside} {{ {inside} }}"));
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    assert_eq!(sheet.0.rules.len(), 128);
    let first_query = sheet.0.rules[0].media[0].as_ptr();
    assert!(
        sheet
            .0
            .rules
            .iter()
            .all(|rule| rule.media[0].as_ptr() == first_query)
    );
}

#[test]
fn deferred_var_fallback_keeps_balanced_raw_component_groups() {
    let sheet = Stylesheet::parse(
        "app",
        r#"pane { color: var(--x, { fallback: item; }); background: v\61 r(--x, [a; b]); }"#,
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let declarations = &sheet.0.rules[0].declarations;
    assert_eq!(declarations.len(), 2);
    assert!(
        declarations
            .iter()
            .all(|entry| matches!(entry.value, super::CssValue::Deferred(_)))
    );
}

#[test]
fn rejected_nested_selectors_charge_the_sheet_work_budget() {
    let parents = (0..500)
        .map(|id| format!(".p{id}::selection"))
        .collect::<Vec<_>>()
        .join(",");
    let children = ".x{}".repeat(1000);
    let css = format!("first {{ color: red }} {parents} {{ {children} }} last {{ color: green }}");
    let sheet = Stylesheet::parse("app", &css);
    assert_eq!(sheet.0.rules.len(), 1);
    assert!(
        sheet
            .diagnostics()
            .last()
            .is_some_and(|d| d.message.contains("selector expansion exceeds"))
    );
}

#[test]
fn rejected_subject_parts_charge_parent_specificity_lookup() {
    let parents = (0..1024)
        .map(|id| format!(".p{id}::selection"))
        .collect::<Vec<_>>()
        .join(",");
    let children = "&::link{}".repeat(1800);
    let css =
        format!("first {{ color: red; }} {parents} {{ {children} }} last {{ color: green; }}");
    let sheet = Stylesheet::parse("app", &css);
    assert_eq!(sheet.0.rules.len(), 1);
    assert!(
        sheet
            .diagnostics()
            .last()
            .is_some_and(|d| d.message.contains("selector expansion exceeds"))
    );
}
