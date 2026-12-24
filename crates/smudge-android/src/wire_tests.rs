use std::collections::BTreeMap;

use super::{METHODS, READER};

const NATIVE: &str = include_str!("../java/dev/smudge/Native.java");
const REPLAY: &str = include_str!("../java/dev/smudge/Replay.java");
const MOTION: &str = include_str!("../java/dev/smudge/Motion.java");
const INPUT: &str = include_str!("../java/dev/smudge/SmudgeInput.java");
const CONNECTION: &str = include_str!("../java/dev/smudge/SmudgeConnection.java");
const MENU: &str = include_str!("../java/dev/smudge/SmudgeMenu.java");
const WIRE: &str = include_str!("wire.rs");

/// The numbers that `source` declares on lines starting with `prefix`, whose
/// name is the last word before the equals sign or the colon.
fn numbers(source: &str, prefix: &str) -> BTreeMap<String, i32> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix(prefix))
        .filter_map(|line| line.trim_end_matches(';').split_once(" = "))
        .filter_map(|(name, value)| {
            let name = name.split(':').next()?;
            Some((String::from(name), value.parse().ok()?))
        })
        .collect()
}

#[test]
fn java_and_rust_agree_on_every_number() {
    let rust = numbers(WIRE, "pub(crate) const ");
    let mut java = numbers(REPLAY, "static final int ");
    java.append(&mut numbers(MOTION, "static final int "));
    java.append(&mut numbers(INPUT, "static final int "));
    java.append(&mut numbers(CONNECTION, "static final int "));
    java.append(&mut numbers(MENU, "static final int "));
    assert_eq!(rust.len(), 133, "a constant was added, or one is not read");
    assert_eq!(java, rust);
}

#[test]
fn every_request_has_a_bit_of_its_own() {
    let requests = WIRE.split_once("pub(crate) const FRAME:");
    let requests = requests.and_then(|(_, rest)| rest.split_once("pub(crate) const MENU_CUT"));
    let (requests, _) = requests.expect("the requests");
    let mut taken = super::FRAME;
    for (name, bit) in numbers(requests, "pub(crate) const ") {
        assert_eq!((bit.count_ones(), taken & bit), (1, 0), "{name}");
        taken |= bit;
    }
    assert_ne!(taken & super::LIMITED, 0);
}

#[test]
fn java_declares_every_method_with_its_signature() {
    let code = |name: &str| match name {
        "int" => "I",
        "long" => "J",
        "float" => "F",
        "boolean" => "Z",
        "byte[]" => "[B",
        "int[]" => "[I",
        "long[]" => "[J",
        "float[]" => "[F",
        "void" => "V",
        "String" => "Ljava/lang/String;",
        "View" => "Landroid/view/View;",
        "Bundle" => "Landroid/os/Bundle;",
        "AccessibilityNodeInfo" => "Landroid/view/accessibility/AccessibilityNodeInfo;",
        "ByteBuffer" => "Ljava/nio/ByteBuffer;",
        _ => panic!("the test does not know the type {name}"),
    };
    let declared: Vec<_> = NATIVE
        .lines()
        .filter_map(|line| line.trim().strip_prefix("static native "))
        .map(|line| {
            let (result, rest) = line.split_once(' ').expect("a result");
            let (name, rest) = rest.split_once('(').expect("parameters");
            let parameters: String = rest
                .trim_end_matches(");")
                .split(", ")
                .filter_map(|parameter| parameter.split(' ').next())
                .filter(|kind| !kind.is_empty())
                .map(code)
                .collect();
            (
                String::from(name),
                format!("({parameters}){}", code(result)),
            )
        })
        .collect();
    let text = |text: &std::ffi::CStr| String::from(text.to_str().expect("plain text"));
    let registered: Vec<_> = METHODS
        .iter()
        .chain(&READER)
        .map(|(name, signature)| (text(name), text(signature)))
        .collect();
    assert_eq!(declared, registered);
}
