#[cfg(unix)]
use std::path::PathBuf;

use super::Locations;

#[test]
fn an_override_selects_one_startup_relative_file_or_disables_loading() {
    let cwd = std::env::current_dir().expect("test directory");
    for os in ["windows", "linux", "macos", "freebsd"] {
        for (value, expected) in [("one.css", vec![cwd.join("one.css")]), ("none", Vec::new())] {
            let selection = Locations::discover(os, |key| {
                assert_eq!(key, "SMUDGE_THEME");
                Some(value.into())
            });
            assert_eq!(selection.paths, expected);
        }
    }
}

#[cfg(unix)]
#[test]
fn xdg_directories_are_absolute_and_ordered_from_lowest_priority_to_highest() {
    for os in ["linux", "freebsd", "openbsd", "netbsd", "dragonfly"] {
        let selection = Locations::discover(os, |key| {
            Some(
                match key {
                    "SMUDGE_THEME" => "",
                    "XDG_CONFIG_DIRS" => "/a:relative::/b",
                    "XDG_CONFIG_HOME" => "/user",
                    _ => return None,
                }
                .into(),
            )
        });
        assert_eq!(
            selection.paths,
            ["/b", "/a", "/user"].map(|dir| PathBuf::from(dir).join("smudge/theme.css"))
        );
        let fallback = Locations::discover(os, |key| {
            Some(
                match key {
                    "XDG_CONFIG_DIRS" => "",
                    "XDG_CONFIG_HOME" => "relative",
                    "HOME" => "/user",
                    _ => return None,
                }
                .into(),
            )
        });
        assert_eq!(
            fallback.paths,
            ["/etc/xdg", "/user/.config"].map(|dir| PathBuf::from(dir).join("smudge/theme.css"))
        );
        assert_eq!(
            Locations::discover(os, |_| None).paths,
            [PathBuf::from("/etc/xdg/smudge/theme.css")]
        );
    }
}

#[test]
fn roaming_data_and_application_support_do_not_use_xdg_settings() {
    let base = std::env::current_dir().expect("test directory");
    for (os, key, path) in [
        ("windows", "APPDATA", "smudge/theme.css"),
        (
            "macos",
            "HOME",
            "Library/Application Support/smudge/theme.css",
        ),
    ] {
        let selection = Locations::discover(os, |name| {
            (name == key).then(|| base.clone().into_os_string())
        });
        assert_eq!(selection.paths, [base.join(path)]);
        assert!(Locations::discover(os, |_| Some("".into())).is_empty());
    }
}
