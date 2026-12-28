use std::rc::Rc;

use smudge_core::geometry::Color;
use smudge_core::style::WritingDirection;

use super::{LayoutKey, Lookup, MAX_BYTES, MAX_TEXT, SharedLayout, SharedLayouts, cost};
use crate::style::TextStyle;
use crate::system::TextSystem;

fn key<'a>(text: &'a str, style: &'a TextStyle) -> LayoutKey<'a> {
    LayoutKey {
        text,
        style,
        direction: WritingDirection::LeftToRight,
        max_lines: None,
    }
}

/// Shared layouts with one for `key` at font generation 1.
fn with_one(key: LayoutKey<'_>) -> (SharedLayouts, SharedLayout) {
    TextSystem::bundled_only().install();
    let mut layouts = SharedLayouts::default();
    assert!(matches!(layouts.find(key, 1), Lookup::New));
    assert!(matches!(layouts.find(key, 1), Lookup::Repeats));
    let shared = SharedLayout::new(key);
    layouts.insert(key, shared.clone());
    (layouts, shared)
}

fn finds(layouts: &mut SharedLayouts, key: LayoutKey<'_>) -> bool {
    matches!(layouts.find(key, 1), Lookup::Found(_))
}

#[test]
fn a_text_finds_the_layout_of_an_equal_one_in_another_color() {
    let style = TextStyle::default();
    let (mut layouts, shared) = with_one(key("cell", &style));
    let red = TextStyle {
        color: Color::rgb(200, 0, 0).into(),
        ..style.clone()
    };
    let Lookup::Found(found) = layouts.find(key("cell", &red), 1) else {
        panic!("the color is not part of the layout");
    };
    assert!(Rc::ptr_eq(&found.layout, &shared.layout));
}

#[test]
fn a_text_that_differs_in_anything_the_lines_depend_on_finds_nothing() {
    let style = TextStyle::default();
    let one = key("cell", &style);
    let styles = [
        TextStyle {
            family: parley::FontFamily::named("Noto Sans Mono"),
            ..style.clone()
        },
        TextStyle {
            size: style.size + 1.0,
            ..style.clone()
        },
        TextStyle {
            weight: parley::FontWeight::BOLD,
            ..style.clone()
        },
        TextStyle {
            italic: true,
            ..style.clone()
        },
        TextStyle {
            line_height: style.line_height + 0.1,
            ..style.clone()
        },
    ];
    let mut others: Vec<_> = styles.iter().map(|style| key("cell", style)).collect();
    others.push(key("cells", &style));
    others.push(LayoutKey {
        direction: WritingDirection::RightToLeft,
        ..one
    });
    others.push(LayoutKey {
        max_lines: Some(1),
        ..one
    });
    for (index, other) in others.into_iter().enumerate() {
        let (mut layouts, shared) = with_one(one);
        assert!(!finds(&mut layouts, other), "difference {index}");
        layouts.insert(one, shared);
        let hash = layouts.hash(one);
        assert!(
            !matches!(layouts.find_hashed(hash, other, 1), Lookup::Found(_)),
            "difference {index} with the same hash"
        );
        assert!(finds(&mut layouts, one));
    }
}

#[test]
fn a_change_of_the_fonts_drops_every_layout() {
    let style = TextStyle::default();
    let one = key("cell", &style);
    let (mut layouts, _) = with_one(one);
    assert!(!matches!(layouts.find(one, 2), Lookup::Found(_)));
    assert!(!finds(&mut layouts, one));
}

#[test]
fn a_long_text_is_never_shared() {
    let style = TextStyle::default();
    let long = "a".repeat(MAX_TEXT + 1);
    let mut layouts = SharedLayouts::default();
    for _ in 0..3 {
        assert!(matches!(layouts.find(key(&long, &style), 1), Lookup::New));
    }
}

#[test]
fn the_layouts_stay_within_their_bytes_and_keep_what_is_in_use() {
    let style = TextStyle::default();
    let used = key("used", &style);
    let (mut layouts, shared) = with_one(used);
    let unused = key("unused", &style);
    layouts.insert(unused, shared.clone());
    for index in 0..1000 {
        let text = format!("{index:0width$}", width = 1 + index % MAX_TEXT);
        layouts.insert(key(&text, &style), shared.clone());
        let entries = layouts.newer.values().chain(layouts.older.values());
        let bytes: usize = entries.map(|entry| cost(&entry.text)).sum();
        assert!(bytes <= MAX_BYTES, "{bytes}");
        assert!(finds(&mut layouts, used));
    }
    assert!(!finds(&mut layouts, unused));
}
