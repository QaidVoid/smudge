//! Tests for the platform-independent modifier behavior.

use super::Modifiers;

/// Every event is moved through dispatch, so a field that makes all of them
/// larger raises this on purpose.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(
        size_of::<super::InputEvent>() <= 104,
        "an input event has grown"
    );
};

#[test]
fn command_follows_the_platform_modifier() {
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let meta = Modifiers {
        meta: true,
        ..Modifiers::default()
    };
    let none = Modifiers::default();

    #[cfg(target_os = "macos")]
    {
        assert!(meta.command());
        assert!(!control.command());
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert!(control.command());
        assert!(!meta.command());
    }
    assert!(!none.command());
}
