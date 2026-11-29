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
fn resolving_a_standalone_image() {
    use smudge::image::{load_image, load_image_bytes};
    use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

    let source = MarkdownSource::new();
    source.push("![Weekly totals](chart)");
    let options = MarkdownOptions::default().images(|destination| match destination {
        "chart" => load_image("assets/totals.png"),
        _ => load_image_bytes(Vec::new()),
    });
    let view = markdown(&source, options);
}
