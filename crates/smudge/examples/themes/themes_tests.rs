use smudge::core::{input::Key, semantics::Role};
use smudge_test::Harness;

use super::*;

#[test]
fn picking_each_theme_with_the_keyboard_repaints_the_gallery() {
    TextSystem::bundled_only().install();
    let selected = RwSignal::new(0);
    let mut gallery = Harness::new(900.0, 1000.0, 1.0, || page(selected.clone()));
    configure(gallery.app(), selected);
    gallery.frame();
    gallery.press_key(Key::Tab);
    gallery.frame();

    for (index, (name, surface)) in [
        ("Slate", [29, 40, 54, 255]),
        ("Paper", [255, 249, 237, 255]),
        ("High contrast", [0, 0, 0, 255]),
    ]
    .into_iter()
    .enumerate()
    {
        if index > 0 {
            for key in [Key::Enter, Key::ArrowDown, Key::Enter] {
                gallery.press_key(key);
                gallery.frame();
            }
        }
        let nodes = gallery.app().semantics_nodes();
        let picker = nodes
            .iter()
            .find(|node| node.role == Role::ComboBox && node.label.as_deref() == Some("Theme"))
            .expect("the gallery has a named theme picker");
        assert!(picker.focused);
        assert_eq!(picker.value.as_deref(), Some(name));
        assert_eq!(gallery.pixel(899, 0), Some(surface), "{name}");
        gallery.assert_matches_full_repaint();
    }
}
