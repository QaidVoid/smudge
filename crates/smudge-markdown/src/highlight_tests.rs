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
