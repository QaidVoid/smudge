use accesskit::{
    Action, ActionData, ActionRequest, NodeId, Role, TextPosition, TreeId, TreeUpdate,
};
use smudge_a11y::Projection;
use smudge_core::element::IntoElement;
use smudge_core::input::{Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{TextAffinity, TextOffset, TextSelection};
use smudge_core::style::px;
use smudge_core::tree::WidgetId;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{CaretRange, TextAreaExt, TextInputExt, TextSystem, text_area, text_input};

use super::dispatch;

fn project(harness: &mut Harness, projection: &mut Projection, full: bool) -> TreeUpdate {
    harness.settle();
    projection.update(harness.app(), 260.0, 150.0, 1.0, full)
}

fn field(update: &TreeUpdate, role: Role) -> (NodeId, Vec<NodeId>) {
    let (id, node) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == role)
        .unwrap();
    (*id, node.children().to_vec())
}

fn request(
    harness: &mut Harness,
    projection: &Projection,
    target_node: NodeId,
    action: Action,
    data: ActionData,
) -> bool {
    dispatch(
        harness.app(),
        projection,
        ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node,
            data: Some(data),
        },
    )
}

fn endpoints(anchor: NodeId, start: usize, focus: NodeId, end: usize) -> ActionData {
    ActionData::SetTextSelection(accesskit::TextSelection {
        anchor: TextPosition {
            node: anchor,
            character_index: start,
        },
        focus: TextPosition {
            node: focus,
            character_index: end,
        },
    })
}

fn semantic_selection(harness: &mut Harness, id: NodeId) -> TextSelection {
    harness.settle();
    harness
        .app()
        .semantics_node(WidgetId::from_u64(id.0))
        .and_then(|node| node.text_selection)
        .expect("the editor reports its selection")
}

fn undo(harness: &mut Harness) {
    harness.press_key_with(
        Key::Character("z".into()),
        Modifiers {
            #[cfg(not(target_os = "macos"))]
            control: true,
            #[cfg(target_os = "macos")]
            meta: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
}

#[test]
fn reader_selection_replacement_and_value_update_are_real_undoable_edits() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("aéz"));
    let shown = value.clone();
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        panel().column().child(text_input(shown).width(px(200.0)))
    });
    let mut projection = Projection::new("field");
    let (id, runs) = field(
        &project(&mut harness, &mut projection, true),
        Role::TextInput,
    );
    let run = runs[0];

    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::SetTextSelection,
        endpoints(run, 2, run, 1)
    ));
    let before = semantic_selection(&mut harness, id);
    assert_eq!(before.anchor.byte, 3);
    assert_eq!(before.focus.byte, 1);
    assert_eq!(harness.app().focused(), Some(WidgetId::from_u64(id.0)));
    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::ReplaceSelectedText,
        ActionData::Value("β".into())
    ));
    assert_eq!(value.get(), "aβz");
    undo(&mut harness);
    assert_eq!(value.get(), "aéz");
    assert_eq!(semantic_selection(&mut harness, id), before);

    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::ReplaceSelectedText,
        ActionData::Value("".into())
    ));
    assert_eq!(value.get(), "az", "empty replacement deletes the selection");
    undo(&mut harness);
    assert_eq!(value.get(), "aéz");

    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::SetValue,
        ActionData::Value("one\ntwo".into())
    ));
    assert_eq!(
        value.get(),
        "one two",
        "a single-line field keeps its paste normalization"
    );
    undo(&mut harness);
    assert_eq!(value.get(), "aéz");
    assert_eq!(semantic_selection(&mut harness, id), before);
}

#[test]
fn readers_select_across_runs_but_not_across_widgets_or_removed_runs() {
    TextSystem::bundled_only().install();
    let area = RwSignal::new(String::from("é\ncd"));
    let other = RwSignal::new(String::from("another"));
    let (shown, alongside) = (area.clone(), other.clone());
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        panel()
            .column()
            .child(text_area(shown).height(px(80.0)).width(px(160.0)))
            .child(text_input(alongside).width(px(160.0)))
    });
    let mut projection = Projection::new("fields");
    let initial = project(&mut harness, &mut projection, true);
    let (id, runs) = field(&initial, Role::MultilineTextInput);
    let (other_id, other_runs) = field(&initial, Role::TextInput);
    let (first, last) = (runs[0], *runs.last().unwrap());
    assert_ne!(first, last);
    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::SetTextSelection,
        endpoints(first, 0, last, 2)
    ));
    assert_eq!(
        semantic_selection(&mut harness, id),
        TextSelection {
            anchor: TextOffset {
                byte: 0,
                affinity: TextAffinity::Downstream
            },
            focus: TextOffset {
                byte: 5,
                affinity: TextAffinity::Upstream
            },
        }
    );
    assert!(!request(
        &mut harness,
        &projection,
        other_id,
        Action::SetTextSelection,
        endpoints(first, 0, other_runs[0], 1)
    ));
    assert!(
        !request(
            &mut harness,
            &projection,
            other_id,
            Action::SetTextSelection,
            endpoints(first, 0, last, 0)
        ),
        "a valid pair cannot name a different editor as the action target"
    );
    assert_eq!(harness.app().focused(), Some(WidgetId::from_u64(id.0)));
    assert_eq!(other.get(), "another");

    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::SetValue,
        ActionData::Value("x".into())
    ));
    assert_eq!(area.get(), "x");
    project(&mut harness, &mut projection, false);
    assert!(
        projection
            .text_offset(TextPosition {
                node: last,
                character_index: 0
            })
            .is_none()
    );
    assert!(!request(
        &mut harness,
        &projection,
        id,
        Action::SetTextSelection,
        endpoints(first, 0, last, 0)
    ));
    assert!(!request(
        &mut harness,
        &projection,
        id,
        Action::SetTextSelection,
        endpoints(first, 0, first, usize::MAX)
    ));
    undo(&mut harness);
    assert_eq!(area.get(), "é\ncd");
}

#[test]
fn a_password_reader_addresses_the_projected_bullets() {
    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("aé"));
    let shown = value.clone();
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        panel()
            .column()
            .child(text_input(shown).password(true).width(px(200.0)))
    });
    let mut projection = Projection::new("masked");
    let (id, runs) = field(
        &project(&mut harness, &mut projection, true),
        Role::PasswordInput,
    );
    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::SetTextSelection,
        endpoints(runs[0], 1, runs[0], 2)
    ));
    let selection = semantic_selection(&mut harness, id);
    assert_eq!(
        (selection.anchor.byte, selection.focus.byte),
        (3, 6),
        "the reader uses the text it sees"
    );
    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::ReplaceSelectedText,
        ActionData::Value("β".into())
    ));
    assert_eq!(value.get(), "aβ");
    undo(&mut harness);
    assert_eq!(value.get(), "aé");
}

#[test]
fn reader_requests_do_not_cancel_or_edit_composing_preedit() {
    use smudge_core::input::InputEvent;

    TextSystem::bundled_only().install();
    let value = RwSignal::new(String::from("aé"));
    let shown = value.clone();
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        panel().column().child(text_input(shown).width(px(200.0)))
    });
    let mut projection = Projection::new("composition");
    let (id, _) = field(
        &project(&mut harness, &mut projection, true),
        Role::TextInput,
    );
    assert!(harness.app().request_focus(WidgetId::from_u64(id.0)));
    harness.event(InputEvent::ImePreedit {
        text: "界".into(),
        cursor: Some((3, 3)),
    });
    let (_, runs) = field(
        &project(&mut harness, &mut projection, false),
        Role::TextInput,
    );
    let before = semantic_selection(&mut harness, id);
    assert!(!request(
        &mut harness,
        &projection,
        id,
        Action::SetTextSelection,
        endpoints(runs[0], 0, runs[0], 0)
    ));
    assert!(!request(
        &mut harness,
        &projection,
        id,
        Action::ReplaceSelectedText,
        ActionData::Value("replace".into())
    ));
    assert!(!request(
        &mut harness,
        &projection,
        id,
        Action::SetValue,
        ActionData::Value("set".into())
    ));
    assert_eq!(value.get(), "aé");
    assert_eq!(semantic_selection(&mut harness, id), before);
    let node = harness
        .app()
        .semantics_node(WidgetId::from_u64(id.0))
        .unwrap();
    assert!(node.text_runs.iter().any(|run| run.text.contains('界')));
    harness.event(InputEvent::ImeCommit { text: "界".into() });
    assert!(
        value.get().contains('界'),
        "the real input method can still commit"
    );
}

#[test]
fn a_shared_soft_wrap_boundary_keeps_its_two_accessible_positions() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(260.0, 150.0, 1.0, || {
        panel().column().child(
            text_area(RwSignal::new(String::from("first second third fourth")))
                .width(px(60.0))
                .height(px(130.0)),
        )
    });
    let mut projection = Projection::new("wrapped");
    let frame = project(&mut harness, &mut projection, true);
    let (id, runs) = field(&frame, Role::MultilineTextInput);
    let left = frame
        .nodes
        .iter()
        .find(|(node, _)| *node == runs[0])
        .unwrap()
        .1
        .character_lengths()
        .len();
    let upstream = TextPosition {
        node: runs[0],
        character_index: left,
    };
    let downstream = TextPosition {
        node: runs[1],
        character_index: 0,
    };
    let (_, old) = projection.text_offset(upstream).unwrap();
    let (_, new) = projection.text_offset(downstream).unwrap();
    assert_eq!(old.byte, new.byte, "a soft wrap has no newline character");
    assert_eq!(old.affinity, TextAffinity::Upstream);
    assert_eq!(new.affinity, TextAffinity::Downstream);
    for (position, offset) in [(upstream, old), (downstream, new)] {
        assert!(request(
            &mut harness,
            &projection,
            id,
            Action::SetTextSelection,
            ActionData::SetTextSelection(accesskit::TextSelection {
                anchor: position,
                focus: position
            })
        ));
        assert_eq!(semantic_selection(&mut harness, id).focus, offset);
        let update = project(&mut harness, &mut projection, true);
        let field = &update.nodes.iter().find(|(node, _)| *node == id).unwrap().1;
        let projected = field.text_selection().unwrap();
        assert_eq!(projected.focus, position);
        assert_eq!(
            projected.anchor, position,
            "a collapsed selection must name one visual side"
        );
    }
}

use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn read_position_roundtrips_to_the_same_byte(
        pattern in 0u8..4,
        run_at in any::<u16>(),
        offset_at in any::<u16>(),
    ) {
        use smudge_core::style::WritingDirection;

        TextSystem::bundled_only().install();
        let source = match pattern {
            0 => String::from("é hello שלום 👩‍💻 é and more words to wrap softly"),
            1 => String::from("aé\n\nlonger line\n終"),
            2 => "é".repeat(270),
            _ => String::from("שלום שלום world مرحبا\n123"),
        };
        let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
            let value = RwSignal::new(source);
            let editor = if pattern == 2 {
                text_input(value).width(px(180.0)).into_any()
            } else {
                text_area(value).width(px(88.0)).height(px(140.0))
                    .writing_direction(if pattern == 3 { WritingDirection::RightToLeft } else { WritingDirection::LeftToRight })
                    .into_any()
            };
            panel().column().child(editor)
        });
        let mut projection = Projection::new("roundtrip");
        let role = if pattern == 2 { Role::TextInput } else { Role::MultilineTextInput };
        let update = project(&mut harness, &mut projection, true);
        let (id, runs) = field(&update, role);
        prop_assert!(!runs.is_empty());
        if pattern == 2 {
            prop_assert!(runs.len() > 1, "the fixture crosses the text-run cap");
        }
        let run_id = runs[usize::from(run_at) % runs.len()];
        let run = &update.nodes.iter().find(|(node, _)| *node == run_id).unwrap().1;
        let len = run.character_lengths().len();
        let character_index = usize::from(offset_at) % (len + 1);
        let position = TextPosition { node: run_id, character_index };
        let (owner, original) = projection.text_offset(position).unwrap();
        prop_assert_eq!(owner, WidgetId::from_u64(id.0));
        let action = ActionData::SetTextSelection(accesskit::TextSelection { anchor: position, focus: position });
        prop_assert!(request(&mut harness, &projection, id, Action::SetTextSelection, action),
            "a valid position in the editor's live projection is accepted");
        let forward = project(&mut harness, &mut projection, true);
        let field = &forward.nodes.iter().find(|(node, _)| *node == id).unwrap().1;
        let (back_owner, back) = projection.text_offset(field.text_selection().unwrap().focus).unwrap();
        prop_assert_eq!(back_owner, owner);
        prop_assert_eq!(back.byte, original.byte);
    }
}

#[test]
fn two_reader_moves_update_the_bound_selection_and_visible_caret() {
    use smudge_core::paint::{DisplayItem, PaintOp};

    TextSystem::bundled_only().install();
    let selection = RwSignal::new(CaretRange::default());
    let exposed = selection.clone();
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        panel().column().child(
            text_area(RwSignal::new(String::from("first second third fourth")))
                .selection(exposed)
                .width(px(60.0))
                .height(px(130.0)),
        )
    });
    let mut projection = Projection::new("bound");
    let update = project(&mut harness, &mut projection, true);
    let (id, runs) = field(&update, Role::MultilineTextInput);
    let chars = update
        .nodes
        .iter()
        .find(|(node, _)| *node == runs[0])
        .unwrap()
        .1
        .character_lengths()
        .len();
    let mut actual = Vec::new();
    let mut ys = Vec::new();
    for (run, index) in [(runs[0], chars), (runs[1], 0)] {
        assert!(request(
            &mut harness,
            &projection,
            id,
            Action::SetTextSelection,
            endpoints(run, index, run, index)
        ));
        harness.settle();
        actual.push(selection.get());
        let frame = harness.app().frame();
        ys.push(
            frame
                .list
                .items()
                .iter()
                .find_map(|item| match item {
                    DisplayItem::Op(PaintOp::FillRect { rect, .. }) if rect.width() == 1.0 => {
                        Some(rect.y0)
                    }
                    _ => None,
                })
                .expect("the already focused field paints its caret"),
        );
    }
    let (_, offset) = projection
        .text_offset(TextPosition {
            node: runs[1],
            character_index: 0,
        })
        .unwrap();
    assert_eq!(
        (actual, ys[1] > ys[0]),
        (
            vec![
                CaretRange::with_affinity(offset.byte, offset.byte, TextAffinity::Upstream),
                CaretRange::with_affinity(offset.byte, offset.byte, TextAffinity::Downstream),
            ],
            true
        ),
        "both the public selection binding and the first painted caret track the side",
    );
}

#[test]
fn editing_another_field_does_not_interrupt_the_active_composition() {
    use smudge_core::input::InputEvent;

    TextSystem::bundled_only().install();
    let first = RwSignal::new(String::from("first"));
    let second = RwSignal::new(String::from("second"));
    let (a, b) = (first.clone(), second.clone());
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        panel().column().child(text_input(a)).child(text_area(b))
    });
    let mut projection = Projection::new("two fields");
    let initial = project(&mut harness, &mut projection, true);
    let (one, _) = field(&initial, Role::TextInput);
    let (two, _) = field(&initial, Role::MultilineTextInput);
    let owner = WidgetId::from_u64(one.0);
    assert!(harness.app().request_focus(owner));
    harness.event(InputEvent::ImePreedit {
        text: "界".into(),
        cursor: Some((3, 3)),
    });
    project(&mut harness, &mut projection, false);

    assert!(!request(
        &mut harness,
        &projection,
        two,
        Action::SetValue,
        ActionData::Value("replace".into())
    ));
    assert_eq!(second.get(), "second");
    assert_eq!(harness.app().focused(), Some(owner));
    harness.event(InputEvent::ImeCommit { text: "界".into() });
    assert!(first.get().contains('界'));
}

#[test]
fn edited_runs_remain_live_when_their_editor_moves_between_projected_parents() {
    use smudge_core::element::{KeepAlive, show};
    use smudge_core::semantics::Role as CoreRole;

    TextSystem::bundled_only().install();
    let location = RwSignal::new(0);
    let placed = location.clone();
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        let store = KeepAlive::new(|_| text_input(RwSignal::new(String::from("before"))));
        panel().role(CoreRole::Group).children((0..2).map(|index| {
            let shown = placed.clone();
            let keep = store.clone();
            panel()
                .role(CoreRole::Group)
                .accessible_label(format!("place {index}"))
                .child(show(
                    move || shown.get() == index,
                    move || keep.slot("editor"),
                ))
        }))
    });
    let mut projection = Projection::new("kept editor");
    let (id, _) = field(
        &project(&mut harness, &mut projection, true),
        Role::TextInput,
    );
    let owner = WidgetId::from_u64(id.0);
    let old_parent = harness.app().semantics_node(owner).unwrap().parent;
    assert!(request(
        &mut harness,
        &projection,
        id,
        Action::SetValue,
        ActionData::Value("éx".into())
    ));
    location.set(1);
    let moved = project(&mut harness, &mut projection, false);
    let (same, runs) = field(&moved, Role::TextInput);
    assert_eq!(same, id);
    assert_ne!(
        harness.app().semantics_node(owner).unwrap().parent,
        old_parent
    );
    let offset = projection.text_offset(TextPosition {
        node: runs[0],
        character_index: 1,
    });
    assert_eq!(
        offset,
        Some((
            owner,
            TextOffset {
                byte: 2,
                affinity: TextAffinity::Downstream
            }
        )),
        "the reader can still address a run published under the new parent"
    );
}

#[test]
fn a_reader_scrolls_a_view_until_it_ends() {
    let mut harness = Harness::new(260.0, 150.0, 1.0, || {
        smudge_widgets::scroll(panel().height(px(200.0)).shrink(0.0)).height(px(150.0))
    });
    let mut projection = Projection::new("page");
    let (id, _) = field(
        &project(&mut harness, &mut projection, true),
        Role::ScrollView,
    );
    let mut ask = |action| {
        let request = ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        };
        let moved = dispatch(harness.app(), &projection, request);
        harness.settle();
        moved
    };
    assert!(!ask(Action::ScrollUp));
    assert!(!ask(Action::ScrollRight));
    assert!(ask(Action::ScrollDown));
    assert!(!ask(Action::ScrollDown));
    assert!(ask(Action::ScrollUp));
}

#[test]
fn a_reader_is_offered_to_open_what_is_closed_and_to_close_what_is_open() {
    let open = RwSignal::new(false);
    let (shown, set) = (open.clone(), open.clone());
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        panel()
            .role(smudge_core::semantics::Role::Button)
            .accessible_expanded(move || shown.get())
            .on_expand(move |open| set.set(open))
    });
    let mut projection = Projection::new("test");
    for opens in [true, false] {
        let update = project(&mut harness, &mut projection, true);
        let (id, _) = field(&update, Role::Button);
        let (_, node) = update
            .nodes
            .iter()
            .find(|(node, _)| *node == id)
            .expect("the button is there");
        assert_eq!(node.supports_action(Action::Expand), opens);
        assert_eq!(node.supports_action(Action::Collapse), !opens);
        let action = if opens {
            Action::Expand
        } else {
            Action::Collapse
        };
        let nothing = ActionData::Value("".into());
        assert!(request(&mut harness, &projection, id, action, nothing));
        assert_eq!(open.get(), opens);
    }
}

#[test]
fn a_reader_does_not_press_a_button_that_its_last_press_disabled() {
    let presses = RwSignal::new(0);
    let (count, spent) = (presses.clone(), presses.clone());
    let mut harness = Harness::new(260.0, 150.0, 1.0, move || {
        panel()
            .role(smudge_core::semantics::Role::Button)
            .disabled(move || spent.get() > 0)
            .on_press(move || count.update(|count| *count += 1))
    });
    let mut projection = Projection::new("test");
    let update = project(&mut harness, &mut projection, true);
    let (button, _) = field(&update, Role::Button);
    let mut press = || {
        let request = ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: button,
            data: None,
        };
        dispatch(harness.app(), &projection, request)
    };
    assert_eq!([press(), press()], [true, false]);
    assert_eq!(presses.get(), 1);
}
