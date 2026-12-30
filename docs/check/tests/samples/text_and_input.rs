//! Mirrors docs/guide/text-and-input.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use smudge::prelude::*;


#[test]
fn labels() {
    use smudge::prelude::*;
    
    let heading = label("Account").font_size(22.0);
    let hint = label("Changes save automatically").text_color(ColorToken::TEXT_MUTED);
}

#[test]
fn system_ui() {
    use smudge::prelude::*;

    fn root() -> Element<Panel> {
        column()
            .font_family(FontFamily::SystemUi)
            .child(label("Drawn in the host's interface font"))
    }
}

#[test]
fn own_fonts() {
    // The page embeds a font file of the application's own. The bundled
    // mono stands in for it.
    macro_rules! include_bytes {
        ($path:literal) => {
            std::include_bytes!("../../../../crates/smudge-text/assets/fonts/NotoSansMono-Regular.ttf")
        };
    }
    use smudge::prelude::*;

    fn main() -> Result<(), Box<dyn std::error::Error>> {
        TextSystem::with(|system| system.register_font(include_bytes!("../assets/Brand.ttf")))?;
        run(WindowOptions::default(), || {
            column()
                .font_family(FontFamily::named("Brand"))
                .child(label("Drawn in the brand font"))
        })?;
        Ok(())
    }
}

#[test]
fn fetched_font() {
    use smudge::text::{GenericFamily, TextSystem};

    fn use_fetched_font(data: Vec<u8>) {
        TextSystem::with(|system| {
            if let Ok(families) = system.register_font(data)
                && let Some(family) = families.first()
            {
                let _ = system.prefer_family(GenericFamily::SansSerif, family);
            }
        });
    }
}

#[test]
fn max_lines() {
    use smudge::prelude::*;
    
    let name = label("Long department name").max_lines(Some(2));
    let open = label("Open-ended").max_lines(None);
    let path = label("/home/ada/projects/orbit/notes.md").truncate(Truncate::Start);
    let key = label("7f3c91d2e8a04b5611c0aa7e").truncate(Truncate::Middle);
}

#[test]
fn alignment() {
    use smudge::prelude::*;
    
    let card = column()
        .text_align(TextAlign::Center)
        .child(label("12:40").font_size(40.0))
        .child(label("Round 3 of 8, then a rest of two minutes").max_lines(Some(2)));
}

#[test]
fn default_style() {
    let size = RwSignal::new(15.0_f32);
    let shown = size.clone();
    let form = column()
        .font_size(move || shown.get())
        .line_height(1.4)
        .child(label("Name").font_weight(600))
        .child(text_input(RwSignal::new(String::new())).accessible_label("Name"))
        .child(label("Visible to everyone").italic(true))
        .child(button("Larger text").on_press(move || size.set(18.0)));
}

#[test]
fn rich_text_sample() {
    use std::rc::Rc;
    
    use smudge::prelude::*;
    
    let status = RwSignal::new(String::from("passing"));
    let shown = status.clone();
    let summary = rich_text(move || {
        Rc::from([
            Span::new("The build is ", SpanStyle::default()),
            Span::new(
                shown.get(),
                SpanStyle {
                    weight: Some(FontWeight::BOLD),
                    color: Some(ColorToken::ACCENT.into()),
                    ..SpanStyle::default()
                },
            ),
            Span::new(". Read the ", SpanStyle::default()),
            Span::link("log", || println!("open the log")),
            Span::new(" or run ", SpanStyle::default()),
            Span::new(
                "cargo test",
                SpanStyle {
                    monospace: true,
                    background: Some(ColorToken::SURFACE_HOVER.into()),
                    ..SpanStyle::default()
                },
            ),
            Span::new(" again, not ", SpanStyle::default()),
            Span::new(
                "cargo check",
                SpanStyle {
                    strikethrough: true,
                    ..SpanStyle::default()
                },
            ),
            Span::new(".", SpanStyle::default()),
        ])
    })
    .code_size(em(0.9));
}

#[test]
fn span_sizes_and_hints() {
    use std::rc::Rc;
    
    use smudge::prelude::*;
    
    let note = rich_text(Rc::from([
        Span::new("Run ", SpanStyle::default()),
        Span::new(
            "cargo test",
            SpanStyle {
                monospace: true,
                size: Some(13.5),
                ..SpanStyle::default()
            },
        ),
        Span::new(" and read the ", SpanStyle::default()),
        Span::new(
            "guide",
            SpanStyle {
                hint: Some(Rc::from("https://example.com/guide")),
                ..Span::link("guide", || println!("open the guide")).style
            },
        ),
        Span::new(".", SpanStyle::default()),
    ]))
    .font_size(15.0);
}

#[test]
fn selection_sample() {
    use std::rc::Rc;
    
    use smudge::prelude::*;
    
    let lines: Rc<[String]> = Rc::from([
        String::from("The build started."),
        String::from("All 412 tests passed."),
    ]);
    let texts = Rc::clone(&lines);
    let transcript = selection_scope(
        || Rc::from([0usize, 1]),
        move |at: &usize| texts[*at].clone(),
        move || {
            column()
                .child(label(lines[0].clone()).selectable(0usize))
                .child(label(lines[1].clone()).selectable(1usize))
        },
    );
}

#[test]
fn virtual_selection_scope() {
    use std::rc::Rc;

    use smudge::prelude::*;
    use smudge::text::selection_scope_revealing;
    use smudge::widgets::virtual_list_keyed_revealing;

    let keys: Rc<[usize]> = (0..200).collect::<Vec<_>>().into();
    let list_keys = Rc::clone(&keys);
    let reveal = RwSignal::new(None);
    let request = reveal.clone();
    let transcript = selection_scope_revealing(
        move || Rc::clone(&keys),
        |key: &usize| format!("Log line {key}"),
        move |key| {
            request.set(Some(*key));
            true
        },
        None,
        move || {
            let rows = Rc::clone(&list_keys);
            virtual_list_keyed_revealing(
                move || Rc::clone(&rows),
                |key| *key,
                24.0,
                |key| label(format!("Log line {key}")).selectable(*key),
                reveal.clone(),
            )
            .height(px(120.0))
        },
    );
}

#[test]
fn form() {
    let email = RwSignal::new(String::new());
    let preview = email.clone();
    
    let form = column()
        .gap(8.0)
        .child(
            text_input(email)
                .width(px(280.0))
                .height(px(32.0))
                .padding_xy(Size::new(8.0, 6.0))
                .placeholder("you@example.com")
                .border(1.0)
                .border_color(ColorToken::BORDER),
        )
        .child(label(move || format!("Sending to {}", preview.get())));
}

#[test]
fn aligned_input() {
    use smudge::prelude::*;

    let amount = text_input(RwSignal::new(String::new()))
        .width(px(120.0))
        .text_align(TextAlign::End)
        .placeholder("0.00");
}

#[test]
fn input_with_a_purpose() {
    use smudge::core::input::ImePurpose;

    let age = text_input(RwSignal::new(String::new())).purpose(ImePurpose::Number);
}

#[test]
fn password_form() {
    let password = RwSignal::new(String::new());
    let shown = RwSignal::new(false);
    let masked = shown.clone();
    
    let fields = column()
        .gap(8.0)
        .child(
            text_input(password)
                .password(move || !masked.get())
                .accessible_label("Password")
                .width(px(280.0))
                .border(1.0)
                .border_color(ColorToken::BORDER),
        )
        .child(smudge::widgets::checkbox("Show password", shown));
}

#[test]
fn sensitive_text() {
    let card = text_input(RwSignal::new(String::new())).sensitive(true);
}

#[test]
fn invalid_field() {
    let width = RwSignal::new(String::from("24"));
    let current = width.clone();

    let width_field = field(
        "Width",
        text_input(width)
            .border(1.0)
            .border_color(ColorToken::BORDER),
    )
    .hint("Width in pixels")
    .error(move || {
        if current.with(|text| text.parse::<u32>().is_ok()) {
            String::new()
        } else {
            String::from("Enter a whole number")
        }
    });
}

#[test]
fn longest_text() {
    const LONGEST: usize = 1_000;

    let note = RwSignal::new(String::new());
    let current = note.clone();

    let note_field = field("Note", text_area(note).max_length(LONGEST)).hint(move || {
        match current.with(|text| text.chars().count()) {
            count if count < LONGEST => format!("{count} of {LONGEST}"),
            _ => format!("Full. Text beyond {LONGEST} characters is cut"),
        }
    });
}

#[test]
fn area() {
    let draft = RwSignal::new(String::from("Dear reader,\n"));
    
    let field = text_area(draft.clone())
        .width(px(360.0))
        .min_lines(4)
        .placeholder("Write your reply")
        .border(1.0)
        .border_color(ColorToken::BORDER);
}

#[test]
fn long_document_area() {
    use smudge::text::{TextDocument, text_area_document};

    let draft = RwSignal::new(TextDocument::from("One line\nAnother line"));
    let area = text_area_document(draft.clone())
        .width(px(480.0))
        .height(px(320.0));

    let contents = draft.get().to_string();
}

#[test]
fn area_caret_and_highlights() {
    use smudge::core::semantics::TextAffinity;
    use smudge::text::CaretRange;

    let draft = RwSignal::new(String::from("Ask /he about this"));
    let selection = RwSignal::new(CaretRange::with_affinity(7, 7, TextAffinity::Downstream));
    let completing = draft.clone();
    let caret = selection.clone();

    let composer = column()
        .child(text_area(draft).selection(selection).highlights(|text| {
            let mut spans = Vec::new();
            let mut offset = 0;
            for part in text.split_inclusive(char::is_whitespace) {
                let token = part.trim_end_matches(char::is_whitespace);
                if token.starts_with('/') {
                    spans.push((offset..offset + token.len(), ColorToken::ACCENT.into()));
                }
                offset += part.len();
            }
            spans
        }))
        .child(button("Complete /help").on_press(move || {
            let range = caret.get();
            if range.anchor != range.caret {
                return;
            }
            let mut text = completing.get();
            let Some(before) = text.get(..range.caret) else {
                return;
            };
            let start = before
                .char_indices()
                .rev()
                .find(|(_, ch)| ch.is_whitespace())
                .map_or(0, |(at, ch)| at + ch.len_utf8());
            if &before[start..] != "/he" {
                return;
            }
            text.replace_range(start..range.caret, "/help");
            completing.set(text);
            caret.set(CaretRange::at(start + "/help".len()));
        }));
}

#[test]
fn area_keys() {
    use smudge::core::input::{Handled, Key};

    let draft = RwSignal::new(String::new());
    let submitted = RwSignal::new(String::new());
    let sending = draft.clone();
    let sent = submitted.clone();

    let composer = text_area(draft).on_key_first(move |event| {
        if event.pressed && event.key == Key::Enter && !event.modifiers.shift {
            sent.set(sending.get());
            sending.set(String::new());
            return Handled::Yes;
        }
        Handled::No
    });
}

#[test]
fn area_editor_keys() {
    use smudge::core::input::{Handled, Key};
    use smudge::text::CaretRange;

    let notes = RwSignal::new(String::from("one\ntwo"));

    let area = text_area(notes).on_editor_key(|editor, event| {
        let duplicate = matches!(&event.key, Key::Character(key) if key == "d");
        if !event.pressed || !event.modifiers.control || !duplicate {
            return Handled::No;
        }
        let caret = editor.caret_range().caret;
        let line = editor.paragraph_range(editor.paragraph_at(caret));
        let copy = format!("\n{}", editor.text_in(line.clone()));
        editor.replace_ranges(
            &[(line.end..line.end, &copy)],
            CaretRange::at(caret + copy.len()),
        );
        Handled::Yes
    });
}

#[test]
fn lines_gutters_and_drawings() {
    use smudge::core::geometry::{Corners, Rect};
    use smudge::core::paint::PaintOp;
    use smudge::text::{Gutter, TextPainter};

    fn mark_errors(painter: &TextPainter, color: ColorToken) {
        let (area, top) = (painter.area(), painter.origin().y);
        painter.paragraphs(|line| {
            let text = painter.editor().text_in(line.byte_range());
            if text.starts_with("error") {
                let y0 = top + line.offset().y;
                painter.push(PaintOp::FillRect {
                    rect: Rect::new(area.x0, y0, area.x1, y0 + line.size().height),
                    radius: Corners::ZERO,
                    brush: painter.theme().color(color).into(),
                });
            }
        });
    }

    let log = RwSignal::new(String::from("started\nerror: no route\nstopped"));

    let view = text_area(log)
        .wrap_lines(false)
        .gutter(Gutter::new(
            |_, _| 6.0,
            |painter| mark_errors(painter, ColorToken::ERROR),
        ))
        .paint_behind(|painter| mark_errors(painter, ColorToken::ERROR_SURFACE))
        .height(px(240.0));
}

#[test]
fn an_editor_of_your_own() {
    use std::ops::Range;

    use smudge::core::editor::{
        EditorChangeKind, EditorEdit, EditorLink, EditorSpan, EditorState, editor_change,
    };
    use smudge::core::paint::PaintOp;
    use smudge::core::tree::Dirty;
    use smudge::core::widget::{PaintCx, Widget};

    #[derive(Default)]
    struct Line {
        text: String,
        selection: (usize, usize),
        composing: Option<Range<usize>>,
        link: EditorLink,
    }

    impl EditorState for Line {
        fn editor_link(&self) -> &EditorLink {
            &self.link
        }

        fn editor_span(&self) -> EditorSpan {
            EditorSpan::new(self.text.len(), self.selection, self.composing.clone())
                .unwrap_or_default()
        }

        fn editor_boundary(&self, byte: usize) -> bool {
            self.text.is_char_boundary(byte)
        }

        fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
            visit(self.text.get(range).unwrap_or_default());
        }
    }

    struct LineEditor(Line);

    impl Widget for LineEditor {
        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

        fn editor_state(&self) -> Option<&dyn EditorState> {
            Some(&self.0)
        }

        fn apply_editor_edit(&mut self, edit: &EditorEdit) -> Option<Dirty> {
            let kind = if edit.replace.is_empty() {
                EditorChangeKind::Selection
            } else {
                EditorChangeKind::Text
            };
            editor_change(&mut self.0, kind, |line| {
                for (range, new) in edit.replace.iter().rev() {
                    line.text.replace_range(range.clone(), new);
                    line.link.replaced(range.clone(), new.len());
                }
                line.selection = edit.selection;
                line.composing = edit.composing.clone();
            });
            Some(Dirty::Paint)
        }
    }
}

#[test]
fn where_the_text_is() {
    use std::ops::Range;

    use smudge::core::editor::{EditorLink, EditorSpan, EditorState, RangeRect};
    use smudge::core::geometry::{Point, Rect};
    use smudge::core::semantics::{TextAffinity, TextOffset};
    use smudge::core::style::WritingDirection;

    #[derive(Default)]
    struct Line {
        text: String,
        link: EditorLink,
    }

    impl EditorState for Line {
        fn editor_link(&self) -> &EditorLink {
            &self.link
        }

        fn editor_span(&self) -> EditorSpan {
            EditorSpan::default()
        }

        fn editor_boundary(&self, byte: usize) -> bool {
            self.text.is_char_boundary(byte)
        }

        fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
            visit(self.text.get(range).unwrap_or_default());
        }

        fn caret_rect(&self, at: TextOffset) -> Option<Rect> {
            let x = self.text.get(..at.byte)?.chars().count() as f32 * 8.0;
            Some(Rect::new(x, 0.0, x + 1.0, 20.0))
        }

        fn range_rects(&self, range: Range<usize>, out: &mut Vec<RangeRect>) {
            let before = self.text[..range.start].chars().count() as f32;
            let inside = self.text[range].chars().count() as f32;
            let (x0, x1) = (before * 8.0, (before + inside) * 8.0);
            let rect = Rect::new(x0, 0.0, x1, 20.0);
            let mut piece = RangeRect::new(rect, WritingDirection::LeftToRight);
            piece.contains_start = true;
            piece.contains_end = true;
            out.push(piece);
        }

        fn offset_at(&self, point: Point) -> Option<TextOffset> {
            let index = (point.x / 8.0).round() as usize;
            let mut starts = self.text.char_indices().map(|(byte, _)| byte);
            Some(TextOffset {
                byte: starts.nth(index).unwrap_or(self.text.len()),
                affinity: TextAffinity::Downstream,
            })
        }
    }

    let line = Line {
        text: "aé日".into(),
        ..Line::default()
    };
    let place = line.offset_at(Point { x: 17.0, y: 5.0 }).unwrap();
    assert_eq!(place.byte, 3);
    assert_eq!(line.caret_rect(place).unwrap().x0, 16.0);
    let mut rects = Vec::new();
    line.range_rects(1..6, &mut rects);
    assert_eq!(rects[0].rect, Rect::new(8.0, 0.0, 24.0, 20.0));
}

#[test]
fn canvas() {
    use smudge::core::input::{Handled, Key};
    
    let canvas = panel()
        .size(Size::new(320.0, 200.0))
        .focusable()
        .on_pointer_down(|at| println!("pressed at {}, {}", at.x, at.y))
        .on_key(|event| {
            if event.pressed && event.key == Key::Escape {
                println!("cancel");
                return Handled::Yes;
            }
            Handled::No
        });
}

#[test]
fn palette_shortcut() {
    use smudge::core::input::{Handled, Key};

    let palette_open = RwSignal::new(false);
    let opening = palette_open.clone();
    let root = column()
        .on_key_capture(move |event| {
            let ctrl_k = event.modifiers.control && event.key == Key::Character("k".into());
            if event.pressed && ctrl_k {
                opening.set(true);
                return Handled::Yes;
            }
            Handled::No
        })
        .child(text_input(RwSignal::new(String::new())));
}

#[test]
fn middle_drag() {
    use smudge::core::input::{Handled, PointerButton};

    let offset = RwSignal::new(Point::default());
    let (grab, pan) = (RwSignal::new(Point::default()), offset.clone());
    let start = grab.clone();
    let view = panel()
        .size(Size::new(320.0, 200.0))
        .on_button_down(move |event| {
            if event.button != PointerButton::Middle {
                return Handled::No;
            }
            start.set(event.position);
            Handled::Yes
        })
        .on_button_move(move |event| {
            let from = grab.get();
            pan.update(|offset| {
                offset.x += event.position.x - from.x;
                offset.y += event.position.y - from.y;
            });
            grab.set(event.position);
        });
}

#[test]
fn pinch_to_zoom() {
    use smudge::core::input::{GestureEvent, GesturePhase};

    let zoom = RwSignal::new(1.0_f32);
    let size = zoom.clone();
    let photo = panel()
        .width(move || px(320.0 * size.get()))
        .height(px(200.0))
        .on_gesture(move |step: GestureEvent| {
            zoom.update(|zoom| *zoom = (*zoom * step.scale).clamp(1.0, 8.0));
            if step.phase == GesturePhase::Ended {
                println!("zoomed");
            }
        });
}

#[test]
fn a_pen_that_draws() {
    use smudge::core::input::{ButtonEvent, Handled, PointerButton, PointerKind};

    let width = |event: &ButtonEvent| match event.pointer.pressure {
        Some(pressure) => 1.0 + 11.0 * pressure,
        None => 3.0,
    };
    let paper = panel()
        .on_button_down(|event| {
            if event.button != PointerButton::Primary {
                return Handled::No;
            }
            let erases = event.pointer.kind == PointerKind::Eraser;
            println!("begins, erases: {erases}");
            Handled::Yes
        })
        .on_button_move(move |event| {
            println!("{:?} with {}", event.position, width(&event));
        })
        .on_pointer_cancel(|| println!("the pen went away"));
}

#[test]
fn pointer_events() {
    use smudge::core::input::{InputEvent, Pointer, PointerButton, PointerId};

    let at = Point { x: 40.0, y: 60.0 };
    let mouse = InputEvent::pointer_down(at, PointerButton::Primary);
    let finger = InputEvent::PointerDown {
        position: at,
        button: PointerButton::Primary,
        pointer: Pointer::touch(PointerId(1)),
    };

    fn describe(event: &InputEvent) -> Option<Point> {
        match event {
            InputEvent::PointerDown { position, .. } => Some(*position),
            InputEvent::PointerLeft { .. } => None,
            _ => None,
        }
    }
}

#[test]
fn dialog() {
    use smudge::core::input::{Handled, Key};
    
    let dialog = panel()
        .autofocus()
        .trap_focus()
        .on_key(|event| {
            if event.key == Key::Escape {
                return Handled::Yes;
            }
            Handled::No
        });
}

#[test]
fn escape_leaves_a_field() {
    use smudge::core::element::clear_focus;
    use smudge::core::input::{Handled, Key};
    
    let draft = RwSignal::new(String::new());
    let field = text_input(draft).on_key_first(|event| {
        if event.pressed && event.key == Key::Escape {
            clear_focus();
            return Handled::Yes;
        }
        Handled::No
    });
}

mod enter_in_a_dialog_stays_in_the_dialog {
    use smudge::core::app::{App, AppConfig, RepaintMode};
    use smudge::core::input::{Handled, InputEvent, Key, KeyEvent, Modifiers};
    use smudge::prelude::*;

    #[test]
    fn enter_in_a_dialog_stays_in_the_dialog() {
        TextSystem::bundled_only().install();

        let dialog_enters = RwSignal::new(0_u32);
        let top_enters = RwSignal::new(0_u32);
        let open = RwSignal::new(false);
        let shown = open.clone();
        let top_counted = top_enters.clone();
        let dialog_counted = dialog_enters.clone();
        let mut app = App::new(
            AppConfig {
                viewport: Size { width: 240.0, height: 120.0 },
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            move || {
                let counted = top_counted.clone();
                column()
                    .on_key(move |event| {
                        if event.pressed && matches!(event.key, Key::Enter | Key::Escape) {
                            counted.update(|n| *n += 1);
                            return Handled::Yes;
                        }
                        Handled::No
                    })
                    .child(modal(shown.clone(), move || {
                        let counted = dialog_counted.clone();
                        panel().on_key(move |event| {
                            if event.pressed && event.key == Key::Enter {
                                counted.update(|n| *n += 1);
                            }
                            Handled::No
                        })
                    }))
            },
        );
        app.frame();

        let press = |app: &mut App, key: Key| {
            for pressed in [true, false] {
                app.handle_event(InputEvent::Key(KeyEvent {
                    key: key.clone(),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::default(),
                    text: None,
                }));
            }
        };
        open.set(true);
        app.frame();
        press(&mut app, Key::Enter);
        assert_eq!((dialog_enters.get(), top_enters.get()), (1, 0));

        press(&mut app, Key::Escape);
        app.frame();
        assert!(!open.get(), "Escape closed the dialog at its root");
        assert_eq!(top_enters.get(), 0, "and reached no handler outside it");

        press(&mut app, Key::Enter);
        assert_eq!(top_enters.get(), 1, "with nothing open, the top element hears Enter");
    }
}

#[test]
fn enter_in_a_dialog() {
    let open = RwSignal::new(false);
    use smudge::core::input::{Handled, Key};

    let dialog = modal(open, move || {
        panel()
            .on_key(|event| {
                if event.pressed && event.key == Key::Enter {
                    return Handled::Yes;
                }
                Handled::No
            })
            .child(label("Delete this map?"))
    });
}

#[test]
fn images_on_the_clipboard() {
    use smudge::core::image::Image;
use smudge::core::input::{ClipboardAction, Handled};
use smudge::image::{copy_image_with_text, paste_image};
use smudge::prelude::*;

let picture = RwSignal::new(None::<Image>);
let shown = picture.clone();

let frame = panel()
    .size(Size::new(320.0, 200.0))
    .focusable()
    .on_clipboard(move |action| {
        match action {
            ClipboardAction::Copy => {
                if let Some(image) = picture.get() {
                    copy_image_with_text(&image, "A pasted picture");
                }
            }
            ClipboardAction::Paste => {
                let picture = picture.clone();
                paste_image(move |image| {
                    if image.is_some() {
                        picture.set(image);
                    }
                });
            }
            ClipboardAction::Cut => return Handled::No,
        }
        Handled::Yes
    })
    .child(image(move || shown.get()));

    drop(frame);
}
