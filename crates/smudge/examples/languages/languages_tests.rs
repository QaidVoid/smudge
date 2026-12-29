use smudge::core::semantics::Role;
use smudge_test::Harness;

use super::view::{WINDOW_SIZE, page, setup, texts};
use super::*;

#[test]
fn the_menu_changes_every_text_and_the_direction() {
    TextSystem::bundled_only().install();
    let chosen = RwSignal::new(0);
    let (menu, shown) = (chosen.clone(), chosen.clone());
    let mut harness = Harness::prepared(
        WINDOW_SIZE.width,
        WINDOW_SIZE.height,
        1.0,
        |app| app.set_languages(texts::LANGUAGES),
        move || page(chosen.clone()),
    );
    harness.app().configure(|app| setup(app, shown));
    harness.settle();
    let texts = |harness: &mut Harness| -> Vec<String> {
        let nodes = harness.app().semantics_nodes();
        let labels = nodes.into_iter().filter(|node| node.role == Role::Label);
        labels
            .filter_map(|node| node.value.or(node.label))
            .collect()
    };
    let has = |harness: &mut Harness, text: &str| texts(harness).iter().any(|shown| shown == text);
    assert!(has(&mut harness, "The trip cost €1,249.50."));
    assert!(has(&mut harness, "March 2026"));

    menu.set(3);
    harness.settle();
    assert!(has(&mut harness, "Grüezi, Ada!"));
    assert!(has(&mut harness, "Ein Foto"));
    assert!(has(&mut harness, "März 2026"));
    assert!(has(&mut harness, "Sie beginnt am Montag, 9. März 2026."));

    menu.set(4);
    harness.settle();
    assert!(has(&mut harness, "صورة واحدة"));
    assert_eq!(
        harness.app().writing_direction(),
        WritingDirection::RightToLeft
    );
}
