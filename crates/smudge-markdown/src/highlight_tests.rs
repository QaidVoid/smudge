use super::*;

#[test]
fn missing_or_unknown_language_keeps_plain_monospace_text() {
    for language in [None, Some(""), Some("not-a-language")] {
        assert_plain(Highlighter::new(language, &CodeSyntaxes::default()));
    }
}

#[cfg(not(feature = "syntax-highlighting"))]
#[test]
fn known_language_stays_plain_when_highlighting_is_disabled() {
    assert_plain(Highlighter::new(Some("rust"), &CodeSyntaxes::default()));
}

fn assert_plain(mut highlighter: Highlighter) {
    let text = "fn id() { let n = 42; } // 🦀";
    let spans = highlighter.line(0, text);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].text, text);
    assert!(spans[0].style.monospace);
    assert_eq!(spans[0].style.color, None);
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn all_six_scope_families_use_theme_tokens() {
    use ColorToken as C;
    for (scope, expected) in [
        ("storage.type.function.rust", C::CODE_KEYWORD),
        ("keyword.control.rust", C::CODE_KEYWORD),
        ("string.quoted.double.rust", C::CODE_STRING),
        ("comment.block.rust", C::CODE_COMMENT),
        ("entity.name.function.rust", C::CODE_FUNCTION),
        ("storage.type.rust", C::CODE_TYPE),
        ("constant.numeric.integer.rust", C::CODE_NUMBER),
    ] {
        assert_eq!(
            scope_token(&[Scope::new(scope).expect("fixture has a valid scope")]),
            Some(expected)
        );
    }
    let source = Scope::new("source.rust").expect("fixture has a valid scope");
    let comment = Scope::new("comment.block.rust").expect("fixture has a valid scope");
    let punctuation =
        Scope::new("punctuation.definition.comment").expect("fixture has a valid scope");
    assert_eq!(scope_token(&[source]), None);
    assert_eq!(
        scope_token(&[source, comment, punctuation]),
        Some(C::CODE_COMMENT)
    );

    let text = "fn greet() -> u32 { let s = \"🦀\"; 42 } // comment";
    let spans = Highlighter::new(Some("rS"), &CodeSyntaxes::default()).line(0, text);
    for (needle, token) in [
        ("fn", C::CODE_KEYWORD),
        ("greet", C::CODE_FUNCTION),
        ("u32", C::CODE_TYPE),
        ("🦀", C::CODE_STRING),
        ("42", C::CODE_NUMBER),
        ("// comment", C::CODE_COMMENT),
    ] {
        assert_color(&spans, text, needle, token);
    }
}

#[cfg(feature = "syntax-highlighting")]
fn assert_color(spans: &[Span], text: &str, needle: &str, token: ColorToken) {
    let start = text.find(needle).expect("fixture contains the token");
    let finish = start + needle.len();
    assert_eq!(
        spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<String>(),
        text
    );
    assert!(spans.iter().all(|span| span.style.monospace));
    let mut position = 0;
    for span in spans {
        let end = position + span.text.len();
        if position < finish && end > start {
            assert_eq!(
                span.style.color,
                Some(token.into()),
                "{needle:?} in {text:?}; {spans:?}"
            );
        }
        position = end;
    }
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn all_requested_languages_color_source() {
    use ColorToken as C;
    let number = C::CODE_NUMBER;
    for (lang, lines, needle, token) in [
        ("Rust", "fn id() -> u32 { 1024 }", "1024", number),
        ("Python", "def f():\n    return 42", "42", number),
        ("JavaScript", "const value = 42;", "42", number),
        (
            "TypeScript",
            "interface Value { n: number; }\nconst value: Value = { n: 42 };",
            "42",
            number,
        ),
        ("Go", "package main\nconst N = 42", "42", number),
        ("C", "int n = 42;", "42", number),
        ("C++", "constexpr int n = 42;", "42", number),
        ("Java", "class Demo { int n = 42; }", "42", number),
        ("JSON", "{\"n\": 42}", "42", number),
        ("YAML", "n: 42", "42", number),
        ("TOML", "[demo]\nn = 42", "42", number),
        ("Bash", "echo \"$HOME\"", "HOME", C::CODE_STRING),
        ("HTML", "<p title=\"demo\">text</p>", "demo", C::CODE_STRING),
        ("CSS", "p { width: 42px; }", "42", number),
        ("SQL", "SELECT 42;", "42", number),
        ("Markdown", "# heading", "heading", C::CODE_KEYWORD),
        (
            "Diff",
            "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new",
            "new",
            C::CODE_STRING,
        ),
        ("Ruby", "n = 42", "42", number),
        ("PHP", "<?php\n$n = 42;", "42", number),
        ("C#", "class Demo { int n = 42; }", "42", number),
        ("Kotlin", "fun f(): Int { return 42 }", "42", number),
        ("Swift", "let n: Int = 42", "42", number),
        ("Lua", "local n = 42", "42", number),
        (
            "Dockerfile",
            "FROM alpine:3.21\nRUN echo hello",
            "RUN",
            C::CODE_KEYWORD,
        ),
        ("Makefile", "all:\n\techo hi", "all", C::CODE_FUNCTION),
    ] {
        assert_fixture(lang, lines, needle, token);
    }
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn embedded_grammars_color_tokens() {
    use ColorToken as C;
    for (lang, lines, needle, token) in [
        (
            "html",
            "<script>const n = 42;</script>",
            "42",
            C::CODE_NUMBER,
        ),
        (
            "html",
            "<style>p { width: 42px; }</style>",
            "42",
            C::CODE_NUMBER,
        ),
        (
            "md",
            "<div>\n<span title=\"demo\">text</span>\n</div>",
            "demo",
            C::CODE_STRING,
        ),
    ] {
        assert_fixture(lang, lines, needle, token);
    }
}

#[cfg(feature = "syntax-highlighting")]
fn assert_fixture(lang: &str, lines: &str, needle: &str, token: ColorToken) {
    let mut highlighter = Highlighter::new(Some(lang), &CodeSyntaxes::default());
    let mut found = false;
    for (index, line) in lines.lines().enumerate() {
        let spans = highlighter.line(index, line);
        if line.contains(needle) {
            assert_color(&spans, line, needle, token);
            found = true;
        }
    }
    assert!(found, "test fixture for {lang} contains no {needle:?}");
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn append_and_suffix_replacement_resume_from_their_cached_line() {
    use ColorToken as C;
    let mut highlighter = Highlighter::new(Some("rust"), &CodeSyntaxes::default());
    highlighter.line(0, "/* comment starts");
    let prior = "still a comment";
    assert_color(&highlighter.line(1, prior), prior, prior, C::CODE_COMMENT);
    highlighter.line(2, "*/ let n = 7;");
    highlighter.line(3, "let n = 8;");

    HIGHLIGHTED_LINES.with(|count| count.set(0));
    let replacement = "continues 🦀";
    assert_color(
        &highlighter.line(2, replacement),
        replacement,
        replacement,
        C::CODE_COMMENT,
    );
    let gap = "let x = 100;";
    assert_eq!(highlighter.line(4, gap)[0].style.color, None);
    let continuation = "then the comment ends */ let n = 42;";
    let spans = highlighter.line(3, continuation);
    assert_color(&spans, continuation, "comment ends", C::CODE_COMMENT);
    assert_color(&spans, continuation, "42", C::CODE_NUMBER);
    let append = "let n = 43;";
    assert_color(&highlighter.line(4, append), append, "43", C::CODE_NUMBER);
    HIGHLIGHTED_LINES.with(|count| assert_eq!(count.get(), 3));
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn physical_line_end_closes_line_comments_but_not_multiline_strings() {
    use ColorToken as C;
    let mut highlighter = Highlighter::new(Some("python"), &CodeSyntaxes::default());
    let comment = "# line comment 42";
    assert_color(
        &highlighter.line(0, comment),
        comment,
        "42",
        C::CODE_COMMENT,
    );
    let next = "n = 42";
    assert_color(&highlighter.line(1, next), next, "42", C::CODE_NUMBER);
    highlighter.line(2, "s = \"\"\"start");
    assert_eq!(highlighter.line(3, "")[0].text, "");
    let body = "é\0🦀";
    assert_color(&highlighter.line(4, body), body, body, C::CODE_STRING);
    highlighter.line(5, "end\"\"\"");
    assert_color(&highlighter.line(6, next), next, "42", C::CODE_NUMBER);
}

#[cfg(feature = "syntax-highlighting")]
fn stack(scopes: &str) -> Vec<Scope> {
    scopes
        .split_whitespace()
        .map(|scope| Scope::new(scope).expect("fixture has a valid scope"))
        .collect()
}

#[cfg(feature = "syntax-highlighting")]
fn colored(color: ColorToken) -> CodeStyle {
    CodeStyle {
        color: Some(color.into()),
        ..CodeStyle::default()
    }
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn the_more_specific_selector_wins_whatever_the_rule_order() {
    use ColorToken as C;
    let string = stack("source.rust string.quoted.double.rust");
    for theme in [
        CodeTheme::new()
            .rule("string", colored(C::CODE_STRING))
            .and_then(|theme| theme.rule("string.quoted.double", colored(C::CODE_TYPE))),
        CodeTheme::new()
            .rule("string.quoted.double", colored(C::CODE_TYPE))
            .and_then(|theme| theme.rule("string", colored(C::CODE_STRING))),
    ] {
        let theme = theme.expect("fixture selectors parse");
        assert_eq!(theme.resolve(&string).color, Some(C::CODE_TYPE.into()));
    }
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn the_later_of_two_identical_selectors_wins() {
    use ColorToken as C;
    let theme = CodeTheme::new()
        .rule("keyword", colored(C::CODE_KEYWORD))
        .and_then(|theme| theme.rule("keyword", colored(C::CODE_NUMBER)))
        .expect("fixture selectors parse");
    let keyword = stack("source.rust keyword.control.rust");
    assert_eq!(theme.resolve(&keyword).color, Some(C::CODE_NUMBER.into()));
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn an_excluded_scope_is_left_to_other_rules() {
    use ColorToken as C;
    let theme = CodeTheme::new()
        .rule("source", colored(C::CODE_TYPE))
        .and_then(|theme| theme.rule("comment - comment.block", colored(C::CODE_COMMENT)))
        .expect("fixture selectors parse");
    let line = stack("source.rust comment.line.double-slash.rust");
    let block = stack("source.rust comment.block.rust");
    assert_eq!(theme.resolve(&line).color, Some(C::CODE_COMMENT.into()));
    assert_eq!(theme.resolve(&block).color, Some(C::CODE_TYPE.into()));
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn a_property_the_winning_rule_leaves_unset_comes_from_another_rule() {
    use ColorToken as C;
    use smudge_text::FontWeight;
    let theme = CodeTheme::new()
        .rule(
            "entity.name",
            CodeStyle {
                weight: Some(FontWeight::BOLD),
                ..CodeStyle::default()
            },
        )
        .and_then(|theme| theme.rule("entity.name.function", colored(C::CODE_FUNCTION)))
        .expect("fixture selectors parse");
    let spans = Highlighter::new(
        Some("rust"),
        &CodeSyntaxes {
            set: None,
            theme: Some(Arc::new(theme)),
        },
    )
    .line(0, "fn greet() {}");
    let name = spans
        .iter()
        .find(|span| span.text == "greet")
        .expect("the function name is its own span");
    assert_eq!(name.style.color, Some(C::CODE_FUNCTION.into()));
    assert_eq!(name.style.weight, Some(FontWeight::BOLD));
    assert!(spans.iter().all(|span| span.style.monospace));
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn an_empty_theme_highlights_nothing() {
    let syntaxes = CodeSyntaxes {
        set: None,
        theme: Some(Arc::new(CodeTheme::new())),
    };
    let text = "fn id() { let n = 42; } /* note */";
    let spans = Highlighter::new(Some("rust"), &syntaxes).line(0, text);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].text, text);
    assert_eq!(spans[0].style.color, None);
    assert_eq!(spans[0].style.weight, None);
    assert!(!spans[0].style.italic);
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn a_selector_that_does_not_parse_is_rejected() {
    let error = CodeTheme::new()
        .rule("a.b.c.d.e.f.g.h.i", CodeStyle::default())
        .expect_err("a scope has at most eight atoms");
    assert!(error.to_string().contains("a.b.c.d.e.f.g.h.i"));
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn spans_split_where_only_the_weight_or_slant_changes() {
    use smudge_text::FontWeight;
    let theme = CodeTheme::new()
        .rule(
            "entity.name.function",
            CodeStyle {
                weight: Some(FontWeight::BOLD),
                ..CodeStyle::default()
            },
        )
        .and_then(|theme| {
            theme.rule(
                "constant.numeric",
                CodeStyle {
                    italic: Some(true),
                    ..CodeStyle::default()
                },
            )
        })
        .expect("fixture selectors parse");
    let syntaxes = CodeSyntaxes {
        set: None,
        theme: Some(Arc::new(theme)),
    };
    let spans = Highlighter::new(Some("rust"), &syntaxes).line(0, "fn greet() { 42 }");
    let texts: Vec<_> = spans.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(texts, ["fn ", "greet", "() { ", "42", " }"]);
    assert_eq!(spans[1].style.weight, Some(FontWeight::BOLD));
    assert!(spans[3].style.italic);
}

/// The built-in code token the bundled theme colors `scopes` with.
#[cfg(feature = "syntax-highlighting")]
fn scope_token(scopes: &[Scope]) -> Option<ColorToken> {
    match CodeTheme::bundled().resolve(scopes).color {
        Some(ColorValue::Token(token)) => Some(token),
        _ => None,
    }
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn an_empty_selector_sets_a_default_that_other_rules_override() {
    use ColorToken as C;
    let theme = CodeTheme::new()
        .rule("comment", colored(C::CODE_COMMENT))
        .and_then(|theme| theme.rule("", colored(C::CODE_TYPE)))
        .expect("the fixture selectors parse");
    assert_eq!(
        theme.resolve(&stack("source.rust")).color,
        Some(C::CODE_TYPE.into())
    );
    assert_eq!(
        theme.resolve(&stack("source.rust comment.line")).color,
        Some(C::CODE_COMMENT.into())
    );
}

/// Lines that open and close what goes on over the end of a line.
#[cfg(feature = "syntax-highlighting")]
fn code_line() -> impl proptest::strategy::Strategy<Value = &'static str> {
    use proptest::prelude::*;
    prop_oneof![
        Just("let a = 1;"),
        Just("/* open"),
        Just("*/ fn f() {}"),
        Just("\""),
        Just("r#\"raw"),
        Just("\"# }"),
        Just("struct S<T> {"),
        Just(""),
        Just("// \u{e9}\u{1f600} done"),
    ]
}

#[cfg(feature = "syntax-highlighting")]
proptest::proptest! {
    #[test]
    fn edited_lines_have_the_colors_of_a_text_read_from_the_top(
        initial in proptest::collection::vec(code_line(), 1..12),
        edits in proptest::collection::vec(
            (0usize..12, 0usize..4, proptest::collection::vec(code_line(), 0..4), 0usize..16),
            1..8,
        ),
    ) {
        let syntaxes = CodeSyntaxes::default();
        let mut text = initial;
        let mut edited = LineColors::new("rust", &syntaxes).expect("a Rust grammar");
        edited.replace(0, 0, text.len());
        for (first, removed, new, seen) in edits {
            let first = first.min(text.len());
            let end = (first + removed).min(text.len());
            edited.replace(first, end - first, new.len());
            text.splice(first..end, new);

            let mut fresh = LineColors::new("rust", &syntaxes).expect("a Rust grammar");
            fresh.replace(0, 0, text.len());
            for line in 0..seen.min(text.len()) {
                let read = |line: usize| text[line].to_owned();
                let colors = edited.line(line, read).clone();
                proptest::prop_assert_eq!(&colors, fresh.line(line, read), "line {} of {:?}", line, &text);
            }
        }
    }
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn an_edit_reads_lines_until_the_parser_is_where_it_was() {
    let mut text = vec![String::from("let n = 1; // one"); 1000];
    let mut colors = LineColors::new("rust", &CodeSyntaxes::default()).expect("a Rust grammar");
    colors.replace(0, 0, text.len());
    let read_all = |colors: &mut LineColors, text: &[String]| {
        let before = HIGHLIGHTED_LINES.with(std::cell::Cell::get);
        for line in 0..text.len() {
            colors.line(line, |line| text[line].clone());
        }
        HIGHLIGHTED_LINES.with(std::cell::Cell::get) - before
    };
    assert_eq!(read_all(&mut colors, &text), 1000);

    text[2] = String::from("let nn = 1;");
    colors.replace(2, 1, 1);
    assert!(read_all(&mut colors, &text) <= 2, "the state is as before");

    text.insert(2, String::new());
    colors.replace(2, 0, 1);
    assert!(read_all(&mut colors, &text) <= 2);

    text[1] = String::from("/*");
    text[500] = String::from("*/");
    colors.replace(500, 1, 1);
    colors.replace(1, 1, 1);
    let read = read_all(&mut colors, &text);
    assert!((499..=503).contains(&read), "{read} lines");
}
