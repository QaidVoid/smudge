//! Where a release key may lie.
//!
//! A project is copied, shared and published, and a build removes and
//! replaces files. A key that lies in either of the two gets into the hands
//! of others or is lost, so a release refuses it before it does anything.

use std::path::{Component, Path, PathBuf};

use super::tool;

/// What a version control system leaves in the folder that it looks after.
const MARKS: [&str; 5] = [".git", ".jj", ".hg", ".svn", ".sl"];

/// Returns the place of the key that `named` leads to, for the project that
/// lies in the folders `project` and a build that writes to the folders
/// `built`.
///
/// # Errors
///
/// Returns that there is no such file, or why it must not lie there.
pub(super) fn check(named: &Path, project: &[&Path], built: &[&Path]) -> Result<PathBuf, String> {
    let found = |error| format!("the release key {}: {error}", named.display());
    let path = named.canonicalize().map_err(found)?;
    let data = path.metadata().map_err(found)?;
    if !data.is_file() {
        return Err(format!("the release key {} is no file", named.display()));
    }
    let mut places = way(&std::path::absolute(named).map_err(found)?).map_err(found)?;
    places.push(path.clone());
    let passes = |dir: &Path| places.iter().any(|place| place.starts_with(dir));

    for dir in built {
        let dir = real(dir);
        if passes(&dir) {
            return Err(format!(
                "the release key {} lies in {}, where a build removes and replaces files. \
                 Nothing was removed yet. Move the key to another folder, outside of the project",
                named.display(),
                dir.display()
            ));
        }
    }

    let (mut own, mut around) = (Vec::new(), Vec::new());
    for dir in project {
        let found = repositories(&dir.canonicalize().map_err(found)?)?;
        own.extend(found.0);
        around.extend(found.1);
    }
    if let Some(dir) = own.iter().find(|dir| passes(dir)) {
        return Err(format!(
            "the release key {} lies in the project, at {}. Whoever gets the project gets the \
             key too, so keep it outside",
            named.display(),
            dir.display()
        ));
    }
    for dir in around {
        let only_git = MARKS[1..].iter().all(|mark| !dir.join(mark).exists());
        let holds = if only_git {
            path.starts_with(&dir) && tracks(&dir, &path)
        } else {
            passes(&dir)
        };
        if holds {
            return Err(format!(
                "the release key {} lies in the repository at {}, which is around the project, \
                 and {}. Keep the key outside of that repository",
                named.display(),
                dir.display(),
                if only_git {
                    "git tracks the key or does not say that it leaves it out"
                } else {
                    "may take the key up"
                }
            ));
        }
    }

    if names(&data) > 1 {
        return Err(format!(
            "the release key {} is a file with {} names, and one of the others can lie in the \
             project. Make a copy of it that has only one, and name the copy",
            named.display(),
            names(&data)
        ));
    }
    Ok(path)
}

/// Returns each link that the absolute `path` leads through, and the place
/// where it ends.
///
/// # Errors
///
/// Returns why a folder on the way cannot be read.
fn way(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut path = path.to_path_buf();
    'links: loop {
        let mut at = PathBuf::new();
        let mut parts = path.components();
        while let Some(part) = parts.next() {
            match part {
                Component::ParentDir => {
                    at.pop();
                }
                Component::CurDir => {}
                _ => at.push(part),
            }
            if matches!(part, Component::Normal(_))
                && let Ok(target) = std::fs::read_link(&at)
            {
                found.push(at.parent().unwrap_or(&at).canonicalize()?.join(part));
                at.pop();
                path = at.join(target).join(parts.as_path());
                continue 'links;
            }
        }
        return Ok(found);
    }
}

/// Returns `path` without links in the folders above its last part, also
/// when it does not exist yet.
fn real(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|above| {
            let rest = path.strip_prefix(above).ok()?;
            Some(above.canonicalize().ok()?.join(rest))
        })
        .unwrap_or_else(|| path.to_path_buf())
}

/// Returns the folders that belong to the project at `project`, and those of
/// the repositories around it. The first are the project itself, the nearest
/// repository around it, and the main checkout of that repository.
///
/// # Errors
///
/// Returns that a repository does not say where its main checkout is.
fn repositories(project: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let mut own = vec![project.to_path_buf()];
    let mut around = Vec::new();
    let mut is_nearest = true;
    for dir in project.ancestors() {
        if !MARKS.iter().any(|mark| dir.join(mark).exists()) {
            continue;
        }
        let dirs = if is_nearest { &mut own } else { &mut around };
        is_nearest = false;
        dirs.push(dir.to_path_buf());
        dirs.extend(main_checkouts(dir)?);
    }
    Ok((own, around))
}

/// Returns the folders whose repository the checkout at `dir` shares, which
/// is none when it has a repository of its own.
///
/// # Errors
///
/// Returns which file does not lead to a repository.
fn main_checkouts(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for (mark, file) in [(".git", dir.join(".git")), (".jj", dir.join(".jj/repo"))] {
        if !file.is_file() {
            continue;
        }
        let lost = |error| {
            format!(
                "{} does not lead to a repository, so whether the release key lies in it is not \
                 known: {error}",
                file.display()
            )
        };
        let text = std::fs::read_to_string(&file).map_err(lost)?;
        let to = text.trim().trim_start_matches("gitdir:").trim();
        let store = file.parent().unwrap_or(dir).join(to);
        let store = store.canonicalize().map_err(lost)?;
        let checkout = store
            .ancestors()
            .find(|above| above.file_name().is_some_and(|name| name == mark))
            .and_then(Path::parent);
        found.push(checkout.unwrap_or(&store).to_path_buf());
    }
    Ok(found)
}

/// Whether git tracks the file at `path` in the repository at `dir`. It
/// does, too, when git gives no answer.
fn tracks(dir: &Path, path: &Path) -> bool {
    let mut git = tool("git");
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        git.env_remove(name);
    }
    git.arg("--literal-pathspecs").arg("-C").arg(dir);
    git.args(["ls-files", "--"]).arg(path);
    git.output().map_or(true, |answer| {
        !answer.status.success() || !answer.stdout.is_empty()
    })
}

/// How many names the file with this `data` has.
#[cfg(unix)]
fn names(data: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::nlink(data)
}

/// Answers one name, because the standard library does not tell it here.
#[cfg(not(unix))]
fn names(_data: &std::fs::Metadata) -> u64 {
    1
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
