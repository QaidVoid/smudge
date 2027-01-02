use super::{Combinator, Condition, InteractionState, Part, parse_selectors};

#[test]
fn selectors_record_node_tests_and_specificity_in_cascade_order() {
    let selectors = parse_selectors(
        ":root .nav > button.primary:hover:active:checked::selection, *:indeterminate:expanded",
        None,
    )
    .unwrap();
    let button = &selectors[0];
    assert_eq!(button.specificity, (6, 2));
    assert_eq!(
        &*button.combinators,
        &[Combinator::Descendant, Combinator::Child]
    );
    assert!(button.compounds[0].root);
    assert_eq!(&*button.compounds[1].classes[0], "nav");
    let leaf = &button.compounds[2];
    assert_eq!(leaf.name.as_deref(), Some("button"));
    assert_eq!(&*leaf.classes[0], "primary");
    assert_eq!(
        leaf.interactions,
        InteractionState::Hover as u8 | InteractionState::Active as u8
    );
    assert_eq!(leaf.conditions, Condition::Checked as u8);
    assert_eq!(leaf.part, Some(Part::Selection));
    assert_eq!(selectors[1].specificity, (2, 0));
    assert_eq!(
        selectors[1].compounds[0].conditions,
        Condition::Indeterminate as u8 | Condition::Expanded as u8,
    );
}

#[test]
fn not_counts_its_most_specific_test_and_keeps_states_apart() {
    let selectors = parse_selectors(
        "button:not( .a.b , panel:CHECKED, :hover,:disabled ):not(:first-child)::selection, a",
        None,
    )
    .unwrap();
    assert_eq!(selectors.len(), 2, "its commas do not end the selector");
    let subject = &selectors[0].compounds[0];
    assert_eq!(selectors[0].specificity, (3, 2));
    assert_eq!(subject.part, Some(Part::Selection));
    assert_eq!(
        subject.absent,
        InteractionState::Hover as u8 | InteractionState::Disabled as u8
    );
    assert_eq!((subject.interactions, subject.conditions), (0, 0));
    let [classes, panel, first] = &*subject.excluded else {
        panic!("three tests besides the states");
    };
    assert_eq!(classes.classes.len(), 2);
    assert_eq!(panel.name.as_deref(), Some("panel"));
    assert_eq!(panel.conditions, Condition::Checked as u8);
    assert_eq!(first.conditions, Condition::FirstChild as u8);
}

#[test]
fn nesting_keeps_what_not_leaves_out_on_both_sides() {
    let parents = parse_selectors("button:not(.a, :hover)", None).unwrap();
    let nested = parse_selectors("&:not(.b, :active)", Some(&parents)).unwrap();
    let [subject] = &*nested[0].compounds else {
        panic!("one element");
    };
    assert_eq!(subject.excluded.len(), 2);
    assert_eq!(
        subject.absent,
        InteractionState::Hover as u8 | InteractionState::Active as u8
    );
    assert!(parse_selectors("button:not(&)", Some(&parents)).is_err());
}

#[test]
fn bare_and_child_relative_nesting_and_explicit_nesting_share_parent_list_specificity() {
    let parents = parse_selectors("dialog, panel.compact", None).unwrap();
    let selectors = parse_selectors("button, > button, &:disabled", Some(&parents)).unwrap();
    assert_eq!(selectors.len(), 6);
    for selector in &selectors {
        assert_eq!(
            selector.specificity,
            if selector.compounds.len() == 1 {
                (2, 1)
            } else {
                (1, 2)
            }
        );
    }
    assert_eq!(&*selectors[0].combinators, &[Combinator::Descendant]);
    assert_eq!(&*selectors[2].combinators, &[Combinator::Child]);
    assert_eq!(selectors[4].compounds[0].name.as_deref(), Some("dialog"));
    assert_eq!(
        selectors[4].compounds[0].interactions,
        InteractionState::Disabled as u8
    );
}

#[test]
fn parent_references_expand_in_nonleading_compounds_and_preserve_ancestor_relations() {
    let parents = parse_selectors("window > .a, panel .b", None).unwrap();
    let selectors = parse_selectors(".scope &.focused > &::link", Some(&parents)).unwrap();
    assert_eq!(selectors.len(), 4);
    let crossed = &selectors[1];
    assert_eq!(&*crossed.compounds[0].classes[0], "scope");
    assert_eq!(crossed.compounds[1].name.as_deref(), Some("window"));
    assert_eq!(&*crossed.compounds[2].classes[1], "a");
    assert_eq!(crossed.compounds[3].name.as_deref(), Some("panel"));
    assert_eq!(crossed.compounds[4].part, Some(Part::Link));
    assert_eq!(
        &*crossed.combinators,
        &[
            Combinator::Descendant,
            Combinator::Child,
            Combinator::Child,
            Combinator::Descendant
        ],
    );
}

#[test]
fn multiple_parent_references_on_one_subject_keep_all_tests_and_their_specificity() {
    let parents = parse_selectors(".a, .b", None).unwrap();
    let selectors = parse_selectors("&&", Some(&parents)).unwrap();
    assert_eq!(selectors.len(), 4);
    assert_eq!(
        &*selectors[1].compounds[0].classes,
        &["a".into(), "b".into()]
    );
    assert_eq!(selectors[1].specificity, (2, 0));
    let parent = parse_selectors("dialog", None).unwrap();
    let conflicting = parse_selectors("button&", Some(&parent)).unwrap();
    assert!(conflicting[0].compounds[0].impossible);
    assert_eq!(conflicting[0].specificity, (0, 2));
}

#[test]
fn nested_pseudo_elements_cannot_become_ancestor_tests() {
    let parent = parse_selectors("input::placeholder", None).unwrap();
    assert!(parse_selectors("label", Some(&parent)).is_err());
    assert_eq!(
        parse_selectors("&", Some(&parent)).unwrap()[0].compounds[0].part,
        Some(Part::Placeholder)
    );
}

#[test]
fn css_identifier_escapes_and_non_ascii_names_keep_their_identity() {
    let selectors = parse_selectors(r"\000062 utton.\31 st.日本語:FoCuS-Visible", None).unwrap();
    let compound = &selectors[0].compounds[0];
    assert_eq!(compound.name.as_deref(), Some("button"));
    assert_eq!(&*compound.classes, &["1st".into(), "日本語".into()]);
    assert_eq!(compound.interactions, InteractionState::FocusVisible as u8);
}

#[test]
fn unsupported_or_incomplete_selectors_have_diagnostics_and_close_hint() {
    for source in [
        "#name",
        "button + label",
        "button ~ label",
        "button[id]",
        "button:is(.x)",
        "button::placeholder > input",
        "a::link:hover",
        "a,",
        "a >",
        "> a",
        "&",
        "button,,label",
        ".1bad",
        "button*",
        "button:not",
        "button:not()",
        "button:not(",
        "button:not(.a",
        "button:not (.a)",
        "button:not(.a,)",
        "button:not(.a .b)",
        "button:not(> .a)",
        "button:not(:not(.a))",
        "button:not(::selection)",
        "button:not(.a:hover)",
        "button:not(:hover:active)",
        "button:hover(.a)",
    ] {
        assert!(parse_selectors(source, None).is_err(), "{source}");
    }
    assert!(
        parse_selectors("a:hvoer", None)
            .unwrap_err()
            .contains("'hover'")
    );
}

#[test]
fn hostile_cross_products_and_recursive_specificity_are_bounded() {
    let parents = parse_selectors(".a, .b, .c, .d, .e, .f, .g, .h, .i, .j", None).unwrap();
    assert!(
        parse_selectors("&&&&&&", Some(&parents))
            .unwrap_err()
            .contains("limit")
    );
    let mut parents = parse_selectors(".a", None).unwrap();
    for _ in 0..31 {
        parents = parse_selectors("&&", Some(&parents)).unwrap();
        assert_eq!(
            parents[0].compounds[0].classes.len(),
            parents[0].specificity.0 as usize
        );
        if parents[0].specificity.0 >= 32_768 {
            assert!(parse_selectors("&&", Some(&parents)).is_err());
            return;
        }
    }
    panic!("nesting work must stop before selector growth becomes unbounded");
}

#[test]
fn repeated_same_node_nesting_diagnoses_specificity_overflow() {
    let mut parents = parse_selectors(":hover", None).unwrap();
    for _ in 0..31 {
        parents = parse_selectors("&&", Some(&parents)).unwrap();
    }
    assert_eq!(parents[0].specificity, (1 << 31, 0));
    let error = parse_selectors("&&", Some(&parents)).unwrap_err();
    assert!(error.contains("specificity"));
}

#[test]
fn a_selector_comment_does_not_become_a_descendant_combinator_or_merge_names() {
    let selectors = parse_selectors("panel/**/.root >/**/./**/child/**/ label", None).unwrap();
    assert_eq!(selectors[0].compounds[0].name.as_deref(), Some("panel"));
    assert_eq!(&*selectors[0].compounds[0].classes, &["root".into()]);
    assert_eq!(&*selectors[0].compounds[1].classes, &["child".into()]);
    assert_eq!(
        &*selectors[0].combinators,
        &[Combinator::Child, Combinator::Descendant]
    );
    assert!(parse_selectors("pan/**/el", None).is_err());
}

#[test]
fn separate_complex_parents_on_one_subject_keep_independent_ancestry_constraints() {
    let parents = parse_selectors("dialog > .a, panel .b", None).unwrap();
    let nested = parse_selectors("&&.c", Some(&parents)).unwrap();
    assert_eq!(nested.len(), 4);
    let crossed = &nested[1];
    assert_eq!(crossed.compounds[0].name.as_deref(), Some("dialog"));
    assert_eq!(&*crossed.combinators, &[Combinator::Child]);
    let subject = &crossed.compounds[1];
    assert_eq!(&*subject.classes, &["c".into(), "a".into(), "b".into()]);
    assert_eq!(subject.additional_ancestors.len(), 1);
    let extra = &subject.additional_ancestors[0];
    assert_eq!(extra.compounds[0].name.as_deref(), Some("panel"));
    assert_eq!(&*extra.combinators, &[Combinator::Descendant]);
    assert!(nested[0].compounds[1].additional_ancestors.is_empty());
    assert_eq!(crossed.specificity, (3, 2));
}
