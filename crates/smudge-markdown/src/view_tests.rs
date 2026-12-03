use std::cell::Cell;
use std::rc::Rc;

use smudge_core::reactive::{Owner, RenderEffect, flush, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;

use super::{CodeLines, MarkdownOptions, markdown_blocks};
use crate::model::{CodeText, LINE_READS};
use crate::source::MarkdownSource;

#[test]
fn appending_to_a_long_code_block_reads_a_constant_number_of_lines() {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    let mut text = String::from("```\n");
    for line in 0..2_000 {
        text.push_str(&format!("let line_{line} = {line};\n"));
    }
    source.push(&text);
    let shown = source.clone();
    let mut harness = Harness::new(400.0, 240.0, 1.0, move || {
        panel().column().child(
            markdown_blocks(&shown, MarkdownOptions::default())
                .width(pct(100.0))
                .height(px(240.0)),
        )
    });
    harness.frame();
    harness.settle();
    for push in ["let tail", " = 1;\nlet next = 2;\n"] {
        LINE_READS.set(0);
        source.push(push);
        harness.frame();
        let reads = LINE_READS.get();
        assert!(reads <= 4, "a push read {reads} lines");
    }
}

#[test]
fn code_lines_streamed_after_mount_are_disposed_with_their_block() {
    let block = Owner::new();
    let mut lines = CodeLines {
        owner: Some(block.clone()),
        ..CodeLines::default()
    };
    let code = CodeText::from("first\n");
    lines.update(Some(code.clone()));
    code.append("second\n");
    lines.update(Some(code));
    let streamed = lines.texts[1].clone();
    let observer = Owner::new();
    let runs = Rc::new(Cell::new(0));
    let counted = Rc::clone(&runs);
    observer.with(|| {
        RenderEffect::new(move || {
            streamed.with(|_| counted.set(counted.get() + 1));
        })
    });
    block.cleanup();
    lines.texts[1].set(String::from("changed"));
    flush();
    assert_eq!(runs.get(), 1, "a disposed line still notified its reader");
}
