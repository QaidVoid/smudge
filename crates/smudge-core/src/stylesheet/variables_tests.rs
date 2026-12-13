use super::{resolve, substitute};
use std::rc::Rc;

#[test]
fn cycles_cover_full_components_and_fallback_edges() {
    let source = [
        ("--a", "var(--b, red) var(--c, blue)"),
        ("--b", "var(--a, red)"),
        ("--c", "var(--b, blue)"),
        ("--d", "var(--a, green)"),
        ("--e", "var(--from-parent, var(--e))"),
    ]
    .map(|(n, v)| (n.into(), v.into()));
    let mut errors = 0;
    let values = resolve(
        &source,
        |_| Some(Rc::from("white")),
        |_, _| Ok(None),
        |_| None,
        |_, _| errors += 1,
    );
    assert_eq!(errors, 4);
    for name in ["--a", "--b", "--c", "--e"] {
        assert_eq!(values[name], None);
    }
    assert_eq!(
        values["--d"]
            .as_deref()
            .expect("the fixture has a supported CSS value")
            .trim(),
        "green"
    );
}

#[test]
fn keeps_token_boundaries_and_quoted_trivia() {
    let css = substitute(r#"v\61 r(--n)px "var(--no)" /** var(--no) */"#, |_| {
        Some("2".into())
    })
    .expect("the fixture has a supported CSS value");
    assert_eq!(css.trim(), r#"2/**/px "var(--no)""#);
    assert_eq!(
        substitute("var(--none,)", |_| None)
            .expect("the fixture has a supported CSS value")
            .trim(),
        ""
    );
    assert!(substitute("var(--none)", |_| None).is_err());
}

#[test]
fn invalid_typed_variable_is_masked_before_its_dependents() {
    let source = [("--accent", "nonsense"), ("--brand", "var(--accent, red)")]
        .map(|(n, v)| (n.into(), v.into()));
    let result = resolve(
        &source,
        |_| Some("blue".into()),
        |i, _| {
            if i == 0 {
                Err("expected a color")
            } else {
                Ok(None)
            }
        },
        |_| None,
        |_, _| {},
    );
    assert_eq!(result["--accent"], None);
    assert_eq!(result["--brand"].as_deref(), Some("red"));
}

#[test]
fn handles_css_wide_custom_values_where_declared() {
    let source = [
        ("--x", " /* comment */ Inherit"),
        ("--y", "UNSET"),
        ("--z", "initial"),
        ("--passed", "var(--x) var(--y) var(--z, 2px)"),
    ]
    .map(|(n, v)| (n.into(), v.into()));
    let values = resolve(
        &source,
        |n| match n {
            "--x" => Some("14px".into()),
            "--y" => Some("15px".into()),
            "--z" => Some("16px".into()),
            _ => None,
        },
        |_, _| Ok(None),
        |_| None,
        |_, reason| panic!("{reason}"),
    );
    assert_eq!(values["--z"], None);
    assert_eq!(
        super::super::value::space_values(
            values["--passed"]
                .as_ref()
                .expect("the fixture has a supported CSS value")
        )
        .expect("the fixture has a supported CSS value"),
        ["14px", "15px", "2px"]
    );
}

#[test]
fn rejected_values_do_not_starve_a_later_valid_one() {
    let big_prefix = "x".repeat(950_000);
    let huge = Rc::<str>::from(format!("{big_prefix} var(--missing)"));
    let mut source: Vec<_> = (0..10)
        .map(|i| (format!("--bad{i}").into(), huge.clone()))
        .collect();
    source.push(("--ok".into(), "green".into()));
    let mut errors = 0;
    let values = resolve(
        &source,
        |_| None,
        |_, _| Ok(None),
        |_| None,
        |_, _| errors += 1,
    );
    assert_eq!(errors, 10);
    assert_eq!(values["--ok"].as_deref(), Some("green"));
}

#[test]
fn variable_splices_preserve_actual_whitespace_requirements() {
    use super::super::value::{CssLength, length};

    for expression in ["calc(1px +var(--width))", "calc(var(--width)+ 1px)"] {
        let computed = substitute(expression, |_| Some("2px".into()))
            .expect("the fixture has a supported CSS value");
        let error = length(&computed, false, false, false).unwrap_err();
        assert!(error.contains("requires spaces"), "{error}: {computed}");
    }
    let computed = substitute("calc(1px + var(--width))", |_| Some("2px".into()))
        .expect("the fixture has a supported CSS value");
    assert_eq!(
        length(&computed, false, false, false),
        Ok(CssLength::Px(3.0))
    );
    let computed = substitute("var(--number)px", |_| Some("2".into()))
        .expect("the fixture has a supported CSS value");
    assert!(length(&computed, false, false, false).is_err());
}

#[test]
fn computes_long_chains_without_dependency_recursion() {
    let mut source: Vec<(Rc<str>, Rc<str>)> = (0..5000)
        .map(|n| {
            (
                format!("--t{n}").into(),
                if n == 0 {
                    Rc::from("x")
                } else {
                    format!("var(--t{})", n - 1).into()
                },
            )
        })
        .collect();
    source.reverse();
    let values = resolve(&source, |_| None, |_, _| Ok(None), |_| None, |_, _| {});
    assert_eq!(values["--t0"].as_deref(), Some("x"));
    assert_eq!(values["--t4999"].as_deref(), Some("x"));
}

#[test]
fn caps_exponential_expansion_and_substitutes_fallback() {
    let mut source: Vec<(Rc<str>, Rc<str>)> = (0..30)
        .map(|n| {
            (
                format!("--t{n}").into(),
                if n == 0 {
                    Rc::from("x")
                } else {
                    format!("var(--t{p}) var(--t{p})", p = n - 1).into()
                },
            )
        })
        .collect();
    source.push(("--valid".into(), "var(--t29, yes)".into()));
    let values = resolve(&source, |_| None, |_, _| Ok(None), |_| None, |_, _| {});
    assert!(values["--t29"].is_none());
    assert_eq!(values["--valid"].as_deref(), Some("yes"));
}

#[cfg(feature = "devtools")]
#[test]
fn exporting_a_computed_variable_recognizes_only_standalone_css_wide_keywords() {
    use crate::stylesheet::Stylesheet;

    for keyword in [" /*a*/ iNiTIal /**/", r"/*x*/ \69 nherit ", r"un\73 et/**/"] {
        assert!(
            Stylesheet::exported_custom_value_is_css_wide(keyword),
            "{keyword}"
        );
    }
    for ordinary in [
        "initial 1px",
        "in/**/herit",
        "unsettable",
        "'unset'",
        "",
        "var(--a)",
    ] {
        assert!(
            !Stylesheet::exported_custom_value_is_css_wide(ordinary),
            "{ordinary}"
        );
    }
}
