use super::*;

#[test]
fn every_text_has_a_name_of_its_own_that_a_catalog_can_hold() {
    let mut names: Vec<&str> = WidgetText::ALL.iter().map(|text| text.id()).collect();
    for name in &names {
        let fits = |byte: u8| byte.is_ascii_lowercase() || byte == b'-';
        assert!(
            name.starts_with("smudge-") && name.bytes().all(fits),
            "{name}"
        );
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), WidgetText::ALL.len());
}

#[test]
fn a_value_that_looks_like_a_place_is_not_filled_again() {
    let text = WidgetText::DOCK_MOVED_LEFT.with(&[("panel", "{other}"), ("other", "Files")]);
    assert_eq!(text, "{other} moved to the left of Files");
}
