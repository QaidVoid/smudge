use std::rc::Rc;

use super::{Index, MediaEnvironment, Stylesheet};
use crate::theme::ColorScheme;

#[test]
fn only_unconditional_default_buckets_are_shared_until_the_last_sheet_is_released() {
    let sheet = Stylesheet::parse("tile.css", "tile { opacity: 1; }");
    let other = Stylesheet::parse(
        "label.css",
        "@media (prefers-color-scheme: dark) { label { opacity: 0.5; } }",
    );
    let mut first = Index::default();
    first.register_default(sheet.clone());
    let shared = Rc::downgrade(&first.sources[0].buckets);
    first.register_default(other.clone());
    let light = Rc::downgrade(&first.sources[0].buckets);
    first.set_media_environment(MediaEnvironment::new(
        ColorScheme::Dark,
        false,
        false,
        false,
    ));
    assert!(light.upgrade().is_none());
    assert!(shared.ptr_eq(&Rc::downgrade(&first.sources[1].buckets)));
    first.replace_desktop(vec![sheet.clone()]);
    let desktop = Rc::downgrade(&first.sources[2].buckets);
    assert!(!shared.ptr_eq(&desktop));
    let slot = first.reserve_app();
    first.replace_app(slot, sheet.clone());
    assert!(!shared.ptr_eq(&Rc::downgrade(&first.sources[3].buckets)));
    first.replace_desktop(Vec::new());
    assert!(desktop.upgrade().is_none());
    drop(first);

    let mut second = Index::default();
    second.register_default(other);
    second.register_default(sheet.clone());
    assert!(shared.ptr_eq(&Rc::downgrade(&second.sources[1].buckets)));
    drop(sheet);
    drop(second);
    assert!(shared.upgrade().is_none());
}
