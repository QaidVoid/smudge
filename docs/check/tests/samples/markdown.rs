//! Mirrors docs/guide/markdown.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_imports)]

#[test]
fn showing() {
    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};
    use smudge::prelude::*;

    let reply = MarkdownSource::new();
    let following = RwSignal::new(true);
    let view = markdown(
        &reply,
        MarkdownOptions::default()
            .follow_end(following)
            .on_link(|destination| println!("open {destination}")),
    )
    .height(px(480.0));

    reply.push("# Answer\n\nThe build ");
    reply.push("**passed**.\n");
}

#[test]
fn rendering_tasks_strikethrough_tables_and_inline_code() {
    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

    let source = MarkdownSource::new();
    source.push(
        "- [ ] Review the draft\n\
         - [x] Finish the ~~old~~ `current` version\n\n\
         | Left | Center | Right |\n\
         | :--- | :---: | ---: |\n\
         | Draft | Ready | Done |\n",
    );
    let view = markdown(&source, MarkdownOptions::default());
}

#[test]
fn code_block_headers() {
    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

    let source = MarkdownSource::new();
    source.push("```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n");
    let view = markdown(&source, MarkdownOptions::default().code_header(true));
}

#[test]
fn link_hints() {
    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

    let source = MarkdownSource::new();
    source.push("Read [the guide](https://example.com/guide) first.\n");
    let options = MarkdownOptions::default()
        .on_link(|destination| println!("open {destination}"))
        .link_hints(true);
    let view = markdown(&source, options);
}

#[test]
fn resolving_images() {
    use smudge::image::{load_image, load_image_bytes};
    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

    let source = MarkdownSource::new();
    source.push("![Weekly totals](chart)\n\nSales rose ![up](arrow) this week.");
    let options = MarkdownOptions::default().images(|destination| match destination {
        "chart" => load_image("assets/totals.png"),
        "arrow" => load_image("assets/arrow.png"),
        _ => load_image_bytes(Vec::new()),
    });
    let view = markdown(&source, options);
}

#[test]
fn markdown_inside_a_row() {
    use std::rc::Rc;

    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown_blocks};
    use smudge::prelude::*;

    let reply = MarkdownSource::new();
    reply.push("**Done.** Three tests passed.");
    let shown = reply.clone();
    let transcript = move || {
        let messages: RwSignal<Rc<[(u64, MarkdownSource)]>> =
            RwSignal::new(Rc::from([(1, shown.clone())]));
        virtual_list_keyed(
            move || messages.get(),
            |(id, _)| *id,
            64.0,
            |(_, source)| markdown_blocks(source, MarkdownOptions::default()),
        )
        .height(px(480.0))
        .follow_end(RwSignal::new(true))
    };

    reply.push("\n\nThe reply keeps growing.");
}

#[test]
fn streaming_code() {
    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};
    use smudge::prelude::*;

    let reply = MarkdownSource::new();
    reply.push("```rust\nlet value");
    let view = markdown(&reply, MarkdownOptions::default()).height(px(480.0));

    reply.push(" = 42;\n");
    reply.push("\nprintln!(\"{value}\");\n");
    reply.push("```\n");
}

#[test]
fn highlighted_code() {
    use smudge::markdown::code_view;
    use smudge::prelude::px;

    let _view = code_view("fn main() { println!(\"hello\"); }\n", "rust")
        .wrap(true)
        .height(px(240.0));
}

#[test]
fn your_own_grammars() {
    use smudge::markdown::syntect::dumps::from_dump_file;
    use smudge::markdown::syntect::parsing::SyntaxSet;
    use smudge::markdown::{code_view, provide_code_syntaxes};
    use smudge::prelude::px;

    let build = || {
        if let Ok(syntaxes) = from_dump_file::<SyntaxSet, _>("grammars.packdump") {
            provide_code_syntaxes(syntaxes);
        }
        code_view("fn main() {}\n", "rust").height(px(240.0))
    };
}

#[test]
fn your_own_code_colors() {
    use smudge::markdown::{CodeStyle, CodeTheme, InvalidSelector, code_view, provide_code_theme};
    use smudge::prelude::*;

    const PARAMETER: ColorToken = ColorToken("code_parameter");

    let palette = smudge::core::stylesheet::Stylesheet::new()
        .tokens(|t| { t.color(PARAMETER, Color::rgb(140, 70, 0)); })
        .tokens_for(ColorScheme::Dark, |t| { t.color(PARAMETER, Color::rgb(240, 170, 90)); });

    let build = || -> Result<_, InvalidSelector> {
        let theme = CodeTheme::bundled().rule(
            "variable.parameter",
            CodeStyle {
                color: Some(PARAMETER.into()),
                italic: Some(true),
                ..CodeStyle::default()
            },
        )?;
        provide_code_theme(theme);
        Ok(code_view("fn id(n: u32) -> u32 { n }\n", "rust").height(px(240.0)))
    };
}

#[test]
fn editing_code() {
    use smudge::markdown::code_editor;
    use smudge::prelude::*;
    use smudge::text::CaretRange;

    let source = RwSignal::new(String::from("fn main() {\n    run();\n}\n"));
    let selection = RwSignal::new(CaretRange::at(0));

    let editor = code_editor(source, "rust")
        .indent_width(4)
        .into_area()
        .selection(selection)
        .accessible_label("Source of main.rs")
        .height(px(320.0));
}

#[test]
fn unified_diffs() {
    use smudge::markdown::{diff_view, diff_view_from_unified};
    use smudge::prelude::px;

    let _comparison = diff_view("let count = 1;\n", "let count = 2;\n")
        .language("rust")
        .height(px(240.0));

    let patch = "--- a/main.rs\n+++ b/main.rs\n@@ -1 +1 @@\n-let count = 1;\n+let count = 2;\n";
    let _review = diff_view_from_unified(patch)
        .expect("the example contains a complete hunk")
        .wrap(true)
        .height(px(240.0));
}

#[test]
fn footnotes() {
    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

    let source = MarkdownSource::new();
    source.push(
        "The build passed[^ci] after the fix[^fix].\n\n\
         [^fix]: The cache key now includes the target.\n\
         [^ci]: Every platform ran.\n",
    );
    let view = markdown(&source, MarkdownOptions::default());
}

#[test]
fn math() {
    use smudge::image::load_image;
    use smudge::markdown::{MarkdownOptions, MarkdownSource, MathImage, MathStyle, markdown};

    let source = MarkdownSource::new();
    source.push("A circle of radius $r$ has area\n\n$$\n\\pi r^2\n$$\n");
    let options = MarkdownOptions::default().math(|tex, style| {
        let folder = match style {
            MathStyle::Inline => "inline",
            MathStyle::Display => "display",
        };
        Some(MathImage {
            image: load_image(format!("math/{folder}/{}.png", tex.trim())),
            depth: 4.0,
        })
    });
    let view = markdown(&source, options);
}
