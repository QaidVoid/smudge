//! Headless tests for keys offered to an application before field editing.

use smudge_core::theme::ColorScheme;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::input::{Handled, InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;

use crate::{TextAreaExt, TextSystem, text_area};

#[test]
fn plain_enter_is_intercepted_and_shift_enter_keeps_normal_handling() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let calls = Rc::new(Cell::new(0));
    let bubbled = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let parent = Rc::clone(&bubbled);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        let mut sends = 0;
        panel()
            .on_key(move |event| {
                if event.pressed && event.key == Key::Enter {
                    parent.set(parent.get() + 1);
                }
                Handled::No
            })
            .child(
                text_area(value.clone())
                    .width(px(240.0))
                    .height(px(100.0))
                    .autofocus()
                    .on_key_first(move |event| {
                        if event.pressed && event.key == Key::Enter && !event.modifiers.shift {
                            sends += 1;
                            counted.set(sends);
                            Handled::Yes
                        } else {
                            Handled::No
                        }
                    }),
            )
    });
    harness.frame();
    harness.type_text("draft");

    harness.press_key(Key::Enter);
    assert_eq!(value.get(), "draft");
    assert_eq!(calls.get(), 1);
    assert_eq!(bubbled.get(), 0);

    harness.press_key_with(
        Key::Enter,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.type_text("next");
    assert_eq!(value.get(), "draft\nnext");
    assert_eq!(calls.get(), 1);
    assert_eq!(bubbled.get(), 0);
}

#[test]
fn intercepted_down_preserves_the_caret_and_does_not_bubble() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let calls = Rc::new(Cell::new(0));
    let bubbled = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let parent = Rc::clone(&bubbled);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        panel()
            .on_key(move |event| {
                if event.pressed && event.key == Key::ArrowDown {
                    parent.set(parent.get() + 1);
                }
                Handled::No
            })
            .child(
                text_area(value.clone())
                    .width(px(240.0))
                    .height(px(100.0))
                    .autofocus()
                    .on_key_first(move |event| {
                        if event.pressed && event.key == Key::ArrowDown {
                            counted.set(counted.get() + 1);
                            Handled::Yes
                        } else {
                            Handled::No
                        }
                    }),
            )
    });
    harness.frame();
    harness.type_text("aa");
    harness.press_key(Key::Enter);
    harness.type_text("bb");
    harness.press_key(Key::ArrowUp);
    harness.press_key(Key::ArrowDown);
    harness.type_text("X");

    assert_eq!(value.get(), "aaX\nbb");
    assert_eq!(calls.get(), 1);
    assert_eq!(bubbled.get(), 0);
}

#[test]
fn declining_a_key_preserves_typing_and_unhandled_bubbling() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let bubbled = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&seen);
    let parent = Rc::clone(&bubbled);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        panel()
            .on_key(move |event| {
                if event.pressed {
                    parent.borrow_mut().push(event.key.clone());
                }
                Handled::No
            })
            .child(
                text_area(value.clone())
                    .autofocus()
                    .on_key_first(move |event| {
                        if event.pressed {
                            recorded.borrow_mut().push(event.key.clone());
                        }
                        Handled::No
                    }),
            )
    });
    harness.frame();
    harness.type_text("ab");
    harness.press_key(Key::ArrowLeft);
    harness.type_text("X");
    harness.press_key(Key::Escape);

    assert_eq!(value.get(), "aXb");
    assert_eq!(
        *seen.borrow(),
        vec![
            Key::Character(String::from("a")),
            Key::Character(String::from("b")),
            Key::ArrowLeft,
            Key::Character(String::from("X")),
            Key::Escape,
        ]
    );
    assert_eq!(*bubbled.borrow(), vec![Key::Escape]);
}

#[test]
fn composition_skips_the_hook_and_commit_restores_it() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let calls = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .autofocus()
            .on_key_first(move |_event| {
                counted.set(counted.get() + 1);
                Handled::Yes
            })
    });
    harness.frame();
    harness.event(InputEvent::ImePreedit {
        text: String::from("候"),
        cursor: Some((3, 3)),
    });
    harness.frame();
    assert_eq!(value.get(), "");

    let enter = KeyEvent {
        key: Key::Enter,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    };
    harness.event(InputEvent::Key(KeyEvent {
        pressed: false,
        ..enter.clone()
    }));
    assert_eq!(calls.get(), 0);
    harness.event(InputEvent::Key(enter.clone()));
    assert_eq!(calls.get(), 0);
    assert_eq!(value.get(), "\n");

    harness.event(InputEvent::ImePreedit {
        text: String::new(),
        cursor: None,
    });
    harness.event(InputEvent::ImeCommit {
        text: String::from("候"),
    });
    harness.frame();
    let committed = value.get();
    assert_eq!(committed, "\n候");
    harness.event(InputEvent::Key(enter));
    assert_eq!(calls.get(), 1);
    assert_eq!(value.get(), committed);
}

#[test]
fn releases_and_repeats_reach_the_hook_before_default_handling() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let bubbled = Rc::new(Cell::new(0));
    let recorded = Rc::clone(&seen);
    let parent = Rc::clone(&bubbled);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        panel()
            .on_key(move |_event| {
                parent.set(parent.get() + 1);
                Handled::No
            })
            .child(
                text_area(value.clone())
                    .autofocus()
                    .on_key_first(move |event| {
                        recorded.borrow_mut().push(event.clone());
                        Handled::Yes
                    }),
            )
    });
    harness.frame();
    let press = KeyEvent {
        key: Key::Enter,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    };
    let events = [
        press.clone(),
        KeyEvent {
            repeat: true,
            ..press.clone()
        },
        KeyEvent {
            pressed: false,
            ..press
        },
    ];
    for event in &events {
        harness.event(InputEvent::Key(event.clone()));
    }
    harness.frame();

    assert_eq!(*seen.borrow(), events);
    assert_eq!(value.get(), "");
    assert_eq!(bubbled.get(), 0);
}

#[test]
fn the_hook_can_read_owner_context_and_write_a_signal() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let calls = RwSignal::new(0_u32);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        provide_context(calls.clone());
        text_area(value.clone()).autofocus().on_key_first(|event| {
            let count = use_context::<RwSignal<u32>>()
                .expect("the field's owner inherits its build context");
            if event.pressed {
                count.update(|count| *count += 1);
            }
            Handled::Yes
        })
    });
    harness.frame();
    harness.press_key(Key::Enter);
    harness.press_key(Key::Enter);

    assert_eq!(calls.get(), 2);
    assert_eq!(value.get(), "");
}

#[test]
fn remount_uses_only_the_newest_callback() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let old_calls = Rc::new(Cell::new(0));
    let new_calls = Rc::new(Cell::new(0));
    let old = Rc::clone(&old_calls);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .autofocus()
            .on_key_first(move |event| {
                if event.pressed {
                    old.set(old.get() + 1);
                }
                Handled::Yes
            })
    });
    harness.frame();
    harness.press_key(Key::Enter);
    assert_eq!(old_calls.get(), 1);

    let old = Rc::clone(&old_calls);
    let new = Rc::clone(&new_calls);
    harness.app().remount(|| {
        text_area(value.clone())
            .autofocus()
            .on_key_first(move |event| {
                if event.pressed {
                    old.set(old.get() + 1);
                }
                Handled::No
            })
            .on_key_first(move |event| {
                if event.pressed {
                    new.set(new.get() + 1);
                }
                Handled::Yes
            })
    });
    harness.frame();
    harness.press_key(Key::Enter);
    harness.press_key(Key::Enter);

    assert_eq!(old_calls.get(), 1);
    assert_eq!(new_calls.get(), 2);
    assert_eq!(value.get(), "");
}

#[test]
fn outside_value_and_selection_land_together_before_paint() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("old draft"));
    let selection = RwSignal::new(crate::CaretRange::at(0));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
    });
    harness.frame();
    for selection_first in [false, true] {
        if selection_first {
            selection.set(crate::CaretRange::at(2));
            value.set(String::from("second draft"));
        } else {
            value.set(String::from("first draft"));
            selection.set(crate::CaretRange::at(2));
        }
        harness.frame();
        assert_eq!(selection.get(), crate::CaretRange::at(2));
        harness.type_text("X");
        assert_eq!(
            value.get(),
            if selection_first {
                "seXcond draft"
            } else {
                "fiXrst draft"
            }
        );
    }
}

#[test]
fn typing_and_shift_left_publish_directed_selection_and_external_moves_apply() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let selection = RwSignal::new(crate::CaretRange::at(0));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
    });
    harness.frame();
    harness.type_text("abc");
    harness.frame();
    assert_eq!(
        selection.get(),
        crate::CaretRange::with_affinity(3, 3, smudge_core::semantics::TextAffinity::Upstream)
    );
    harness.press_key_with(
        Key::ArrowLeft,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.frame();
    assert_eq!(selection.get(), crate::CaretRange::new(3, 2));
    selection.set(crate::CaretRange::at(1));
    harness.frame();
    harness.type_text("X");
    harness.frame();
    assert_eq!(value.get(), "aXbc");
    assert_eq!(
        selection.get(),
        crate::CaretRange::with_affinity(2, 2, smudge_core::semantics::TextAffinity::Upstream)
    );
    assert!(!harness.woken());
}

#[test]
fn multibyte_selection_clamps_both_ends_and_preserves_direction() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("aé中\nz"));
    let selection = RwSignal::new(crate::CaretRange::new(usize::MAX, 2));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
    });
    harness.frame();
    assert_eq!(selection.get(), crate::CaretRange::new(8, 1));
    harness.type_text("X");
    harness.frame();
    assert_eq!(value.get(), "aX");
    assert_eq!(
        selection.get(),
        crate::CaretRange::with_affinity(2, 2, smudge_core::semantics::TextAffinity::Upstream)
    );
    let editor = crate::Editor::new(RwSignal::new(String::new()));
    editor.set_text("aé中\nz");
    editor.set_caret_range(crate::CaretRange::new(5, 2));
    assert_eq!(editor.caret_range(), crate::CaretRange::new(3, 1));
    assert_eq!(editor.selected_text().as_deref(), Some("é"));
    editor.insert("Q");
    assert_eq!(editor.text(), "aQ中\nz");
}

/// Reads shared glyph runs without accessing the editing widget's state.
fn area_glyph_handles(harness: &mut Harness) -> Vec<Arc<smudge_core::paint::GlyphRun>> {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            smudge_core::paint::DisplayItem::Op(smudge_core::paint::PaintOp::Glyphs(run)) => {
                Some(Arc::clone(run))
            }
            _ => None,
        })
        .collect()
}

/// Reads glyph paint operations without accessing the editing widget's state.
fn area_glyphs(harness: &mut Harness) -> Vec<smudge_core::paint::GlyphRun> {
    area_glyph_handles(harness)
        .into_iter()
        .map(|run| run.as_ref().clone())
        .collect()
}

#[test]
fn highlights_partition_glyphs_and_theme_changes_only_repaint() {
    use smudge_core::geometry::Color;
    use smudge_core::theme::{ColorToken, Theme};
    TextSystem::bundled_only().install();
    let calls = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let value = RwSignal::new(String::from("ab cd"));
    let mut plain = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone()).text_color(Color::BLACK)
    });
    let mut highlighted = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .text_color(Color::BLACK)
            .highlights(move |_| {
                counted.set(counted.get() + 1);
                vec![(0..2, ColorToken::ACCENT.into())]
            })
    });
    plain.frame();
    highlighted.frame();
    let original = area_glyphs(&mut plain);
    let expected = original
        .iter()
        .flat_map(|run| run.glyphs.iter())
        .collect::<Vec<_>>();
    for (scheme, theme) in [
        (ColorScheme::Light, Theme::light()),
        (ColorScheme::Dark, Theme::dark()),
        (ColorScheme::Light, Theme::light()),
    ] {
        let accent = theme.color(ColorToken::ACCENT);
        highlighted.app().set_color_scheme(Some(scheme));
        highlighted.frame();
        assert!(!highlighted.app().stats().layout_ran);
        let runs = area_glyphs(&mut highlighted);
        let actual = runs
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
        let colors = runs
            .iter()
            .flat_map(|run| std::iter::repeat_n(run.color, run.glyphs.len()))
            .collect::<Vec<_>>();
        assert_eq!(
            colors,
            vec![accent, accent, Color::BLACK, Color::BLACK, Color::BLACK]
        );
    }
    assert_eq!(calls.get(), 1);
}

#[test]
fn unordered_overlapping_highlights_clamp_and_later_ranges_win() {
    use smudge_core::geometry::Color;
    TextSystem::bundled_only().install();
    let red = Color::rgb(200, 0, 0);
    let blue = Color::rgb(0, 0, 200);
    let green = Color::rgb(0, 200, 0);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(RwSignal::new(String::from("aé中z"))).highlights(move |_| {
            vec![
                (3..usize::MAX, green.into()),
                (0..5, red.into()),
                (2..4, blue.into()),
                (8..9, blue.into()),
            ]
        })
    });
    harness.frame();
    let runs = area_glyphs(&mut harness);
    let colors = runs
        .iter()
        .flat_map(|run| std::iter::repeat_n(run.color, run.glyphs.len()))
        .collect::<Vec<_>>();
    assert_eq!(colors, vec![red, blue, green, green]);
}

#[test]
fn changed_highlights_invalidate_cached_paragraph_colors() {
    use smudge_core::geometry::Color;
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("a\ncat"));
    let red = Color::rgb(200, 0, 0);
    let blue = Color::rgb(0, 0, 200);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(RwSignal::new(crate::CaretRange::new(0, 1)))
            .autofocus()
            .highlights(move |text| {
                vec![(
                    2..text.len(),
                    if text.starts_with('a') { red } else { blue }.into(),
                )]
            })
    });
    harness.frame();
    assert_eq!(area_glyphs(&mut harness).last().unwrap().color, red);
    harness.type_text("b");
    harness.frame();
    assert_eq!(area_glyphs(&mut harness).last().unwrap().color, blue);
}

#[test]
fn highlight_partition_preserves_wrapped_bidi_and_ligature_glyphs() {
    use smudge_core::geometry::Color;
    TextSystem::bundled_only().install();
    let highlight = Color::rgb(200, 0, 0);
    let value = RwSignal::new(String::from(
        "אבג\noffice a\u{301} אבג العربية\nsecond office line wraps here",
    ));
    let mut plain = Harness::new(100.0, 180.0, 1.0, || {
        text_area(value.clone()).text_color(Color::BLACK)
    });
    let mut highlighted = Harness::new(100.0, 180.0, 1.0, || {
        text_area(value.clone())
            .text_color(Color::BLACK)
            .highlights(move |text| vec![(2..text.len() - 2, highlight.into())])
    });
    plain.frame();
    highlighted.frame();
    let flatten = |runs: Vec<smudge_core::paint::GlyphRun>| {
        runs.into_iter()
            .flat_map(|run| {
                run.glyphs
                    .into_iter()
                    .map(move |glyph| (run.font.id, glyph.id, glyph.x, glyph.y, run.color))
            })
            .collect::<Vec<_>>()
    };
    let mut expected = flatten(area_glyphs(&mut plain));
    assert!(expected.len() > 5);
    for glyph in &mut expected {
        glyph.4 = highlight;
    }
    expected[2].4 = Color::BLACK;
    let end = expected.len();
    expected[end - 2].4 = Color::BLACK;
    expected[end - 1].4 = Color::BLACK;
    assert_eq!(flatten(area_glyphs(&mut highlighted)), expected);
}

#[test]
fn selection_binding_preserves_preedit_until_an_external_move() {
    use smudge_core::geometry::Color;
    TextSystem::bundled_only().install();
    let preedit_color = Color::rgb(200, 0, 0);
    let value = RwSignal::new(String::from("ab"));
    let selection = RwSignal::new(crate::CaretRange::at(1));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
            .text_color(Color::BLACK)
            .highlights(move |text| {
                text.match_indices('候')
                    .map(|(start, word)| (start..start + word.len(), preedit_color.into()))
                    .collect()
            })
    });
    harness.frame();
    harness.event(InputEvent::ImePreedit {
        text: String::from("候"),
        cursor: Some((3, 3)),
    });
    harness.frame();
    assert_eq!(value.get(), "ab");
    assert_eq!(selection.get(), crate::CaretRange::at(4));
    let colors = area_glyphs(&mut harness)
        .into_iter()
        .flat_map(|run| std::iter::repeat_n(run.color, run.glyphs.len()))
        .collect::<Vec<_>>();
    assert_eq!(colors, vec![Color::BLACK, preedit_color, Color::BLACK]);
    harness.frame();
    harness.event(InputEvent::ImeCommit {
        text: String::from("候"),
    });
    harness.frame();
    assert_eq!(value.get(), "a候b");
    selection.set(crate::CaretRange::at(1));
    harness.frame();
    harness.event(InputEvent::ImePreedit {
        text: String::from("x"),
        cursor: Some((1, 1)),
    });
    harness.frame();
    selection.set(crate::CaretRange::at(0));
    harness.frame();
    harness.type_text("Q");
    harness.frame();
    assert_eq!(value.get(), "Qa候b");
}

#[test]
fn a_repeated_external_selection_write_ends_composition_once() {
    use crate::{CaretRange, TextDocument, text_area_document};

    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("ab"));
    let document = RwSignal::new(TextDocument::from("ab"));
    for bind_document in [false, true] {
        let selection = RwSignal::new(CaretRange::at(1));
        let mut harness = Harness::new(240.0, 120.0, 1.0, || {
            if bind_document {
                text_area_document(document.clone())
            } else {
                text_area(value.clone())
            }
            .selection(selection.clone())
            .autofocus()
        });
        let glyphs = |harness: &mut Harness| {
            area_glyphs(harness)
                .iter()
                .map(|run| run.glyphs.len())
                .sum::<usize>()
        };
        harness.frame();
        harness.event(InputEvent::ImePreedit {
            text: String::from("候"),
            cursor: Some((3, 3)),
        });
        harness.frame();
        assert_eq!(selection.get(), CaretRange::at(4));
        let published = selection.write_revision().unwrap();
        for _ in 0..3 {
            harness.frame();
        }
        assert_eq!(selection.write_revision(), Some(published));
        assert_eq!(glyphs(&mut harness), 3, "the preedit still shows");

        selection.set(CaretRange::at(4));
        harness.frame();
        assert_eq!(
            selection.get(),
            CaretRange::with_affinity(2, 2, smudge_core::semantics::TextAffinity::Upstream)
        );
        assert_eq!(glyphs(&mut harness), 2, "the preedit is gone");
        for _ in 0..3 {
            harness.frame();
        }
        assert_eq!(
            selection.write_revision(),
            Some(published + 2),
            "one request and one correction"
        );
        harness.type_text("Q");
        harness.frame();
        if bind_document {
            assert_eq!(document.get().to_string(), "abQ");
        } else {
            assert_eq!(value.get(), "abQ");
        }
    }
}

#[test]
fn repeating_the_published_selection_while_typing_keeps_one_undo_step() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let selection = RwSignal::new(crate::CaretRange::at(0));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
    });
    harness.frame();
    for letter in ["a", "b"] {
        harness.type_text(letter);
        harness.frame();
        selection.set(selection.get());
        harness.frame();
    }
    assert_eq!(value.get(), "ab");
    harness.press_key_with(
        Key::Character(String::from("z")),
        Modifiers {
            control: cfg!(not(target_os = "macos")),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        },
    );
    harness.frame();
    assert_eq!(value.get(), "");
}

#[test]
fn a_disposed_selection_signal_leaves_composition_running() {
    use smudge_core::reactive::Owner;
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("ab"));
    let owner = Owner::root();
    let selection = owner.with(|| RwSignal::new(crate::CaretRange::at(1)));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
    });
    harness.frame();
    let compose = |harness: &mut Harness, text: &str| {
        harness.event(InputEvent::ImePreedit {
            text: String::from(text),
            cursor: Some((1, 1)),
        });
        harness.frame();
        area_glyphs(harness)
            .iter()
            .map(|run| run.glyphs.len())
            .sum::<usize>()
    };
    assert_eq!(compose(&mut harness, "x"), 3);
    owner.cleanup();
    assert_eq!(compose(&mut harness, "y"), 3);
}

#[test]
fn a_selection_write_made_while_the_area_publishes_ends_composition() {
    use smudge_core::reactive::{self, Owner, RenderEffect};
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("ab"));
    let selection = RwSignal::new(crate::CaretRange::at(1));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
    });
    harness.frame();
    let armed = Rc::new(Cell::new(true));
    let owner = Owner::root();
    owner.set_wake_callback({
        let (armed, selection) = (Rc::clone(&armed), selection.clone());
        move || {
            if armed.replace(false) {
                selection.set(selection.read(|range| *range));
            }
        }
    });
    let _reader = owner.with(|| {
        let selection = selection.clone();
        RenderEffect::new(move || selection.get())
    });
    reactive::flush();
    harness.event(InputEvent::ImePreedit {
        text: String::from("候"),
        cursor: Some((3, 3)),
    });
    harness.frame();
    harness.frame();
    assert!(!armed.get());
    assert_eq!(selection.get().caret, 2);
}

#[test]
fn composition_selection_requests_clamp_to_new_text_in_either_write_order() {
    use crate::{CaretRange, TextDocument, text_area_document};

    TextSystem::bundled_only().install();
    for (bind_document, selection_first) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        for (request, expected) in [
            (CaretRange::at(4), CaretRange::at(2)),
            (CaretRange::new(4, 1), CaretRange::new(2, 0)),
        ] {
            let value = RwSignal::new(String::from("ab"));
            let document = RwSignal::new(TextDocument::from("ab"));
            let selection = RwSignal::new(CaretRange::at(1));
            let mut harness = Harness::new(240.0, 120.0, 1.0, || {
                if bind_document {
                    text_area_document(document.clone())
                } else {
                    text_area(value.clone())
                }
                .selection(selection.clone())
                .autofocus()
            });
            harness.frame();
            harness.event(InputEvent::ImePreedit {
                text: String::from("候"),
                cursor: Some((3, 3)),
            });
            harness.frame();
            assert_eq!(selection.get(), CaretRange::at(4));
            if selection_first {
                selection.set(request);
            }
            if bind_document {
                document.set(TextDocument::from("é候"));
            } else {
                value.set(String::from("é候"));
            }
            if !selection_first {
                selection.set(request);
            }
            harness.frame();
            assert_eq!(selection.get(), expected);
            let settled = selection.write_revision();
            harness.frame();
            assert_eq!(selection.write_revision(), settled);
        }
    }
}

#[test]
fn highlights_follow_byte_offsets_when_an_earlier_paragraph_grows() {
    use smudge_core::geometry::Color;
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("a\nbcde"));
    let selection = RwSignal::new(crate::CaretRange::at(0));
    let red = Color::rgb(200, 0, 0);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
            .highlights(move |_| vec![(4..5, red.into())])
    });
    harness.frame();
    let colored_id = |runs: Vec<smudge_core::paint::GlyphRun>| {
        runs.into_iter()
            .filter(|run| run.color == red)
            .flat_map(|run| run.glyphs.into_iter().map(|glyph| glyph.id))
            .collect::<Vec<_>>()
    };
    let before = colored_id(area_glyphs(&mut harness));
    harness.type_text("X");
    harness.frame();
    assert_eq!(value.get(), "Xa\nbcde");
    let after = colored_id(area_glyphs(&mut harness));
    assert_eq!(before.len(), 1);
    assert_eq!(after.len(), 1);
    assert_ne!(before, after);
    let editor = crate::Editor::new(RwSignal::new(String::new()));
    editor.set_text("c");
    let expected = editor.glyph_runs_at(smudge_core::geometry::Point::default(), red);
    assert_eq!(after[0], expected[0].glyphs[0].id);
}

#[test]
fn editing_one_highlighted_paragraph_reuses_other_paragraph_runs() {
    use smudge_core::geometry::Color;
    use smudge_core::theme::{ColorToken, Theme};
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("/a\n/b\n/c"));
    let selection = RwSignal::new(crate::CaretRange::at(2));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
            .text_color(Color::BLACK)
            .highlights(|text| {
                let mut start = 0;
                text.split('\n')
                    .map(|paragraph| {
                        let range = start..start + paragraph.len();
                        start += paragraph.len() + 1;
                        (range, ColorToken::ACCENT.into())
                    })
                    .collect()
            })
    });
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.frame();
    let before = area_glyph_handles(&mut harness);
    assert_eq!(before.len(), 3);
    harness.type_text("x");
    harness.frame();
    assert_eq!(value.get(), "/ax\n/b\n/c");
    let after = area_glyph_handles(&mut harness);
    assert_eq!(after.len(), 3);
    assert!(!Arc::ptr_eq(&before[0], &after[0]));
    for index in 1..3 {
        assert!(Arc::ptr_eq(&before[index], &after[index]));
    }
    let dark = Theme::dark();
    let accent = dark.color(ColorToken::ACCENT);
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.frame();
    assert!(!harness.app().stats().layout_ran);
    let themed = area_glyph_handles(&mut harness);
    assert_eq!(themed.len(), 3);
    for (previous, current) in after.iter().zip(&themed) {
        assert!(!Arc::ptr_eq(previous, current));
        assert_eq!(current.color, accent);
    }
}

#[test]
fn undo_and_redo_publish_restored_directed_selection_without_replaying_requests() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::new());
    let selection = RwSignal::new(crate::CaretRange::at(0));
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .selection(selection.clone())
            .autofocus()
    });
    harness.frame();
    harness.type_text("abcd");
    harness.frame();
    harness.press_key_with(
        Key::ArrowLeft,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.frame();
    let directed = crate::CaretRange::new(4, 3);
    assert_eq!(selection.get(), directed);
    harness.type_text("X");
    harness.frame();
    assert_eq!(value.get(), "abcX");
    harness.press_key(Key::Home);
    harness.frame();
    assert_eq!(selection.get(), crate::CaretRange::at(0));
    let command = Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character(String::from("z")), command);
    harness.frame();
    assert_eq!(value.get(), "abcd");
    assert_eq!(selection.get(), directed);
    for _ in 0..2 {
        harness.frame();
        assert_eq!(selection.get(), directed);
    }
    harness.press_key_with(
        Key::Character(String::from("z")),
        Modifiers {
            shift: true,
            ..command
        },
    );
    harness.frame();
    assert_eq!(value.get(), "abcX");
    assert_eq!(selection.get(), crate::CaretRange::at(0));
    harness.frame();
    assert_eq!(selection.get(), crate::CaretRange::at(0));
    harness.type_text("Q");
    harness.frame();
    assert_eq!(value.get(), "QabcX");
    assert_eq!(
        selection.get(),
        crate::CaretRange::with_affinity(1, 1, smudge_core::semantics::TextAffinity::Upstream)
    );
}

#[test]
fn reversed_highlight_ranges_color_nothing() {
    use smudge_core::geometry::Color;
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(RwSignal::new(String::from("abcdef")))
            .text_color(Color::BLACK)
            .highlights(|_| {
                vec![(
                    std::ops::Range { start: 5, end: 2 },
                    Color::rgb(200, 0, 0).into(),
                )]
            })
    });
    harness.frame();
    let runs = area_glyphs(&mut harness);
    assert_eq!(runs.iter().map(|run| run.glyphs.len()).sum::<usize>(), 6);
    assert!(runs.iter().all(|run| run.color == Color::BLACK));
}

#[test]
fn caret_moves_do_not_recompute_highlights_but_preedit_changes_do() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new("a paragraph of text\n".repeat(256));
    let selection = RwSignal::new(crate::CaretRange::at(0));
    let calls = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let seen_len = Rc::new(Cell::new(0));
    let measured = Rc::clone(&seen_len);
    let mut harness = Harness::new(240.0, 120.0, 1.0, || {
        text_area(value.clone())
            .height(px(120.0))
            .selection(selection.clone())
            .autofocus()
            .highlights(move |text| {
                counted.set(counted.get() + 1);
                measured.set(text.len());
                Vec::new()
            })
    });
    harness.frame();
    assert_eq!(calls.get(), 1);
    for _ in 0..8 {
        harness.press_key(Key::ArrowRight);
        harness.frame();
        harness.press_key(Key::ArrowLeft);
        harness.frame();
        assert_eq!(calls.get(), 1);
    }
    let committed_len = value.get().len();
    harness.event(InputEvent::ImePreedit {
        text: String::from("候"),
        cursor: Some((3, 3)),
    });
    harness.frame();
    assert_eq!(calls.get(), 2);
    assert_eq!(seen_len.get(), committed_len + 3);
    harness.frame();
    assert_eq!(calls.get(), 2);
    harness.event(InputEvent::ImePreedit {
        text: String::from("界"),
        cursor: Some((3, 3)),
    });
    harness.frame();
    assert_eq!(calls.get(), 3);
    assert_eq!(seen_len.get(), committed_len + 3);
    harness.event(InputEvent::ImePreedit {
        text: String::new(),
        cursor: None,
    });
    harness.frame();
    assert_eq!(calls.get(), 4);
    assert_eq!(seen_len.get(), committed_len);
}

#[test]
fn string_and_document_areas_keep_the_same_text_and_caret_through_history() {
    use crate::{CaretRange, TextDocument, text_area_document};

    TextSystem::bundled_only().install();
    let string = RwSignal::new(String::from("initial\r\n"));
    let document = RwSignal::new(TextDocument::from("initial\r\n"));
    let string_range = RwSignal::new(CaretRange::at(usize::MAX));
    let document_range = RwSignal::new(CaretRange::at(usize::MAX));
    let mut string_area = Harness::new(240.0, 120.0, 1.0, || {
        text_area(string.clone())
            .selection(string_range.clone())
            .autofocus()
    });
    let mut document_area = Harness::new(240.0, 120.0, 1.0, || {
        text_area_document(document.clone())
            .selection(document_range.clone())
            .autofocus()
    });
    let equal = |text: &str, caret: CaretRange| {
        assert_eq!(string.get(), text);
        assert_eq!(document.get().to_string(), text);
        let string_caret = string_range.get();
        assert_eq!(
            (string_caret.anchor, string_caret.caret),
            (caret.anchor, caret.caret)
        );
        assert_eq!(
            document_range.get(),
            string_caret,
            "both bindings also publish the same affinity"
        );
    };
    let sync = |string_area: &mut Harness, document_area: &mut Harness| {
        string_area.frame();
        document_area.frame();
    };
    sync(&mut string_area, &mut document_area);
    equal("initial\n", CaretRange::at(8));
    for area in [&mut string_area, &mut document_area] {
        area.type_text("x");
        area.type_text("y");
    }
    sync(&mut string_area, &mut document_area);
    equal("initial\nxy", CaretRange::at(10));
    let reversed = CaretRange::new(10, 8);
    string_range.set(reversed);
    document_range.set(reversed);
    sync(&mut string_area, &mut document_area);
    for area in [&mut string_area, &mut document_area] {
        area.type_text("é");
    }
    sync(&mut string_area, &mut document_area);
    equal("initial\né", CaretRange::at(10));
    let undo = Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    let redo = Modifiers {
        shift: true,
        ..undo
    };
    for (modifiers, text, caret) in [
        (undo, "initial\nxy", reversed),
        (undo, "initial\n", CaretRange::at(8)),
        (undo, "initial\n", CaretRange::at(8)),
        (redo, "initial\nxy", reversed),
        (redo, "initial\né", CaretRange::at(10)),
        (redo, "initial\né", CaretRange::at(10)),
    ] {
        for area in [&mut string_area, &mut document_area] {
            area.press_key_with(Key::Character(String::from("z")), modifiers);
        }
        sync(&mut string_area, &mut document_area);
        equal(text, caret);
    }
}

#[test]
fn an_edit_notifies_a_memo_subscriber_of_the_new_document_revision() {
    use crate::{TextDocument, text_area_document};
    use smudge_core::reactive::{Memo, RenderEffect};

    TextSystem::bundled_only().install();
    let document = RwSignal::new(TextDocument::default());
    let read = document.clone();
    let memo = Memo::new(move || read.get());
    let observed = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&observed);
    let _effect = RenderEffect::new(move || record.borrow_mut().push(memo.get().to_string()));
    let mut area = Harness::new(240.0, 120.0, 1.0, || {
        text_area_document(document.clone()).autofocus()
    });
    area.frame();
    assert_eq!(*observed.borrow(), [""]);
    area.type_text("a");
    area.frame();
    area.type_text("b");
    area.frame();
    assert_eq!(*observed.borrow(), ["", "a", "ab"]);
    let select_all = Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    area.press_key_with(Key::Character(String::from("a")), select_all);
    area.type_text("ab");
    area.frame();
    assert_eq!(*observed.borrow(), ["", "a", "ab", "ab"]);
}
