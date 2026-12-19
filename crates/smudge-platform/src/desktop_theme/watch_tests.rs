//! Native theme changes applied through a headless application.
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use smudge_core::widget::panel;
use smudge_test::Harness;

use super::{DesktopTheme, Locations};

struct Directory(PathBuf);

impl Directory {
    fn create(case: &str) -> Self {
        let root = std::env::current_exe()
            .expect("test binary")
            .with_file_name(format!("smudge-theme-{case}-{}", std::process::id()));
        fs::create_dir(&root).expect("fresh theme directory");
        Self(root)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn locations(root: &Path) -> Locations {
    Locations::from_env(|key| (key == "SMUDGE_THEME").then(|| root.join("theme.css").into()))
}

fn window() -> Harness {
    Harness::new(20.0, 20.0, 1.0, || panel().style_name("tile"))
}

fn check(h: &mut Harness, rgb: [u8; 3]) {
    h.frame();
    let [r, g, b] = rgb;
    assert_eq!(h.pixel(10, 10), Some([r, g, b, 255]));
    h.assert_matches_full_repaint();
}

#[test]
fn focus_compares_both_import_time_and_length_and_tracks_missing_files() {
    let dir = Directory::create("focus");
    let root = dir.0.join("theme.css");
    let child = dir.0.join("palette.css");
    fs::write(&root, "@import 'palette.css';").expect("write theme");
    let write = |color, seconds| {
        fs::write(&child, format!("tile {{ background: {color} }}")).expect("write palette");
        File::options()
            .write(true)
            .open(&child)
            .expect("open palette")
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
            .expect("set edit time");
    };
    let mut h = window();
    let mut theme = DesktopTheme {
        locations: locations(&dir.0),
        files: Default::default(),
        #[cfg(target_os = "linux")]
        watcher: None,
    };
    write("red", 1000);
    theme.reload(h.app());
    check(&mut h, [255, 0, 0]);
    assert!(!theme.focused(h.app()));
    write("blue", 1000);
    assert!(theme.focused(h.app()));
    check(&mut h, [0, 0, 255]);
    write("#f00", 2000);
    assert!(theme.focused(h.app()));
    check(&mut h, [255, 0, 0]);
    fs::remove_file(&child).expect("delete imported file");
    assert!(theme.focused(h.app()));
    check(&mut h, [255; 3]);
    write("green", 3000);
    assert!(theme.focused(h.app()));
    check(&mut h, [0, 128, 0]);
    fs::remove_file(&root).expect("delete root");
    assert!(theme.focused(h.app()));
    check(&mut h, [255; 3]);
    write("red", 4000);
    assert!(!theme.focused(h.app()));
}

#[cfg(target_os = "linux")]
mod live {
    use super::*;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::time::Instant;

    fn start(locations: Locations, h: &mut Harness) -> (DesktopTheme, Receiver<Instant>) {
        let (tx, rx) = mpsc::channel();
        let theme = DesktopTheme::start(locations, h.app(), move || {
            let _ = tx.send(Instant::now());
        });
        (theme, rx)
    }

    fn reload(rx: &Receiver<Instant>, theme: &mut DesktopTheme, h: &mut Harness) -> Instant {
        let wake = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("live theme edit");
        assert!(theme.reload(h.app()));
        wake
    }

    #[test]
    fn replacing_an_import_and_root_restyles_then_retires_the_old_watch() {
        let dir = Directory::create("rename");
        let root = dir.0.join("theme.css");
        let parts = dir.0.join("parts");
        fs::create_dir(&parts).expect("palette directory");
        let palette = parts.join("palette.css");
        fs::write(&root, "@import 'parts/palette.css';").expect("theme");
        fs::write(&palette, "tile { background: red }").expect("palette");
        let mut h = window();
        let (mut theme, rx) = start(locations(&dir.0), &mut h);
        check(&mut h, [255, 0, 0]);
        let replacement = dir.0.join("staged.css");
        fs::write(&replacement, "tile { background: blue }").expect("stage edit");
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        );
        let before = Instant::now();
        fs::rename(&replacement, &palette).expect("replace palette");
        assert!(reload(&rx, &mut theme, &mut h) >= before + Duration::from_millis(50));
        check(&mut h, [0, 0, 255]);
        fs::write(&replacement, "tile { background: green }").expect("stage theme");
        fs::rename(&replacement, &root).expect("replace theme");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 128, 0]);
        fs::write(&palette, "tile { background: red }").expect("edit retired palette");
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        );
        drop(theme);
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn incomplete_watches_keep_the_focus_check_for_other_locations() {
        let dir = Directory::create("partial");
        let folder = dir.0.join("user/smudge");
        let root = folder.join("theme.css");
        fs::create_dir_all(&folder).expect("user theme directory");
        fs::write(&root, "tile { background: red }").expect("user theme");
        let alternate = dir.0.join("alternate.css");
        fs::hard_link(&root, &alternate).expect("alternate name outside the watched directory");
        let roots = Locations::from_env(|key| match key {
            "XDG_CONFIG_HOME" => Some(dir.0.join("user").into()),
            "XDG_CONFIG_DIRS" => Some(dir.0.join("x".repeat(256)).into()),
            _ => None,
        });
        let mut h = window();
        let (mut theme, rx) = start(roots, &mut h);
        check(&mut h, [255, 0, 0]);
        fs::write(&alternate, "tile { background: blue }").expect("edit under alternate name");
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        );
        assert!(!theme.focused(h.app()));
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 0, 255]);
    }

    #[test]
    fn focus_during_a_save_waits_for_the_finished_file() {
        use std::io::Write as _;

        for name in ["alias.css", "config/theme.css"] {
            let dir = Directory::create(if name == "alias.css" {
                "save-alias"
            } else {
                "save"
            });
            let config = dir.0.join("config");
            fs::create_dir(&config).expect("config directory");
            let root = config.join("theme.css");
            fs::write(&root, "tile { background: red }").expect("theme");
            fs::hard_link(&root, dir.0.join("alias.css")).expect("second name");
            let mut h = window();
            let (mut theme, rx) = start(locations(&config), &mut h);
            check(&mut h, [255, 0, 0]);

            let mut file = File::create(dir.0.join(name)).expect("truncate theme");
            let focused = Instant::now();
            assert!(!theme.focused(h.app()), "the empty file is not applied");
            file.write_all(b"tile { background: blue }")
                .expect("finish the save");
            drop(file);
            check(&mut h, [255, 0, 0]);
            assert!(reload(&rx, &mut theme, &mut h) >= focused + Duration::from_millis(50));
            check(&mut h, [0, 0, 255]);
            assert!(!theme.focused(h.app()));
            assert_eq!(
                rx.recv_timeout(Duration::from_millis(100)),
                Err(RecvTimeoutError::Timeout),
                "one save reloads once"
            );
        }
    }

    #[test]
    fn focus_shows_an_edit_through_another_hard_link_of_a_watched_file() {
        for imported in [false, true] {
            let dir = Directory::create(if imported { "alias-import" } else { "alias" });
            let config = dir.0.join("config");
            let elsewhere = dir.0.join("elsewhere");
            for path in [&config, &elsewhere] {
                fs::create_dir(path).expect("directory");
            }
            let root = config.join("theme.css");
            let edited = if imported {
                fs::write(&root, "@import 'palette.css';").expect("theme");
                config.join("palette.css")
            } else {
                root.clone()
            };
            fs::write(&edited, "tile { background: red }").expect("rules");
            let alias = elsewhere.join("alias.css");
            fs::hard_link(&edited, &alias).expect("second name in an unwatched directory");

            let mut h = window();
            let (mut theme, rx) = start(locations(&config), &mut h);
            check(&mut h, [255, 0, 0]);
            assert!(!theme.focused(h.app()));

            fs::write(&alias, "tile { background: blue; unknown: 1 }").expect("edit alias");
            assert_eq!(
                rx.recv_timeout(Duration::from_millis(100)),
                Err(RecvTimeoutError::Timeout)
            );
            check(&mut h, [255, 0, 0]);
            let before = Instant::now();
            assert!(!theme.focused(h.app()));
            assert!(reload(&rx, &mut theme, &mut h) >= before + Duration::from_millis(50));
            check(&mut h, [0, 0, 255]);
            #[cfg(feature = "_devtools")]
            assert_eq!(h.app().desktop_theme_status().diagnostics.len(), 1);

            assert!(!theme.focused(h.app()));
            assert_eq!(
                rx.recv_timeout(Duration::from_millis(100)),
                Err(RecvTimeoutError::Timeout),
                "an unchanged focus schedules no reload"
            );
            assert_eq!(h.frame().nodes_painted, 0, "an unchanged focus is idle");

            let before = Instant::now();
            fs::write(&edited, "tile { background: green }").expect("edit watched name");
            assert!(reload(&rx, &mut theme, &mut h) >= before + Duration::from_millis(50));
            check(&mut h, [0, 128, 0]);
            assert!(!theme.focused(h.app()));
        }
    }

    #[test]
    fn switching_a_configuration_directory_link_follows_only_the_new_target() {
        use std::os::unix::fs::symlink;

        let dir = Directory::create("profile");
        let config = dir.0.join("config");
        let a = dir.0.join("a");
        let b = dir.0.join("b");
        for path in [&config, &a, &b] {
            fs::create_dir(path).expect("profile directory");
        }
        fs::write(a.join("theme.css"), "tile { background: red }").expect("first profile");
        fs::write(b.join("theme.css"), "tile { background: blue }").expect("second profile");
        let current = config.join("smudge");
        symlink(&a, &current).expect("select first profile");
        let roots = Locations::from_env(|key| match key {
            "XDG_CONFIG_HOME" => Some(config.clone().into()),
            "XDG_CONFIG_DIRS" => Some(dir.0.join("system").into()),
            _ => None,
        });
        let mut h = window();
        let (mut theme, rx) = start(roots, &mut h);
        check(&mut h, [255, 0, 0]);
        let staged = config.join("next");
        symlink(&b, &staged).expect("stage second profile");
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        );
        fs::rename(&staged, &current).expect("switch profile atomically");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 0, 255]);
        fs::write(a.join("theme.css"), "").expect("edit retired profile");
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        );
        fs::write(b.join("theme.css"), "tile { background: green }").expect("live profile");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 128, 0]);
    }

    #[test]
    fn a_dangling_configuration_link_follows_the_creation_of_its_target() {
        use std::os::unix::fs::symlink;

        let dir = Directory::create("dangling");
        let config = dir.0.join("config");
        let profiles = dir.0.join("profiles");
        fs::create_dir(&config).expect("config directory");
        fs::create_dir(&profiles).expect("profiles directory");
        symlink("../profiles/active", config.join("smudge")).expect("select missing profile");
        let roots = Locations::from_env(|key| match key {
            "XDG_CONFIG_HOME" => Some(config.clone().into()),
            "XDG_CONFIG_DIRS" => Some(dir.0.join("system").into()),
            _ => None,
        });
        let mut h = window();
        let (mut theme, rx) = start(roots, &mut h);
        check(&mut h, [255; 3]);
        let target = profiles.join("active");
        fs::create_dir(&target).expect("create missing profile");
        reload(&rx, &mut theme, &mut h);
        fs::write(target.join("theme.css"), "tile { background: green }").expect("create theme");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 128, 0]);
    }

    #[test]
    fn a_link_inside_a_relative_target_is_resolved_before_its_parent_step() {
        use std::os::unix::fs::symlink;

        let dir = Directory::create("chain");
        let config = dir.0.join("config");
        let profiles = dir.0.join("profiles");
        fs::create_dir(&config).expect("config directory");
        for (name, color) in [("a", "red"), ("b", "blue")] {
            let profile = profiles.join(name);
            fs::create_dir_all(profile.join("nested")).expect("profile tree");
            fs::write(
                profile.join("theme.css"),
                format!("tile {{ background: {color} }}"),
            )
            .expect("profile theme");
        }
        let current = profiles.join("current");
        symlink("a/nested", &current).expect("select first profile");
        symlink("../profiles/current/..", config.join("smudge")).expect("select parent of link");
        let mut h = window();
        let (mut theme, rx) = start(locations(&config.join("smudge")), &mut h);
        check(&mut h, [255, 0, 0]);
        let staged = profiles.join("next");
        symlink("b/nested", &staged).expect("stage link");
        fs::rename(&staged, &current).expect("replace middle link");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 0, 255]);
        fs::write(profiles.join("b/theme.css"), "tile { background: green }")
            .expect("edit profile");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 128, 0]);
    }

    #[test]
    fn a_file_link_chain_follows_retargeting_and_recovers_after_a_cycle() {
        use std::os::unix::fs::symlink;

        let dir = Directory::create("file-chain");
        let current = dir.0.join("current.css");
        let staged = dir.0.join("next.css");
        fs::write(dir.0.join("a.css"), "tile { background: red }").expect("first target");
        fs::write(dir.0.join("b.css"), "tile { background: blue }").expect("second target");
        symlink("a.css", &current).expect("select first theme");
        symlink("current.css", dir.0.join("theme.css")).expect("link to current theme");
        let mut h = window();
        let (mut theme, rx) = start(locations(&dir.0), &mut h);
        check(&mut h, [255, 0, 0]);
        symlink("current.css", &staged).expect("stage cycle");
        fs::rename(&staged, &current).expect("create cycle");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [255; 3]);
        symlink("b.css", &staged).expect("stage fixed link");
        fs::rename(&staged, &current).expect("resolve cycle");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 0, 255]);
    }

    #[test]
    fn moving_a_higher_directory_removes_and_restores_the_desktop_style() {
        let dir = Directory::create("ancestor");
        let active = dir.0.join("active");
        let retired = dir.0.join("retired");
        let nested = active.join("config/smudge");
        fs::create_dir_all(&nested).expect("initial tree");
        fs::write(nested.join("theme.css"), "tile { background: red }").expect("initial theme");
        let mut h = window();
        let (mut theme, rx) = start(locations(&nested), &mut h);
        check(&mut h, [255, 0, 0]);
        fs::rename(&active, &retired).expect("move higher directory");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [255; 3]);
        fs::write(
            retired.join("config/smudge/theme.css"),
            "tile { background: blue }",
        )
        .expect("edit moved theme");
        fs::rename(&retired, &active).expect("restore higher directory");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 0, 255]);
    }

    #[test]
    fn watch_descends_as_default_directories_appear_and_recovers_from_deletion() {
        let dir = Directory::create("create");
        let folder = dir.0.join("user/smudge");
        let root = folder.join("theme.css");
        let locations = Locations::from_env(|key| match key {
            "XDG_CONFIG_HOME" => Some(dir.0.join("user").into()),
            "XDG_CONFIG_DIRS" => Some(dir.0.join("system").into()),
            _ => None,
        });
        let mut h = window();
        let (mut theme, rx) = start(locations, &mut h);
        check(&mut h, [255; 3]);
        fs::create_dir(dir.0.join("user")).expect("config home");
        reload(&rx, &mut theme, &mut h);
        fs::create_dir(&folder).expect("theme directory");
        reload(&rx, &mut theme, &mut h);
        fs::write(&root, "tile { background: red }").expect("theme");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [255, 0, 0]);
        fs::remove_dir_all(&folder).expect("remove theme directory");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [255; 3]);
        fs::create_dir(&folder).expect("recreate directory");
        fs::write(&root, "tile { background: blue }").expect("replacement theme");
        reload(&rx, &mut theme, &mut h);
        check(&mut h, [0, 0, 255]);
    }
}
