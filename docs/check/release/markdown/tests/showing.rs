//! Holds the first sample of docs/guide/markdown.md exactly as the page
//! shows it, reindented one level.
#![allow(unused_variables)]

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
