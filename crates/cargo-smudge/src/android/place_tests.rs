use std::path::{Path, PathBuf};
use std::process::Command;

use super::check;

/// A folder of its own, which goes away again.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("smudge place {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        Folder(dir.canonicalize().expect("its path"))
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn file(&self, path: &str, text: &str) -> PathBuf {
        let path = self.at(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(&path, text).expect("a file");
        path
    }

    /// What is said about the key at `key` for the project in `app`, when a
    /// build writes to `target`.
    fn check(&self, key: &str) -> Result<PathBuf, String> {
        self.file("app/Cargo.toml", "");
        check(&self.at(key), &[&self.at("app")], &[&self.at("target")])
    }

    fn refuses(&self, key: &str, reason: &str) {
        let error = self.check(key).expect_err(key);
        assert!(error.contains(reason), "{key}: {error}");
    }

    fn git(&self, dir: &str, args: &[&str]) {
        let done = Command::new("git")
            .arg("-C")
            .arg(self.at(dir))
            .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git");
        assert!(done.status.success(), "{args:?}: {done:?}");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_key_beside_the_project_is_taken_by_its_real_path() {
    let folder = Folder::new("beside");
    let key = folder.file("keys/a.p12", "");
    assert_eq!(folder.check("keys/../keys/a.p12"), Ok(key));
}

#[test]
fn a_key_that_the_build_would_remove_is_refused() {
    let folder = Folder::new("target");
    folder.file("target/android/signed/app.aab", "");
    folder.refuses("target/android/signed/app.aab", "a build removes");
    folder.refuses("target/../target/android/signed/app.aab", "a build removes");
}

#[cfg(unix)]
#[test]
fn a_build_folder_behind_a_link_holds_no_key_either() {
    let folder = Folder::new("linked target");
    folder.file("big/android/a.p12", "");
    std::os::unix::fs::symlink(folder.at("big"), folder.at("target")).expect("a link");
    folder.refuses("big/android/a.p12", "a build removes");
    let to_come = check(
        &folder.at("big/android/a.p12"),
        &[&folder.at("app")],
        &[&folder.at("target/android/not yet")],
    );
    assert!(to_come.is_ok(), "{to_come:?}");
}

#[cfg(unix)]
#[test]
fn a_way_through_the_project_counts() {
    let folder = Folder::new("way");
    folder.file("keys/a.p12", "");
    folder.file("app/.jj/repo/x", "");
    let link = std::os::unix::fs::symlink::<PathBuf, PathBuf>;
    link("../keys".into(), folder.at("app/keys")).expect("a link");
    link("app/keys".into(), folder.at("outside")).expect("a link");
    link("keys/a.p12".into(), folder.at("a.p12")).expect("a link");
    folder.refuses("app/keys/a.p12", "lies in the project");
    folder.refuses("outside/a.p12", "lies in the project");
    assert_eq!(folder.check("a.p12"), Ok(folder.at("keys/a.p12")));
}

#[cfg(unix)]
#[test]
fn a_key_with_a_second_name_is_refused() {
    let folder = Folder::new("names");
    let key = folder.file("keys/a.p12", "");
    std::fs::hard_link(key, folder.at("keys/b.p12")).expect("a name");
    folder.refuses("keys/a.p12", "2 names");
}

#[test]
fn every_repository_around_the_project_counts() {
    for mark in [".git", ".jj", ".hg", ".svn", ".sl"] {
        let folder = Folder::new(&format!("around{mark}"));
        folder.file(&format!("app/{mark}/x"), "");
        folder.file("app/keys/a.p12", "");
        folder.refuses("app/keys/a.p12", "lies in the project");
        folder.file("keys/a.p12", "");
        assert!(folder.check("keys/a.p12").is_ok());
        folder.file(&format!("{mark}/x"), "");
        folder.refuses("keys/a.p12", "lies in the repository at");
    }
}

#[test]
fn a_repository_around_the_project_that_leaves_the_key_out_allows_it() {
    let folder = Folder::new("home");
    folder.git(".", &["init", "--quiet"]);
    folder.file("keys/a.p12", "");
    folder.refuses("keys/a.p12", "lies in the project");
    folder.file("app/.git/x", "");
    assert!(folder.check("keys/a.p12").is_ok());
    folder.git(".", &["add", "keys/a.p12"]);
    folder.refuses("keys/a.p12", "git tracks the key");
}

#[test]
fn a_second_checkout_leads_to_the_first_one() {
    let folder = Folder::new("checkouts");
    folder.file("main/keys/a.p12", "");
    folder.git("main", &["init", "--quiet"]);
    folder.git("main", &["commit", "--quiet", "--allow-empty", "-m", "a"]);
    folder.git("main", &["worktree", "add", "--quiet", "../app"]);
    folder.refuses("main/keys/a.p12", "lies in the project");

    let folder = Folder::new("workspaces");
    folder.file("main/keys/a.p12", "");
    folder.file("main/.jj/repo/x", "");
    folder.file("app/.jj/repo", "../../main/.jj/repo");
    folder.refuses("main/keys/a.p12", "lies in the project");
    folder.file("app/.jj/repo", "../../gone/.jj/repo");
    folder.refuses("main/keys/a.p12", "does not lead to a repository");
}

#[test]
fn what_is_no_file_is_no_key() {
    let folder = Folder::new("nothing");
    folder.file("keys/a.p12", "");
    folder.refuses("keys", "is no file");
    assert!(folder.check("keys/b.p12").is_err());
    assert!(check(Path::new(""), &[&folder.0], &[]).is_err());
}

#[test]
fn an_app_outside_of_its_workspace_counts_with_both_folders() {
    let folder = Folder::new("apart");
    for dir in ["space", "all/app"] {
        folder.file(&format!("{dir}/Cargo.toml"), "");
    }
    let own = [&*folder.at("space"), &*folder.at("all/app")];
    let said = |key: &str| check(&folder.file(key, ""), &own, &[]);
    for key in ["space/a.p12", "all/app/a.p12"] {
        let error = said(key).expect_err(key);
        assert!(error.contains("lies in the project"), "{key}: {error}");
    }
    assert!(said("all/keys/a.p12").is_ok());
    folder.file("all/.jj/repo/x", "");
    let error = said("all/keys/a.p12").expect_err("its repository");
    assert!(error.contains("lies in the project"), "{error}");
    assert!(said("keys/a.p12").is_ok());
}
