//! Accessibility editing in process; no window or adapter is started.
#![cfg(all(feature = "a11y", not(target_arch = "wasm32")))]

use accesskit::{Action, Role};
use smudge_a11y::Projection;
use smudge_core::reactive::RwSignal;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextInputExt, TextSystem, label, text_area, text_input};

#[test]
fn actual_editors_and_password_fields_advertise_testable_text_actions() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(260.0, 140.0, 1.0, || {
        panel()
            .column()
            .child(label("read only"))
            .child(text_input(RwSignal::new(String::from("entry"))).width(px(200.0)))
            .child(text_area(RwSignal::new(String::from("two\nlines"))).width(px(200.0)))
            .child(
                text_input(RwSignal::new(String::from("aé")))
                    .password(true)
                    .width(px(200.0)),
            )
    });
    harness.settle();
    let mut projection = Projection::new("Smudge");
    let update = projection.update(harness.app(), 260.0, 140.0, 1.0, true);
    for role in [
        Role::TextInput,
        Role::MultilineTextInput,
        Role::PasswordInput,
    ] {
        let editor = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == role)
            .unwrap_or_else(|| panic!("the real {role:?} is projected"));
        for action in [
            Action::SetTextSelection,
            Action::ReplaceSelectedText,
            Action::SetValue,
        ] {
            assert!(
                editor.1.supports_action(action),
                "the {role:?} advertises {action:?}"
            );
        }
    }
    let read_only = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Label)
        .unwrap();
    for action in [
        Action::SetTextSelection,
        Action::ReplaceSelectedText,
        Action::SetValue,
    ] {
        assert!(!read_only.1.supports_action(action));
    }
}
