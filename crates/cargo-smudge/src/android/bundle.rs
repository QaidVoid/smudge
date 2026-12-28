//! The app bundle, from which Google Play makes the APK for each device.

use std::path::{Path, PathBuf};

use super::release::ReleaseKey;
use super::tools::Tools;
use super::{archive, data, files, fresh_dir, make_dir, pages, step, write};

/// Has Google Play align the libraries for memory pages of 16 KB, and leave
/// them uncompressed, so that Android maps them from the APK.
const CONFIG: &str = r#"{ "optimizations": { "uncompressNativeLibraries": { "enabled": true, "alignment": "PAGE_ALIGNMENT_16K" } } }"#;

/// What a bundle is made of.
pub(super) struct Content<'a> {
    /// What `aapt2` linked, with the manifest and the resources in the
    /// format of a bundle.
    pub(super) linked: &'a Path,
    /// The directory of the dex files and of what libraries keep beside them.
    pub(super) dex: &'a Path,
    /// The directory that holds `lib`.
    pub(super) stage: &'a Path,
}

/// Makes a signed bundle in the directory `work`, and returns its path. The
/// APKs that come from it are made once, to check them.
///
/// # Errors
///
/// Returns the message of the step that failed, or what is wrong with the
/// bundle.
pub(super) fn make(
    tools: &Tools,
    bundletool: &Path,
    work: &Path,
    content: &Content<'_>,
    release: &ReleaseKey,
) -> Result<PathBuf, String> {
    let module = work.join("module");
    fresh_dir(work)?;
    make_dir(&module.join("manifest"))?;
    make_dir(&module.join("dex"))?;
    let mut unpack = tools.java("jar");
    unpack.current_dir(&module).args(["--extract", "--file"]);
    step("jar", unpack.arg(content.linked))?;
    let place = |from: &Path, to: PathBuf| {
        std::fs::rename(from, &to)
            .or_else(|_| std::fs::copy(from, &to).map(drop))
            .map_err(|error| format!("{}: {error}", to.display()))
    };
    let manifest = "AndroidManifest.xml";
    place(
        &module.join(manifest),
        module.join("manifest").join(manifest),
    )?;
    for file in files(content.dex, "dex")? {
        let to = module
            .join("dex")
            .join(file.file_name().unwrap_or_default());
        std::fs::copy(&file, &to).map_err(|error| format!("{}: {error}", to.display()))?;
    }
    for file in data(content.dex)? {
        let to = module.join("root").join(&file);
        make_dir(to.parent().unwrap_or(&module))?;
        std::fs::copy(content.dex.join(&file), &to)
            .map_err(|error| format!("{}: {error}", to.display()))?;
    }
    let base = work.join("base.zip");
    let mut store = tools.java("jar");
    store
        .args(["--create", "--no-manifest"])
        .arg("--date=1980-01-01T00:00:02Z")
        .arg("--file")
        .arg(&base)
        .arg("-C")
        .arg(&module)
        .arg(".")
        .arg("-C")
        .arg(content.stage)
        .arg("lib");
    step("jar", &mut store)?;

    let config = work.join("config.json");
    write(&config, CONFIG)?;
    let bundle = |task: &[&str], options: &[(&str, &Path)]| {
        let mut command = tools.java("java");
        let mut home = std::ffi::OsString::from("-Duser.home=");
        home.push(work);
        command.arg(home).arg("-jar").arg(bundletool).args(task);
        for (name, path) in options {
            let mut option = std::ffi::OsString::from(format!("--{name}="));
            option.push(path);
            command.arg(option);
        }
        command
    };
    let unsigned = work.join("unsigned.aab");
    let paths: [(&str, &Path); 3] = [
        ("modules", &base),
        ("config", &config),
        ("output", &unsigned),
    ];
    step("bundletool", &mut bundle(&["build-bundle"], &paths))?;

    let signed = work.join("signed.aab");
    release.sign(tools, &unsigned, &signed)?;
    let mut verify = tools.java("jarsigner");
    verify
        .args(["-J-Duser.language=en", "-verify"])
        .arg(&signed);
    let found = step("jarsigner", &mut verify)?;
    let is_whole = !found.contains("unsigned entries");
    if !is_whole || !found.lines().any(|line| line == "jar verified.") {
        return Err(format!("the signature of the bundle is not valid: {found}"));
    }
    let mut signers = tools.java("keytool");
    signers
        .args(["-J-Duser.language=en", "-printcert", "-jarfile"])
        .arg(&signed);
    release.made(&step("keytool", &mut signers)?)?;
    step(
        "bundletool",
        &mut bundle(&["validate"], &[("bundle", &signed)]),
    )?;

    let dumped = step(
        "bundletool",
        &mut bundle(&["dump", "config"], &[("bundle", &signed)]),
    )?;
    if !dumped.contains("PAGE_ALIGNMENT_16K") {
        return Err(String::from(
            "the configuration of the bundle does not ask Google Play for libraries that lie at \
             the start of a memory page of 16 KB",
        ));
    }

    let made = work.join("made");
    let mut split = bundle(&["build-apks"], &[("bundle", &signed), ("output", &made)]);
    // bundletool signs with a debug key when it finds one in a home folder.
    // These APKs are only looked at, so they need none.
    for home in ["ANDROID_SDK_HOME", "HOME"] {
        split.env(home, work);
    }
    step("bundletool", split.arg("--output-format=DIRECTORY"))?;
    check(&made)?;
    Ok(signed)
}

/// Checks each of the APKs in `dir` that holds a library.
///
/// # Errors
///
/// Returns what is wrong with a library, or that there is none.
fn check(dir: &Path) -> Result<(), String> {
    let mut checked = false;
    for apk in files(dir, "apk")? {
        let bytes = std::fs::read(&apk).map_err(|error| format!("{}: {error}", apk.display()))?;
        if archive::entries(&bytes)?
            .iter()
            .any(|entry| entry.name.starts_with("lib/"))
        {
            pages::check(&apk)?;
            checked = true;
        }
    }
    if checked {
        return Ok(());
    }
    Err(String::from(
        "no APK that comes from the bundle holds a library",
    ))
}
