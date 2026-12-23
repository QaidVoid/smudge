//! Finds the tools of the Android SDK, the NDK and the JDK.
//!
//! Nothing is downloaded. A tool that is not there is named together with
//! the command that installs it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{ABIS, MIN_API, TARGET_API, tool};

/// The version of the build tools the command was tested with.
const BUILD_TOOLS: &str = "36.1.0";

/// The oldest build tools the command works with, which are the first
/// whose `zipalign` knows 16 KB pages.
const OLDEST_BUILD_TOOLS: u32 = 35;

/// The version of the NDK the command was tested with.
const NDK: &str = "28.2.13676358";

/// The version of `bundletool` the command was tested with.
const BUNDLETOOL: &str = "1.18.3";

/// Where the tools are.
#[derive(Debug)]
pub(super) struct Tools {
    /// The `aapt2` executable of the build tools.
    pub(super) aapt2: PathBuf,
    /// The `zipalign` executable of the build tools.
    pub(super) zipalign: PathBuf,
    /// The Java archive that holds R8.
    pub(super) r8: PathBuf,
    /// The Java archive of `apksigner`.
    pub(super) apksigner: PathBuf,
    /// The Java archive that describes the Android version apps target.
    pub(super) platform: PathBuf,
    /// The directory of the NDK.
    ndk: PathBuf,
    /// The directory of the JDK's executables.
    jdk: PathBuf,
}

impl Tools {
    /// Finds every tool.
    ///
    /// # Errors
    ///
    /// Returns one line for each tool that is missing.
    pub(super) fn find() -> Result<Tools, String> {
        let mut missing = Vec::new();
        let sdk = from_environment("ANDROID_HOME").or_else(usual_sdk);
        let mut build_tools = PathBuf::new();
        let mut platform = PathBuf::new();
        match &sdk {
            Some(sdk) => {
                platform = sdk.join(format!("platforms/android-{TARGET_API}/android.jar"));
                build_tools = newest(&sdk.join("build-tools"), |dir| {
                    dir.join("lib/d8.jar").is_file()
                })
                .unwrap_or_default();
                if !platform.is_file() {
                    missing.push(format!(
                        "SDK platform {TARGET_API}, looked for as {}. Install it with \
                         `sdkmanager \"platforms;android-{TARGET_API}\"`",
                        platform.display()
                    ));
                }
                if version(&build_tools).first() < Some(&OLDEST_BUILD_TOOLS) {
                    missing.push(format!(
                        "SDK build tools {OLDEST_BUILD_TOOLS} or later, looked for in {}. \
                         Install them with `sdkmanager \"build-tools;{BUILD_TOOLS}\"`",
                        sdk.join("build-tools").display()
                    ));
                }
            }
            None => missing.push(format!(
                "the Android SDK. Install its command-line tools from \
                 https://developer.android.com/studio#command-line-tools-only, run \
                 `sdkmanager \"platforms;android-{TARGET_API}\" \"build-tools;{BUILD_TOOLS}\" \
                 \"ndk;{NDK}\"` and set ANDROID_HOME to its directory"
            )),
        }
        let r8 = build_tools.join("lib/d8.jar");
        let apksigner = build_tools.join("lib/apksigner.jar");
        let aapt2 = executable(&build_tools, "aapt2");
        let zipalign = executable(&build_tools, "zipalign");
        if missing.is_empty() {
            for file in [&r8, &apksigner, &aapt2, &zipalign] {
                if !file.is_file() {
                    missing.push(format!(
                        "{}. Install the build tools again with \
                         `sdkmanager \"build-tools;{BUILD_TOOLS}\"`",
                        file.display()
                    ));
                }
            }
        }

        let ndk = from_environment("ANDROID_NDK_HOME")
            .or_else(|| {
                newest(&sdk.as_deref()?.join("ndk"), |ndk| {
                    lost(&toolchain(ndk)).is_none()
                })
            })
            .unwrap_or_default();
        if let Some(lost) = lost(&toolchain(&ndk)) {
            missing.push(format!(
                "the Android NDK, whose {} is not there. Install it with \
                 `sdkmanager \"ndk;{NDK}\"`, or set ANDROID_NDK_HOME to its directory",
                lost.display()
            ));
        }

        let jdk = from_environment("JAVA_HOME")
            .map(|home| home.join("bin"))
            .or_else(|| {
                let path = std::env::var_os("PATH")?;
                std::env::split_paths(&path)
                    .find(|dir| executable(dir, "javac").is_file())
                    .and_then(|dir| std::path::absolute(dir).ok())
            });
        match &jdk {
            Some(jdk) => {
                let lost: Vec<&str> = ["javac", "java", "jar", "keytool"]
                    .into_iter()
                    .filter(|tool| !executable(jdk, tool).is_file())
                    .collect();
                if !lost.is_empty() {
                    missing.push(format!(
                        "{} of a JDK, looked for in {}. Install a JDK, version 17 or later, \
                         and set JAVA_HOME to its directory",
                        lost.join(", "),
                        jdk.display()
                    ));
                }
            }
            None => missing.push(String::from(
                "a JDK, version 17 or later. Install one, and set JAVA_HOME to its \
                 directory or put its javac on the PATH",
            )),
        }

        for path in [&platform, &r8] {
            if std::env::join_paths([path]).is_err() {
                missing.push(format!(
                    "an SDK whose path Java can read. It takes {} for a list of paths, \
                     because of the separator in it",
                    path.display()
                ));
            }
        }

        match jdk {
            Some(jdk) if missing.is_empty() => Ok(Tools {
                aapt2,
                zipalign,
                r8,
                apksigner,
                platform,
                ndk,
                jdk,
            }),
            _ => Err(format!(
                "an Android build needs what this machine lacks:\n  {}",
                missing.join("\n  ")
            )),
        }
    }

    /// The `adb` executable, which only a device needs.
    ///
    /// # Errors
    ///
    /// Returns how to install it.
    pub(super) fn adb(&self) -> Result<PathBuf, String> {
        let sdk = self.platform.ancestors().nth(3).unwrap_or(&self.platform);
        let adb = executable(&sdk.join("platform-tools"), "adb");
        if adb.is_file() {
            return Ok(adb);
        }
        Err(format!(
            "{} is not there, and only it reaches a device. Install it with \
             `sdkmanager \"platform-tools\"`",
            adb.display()
        ))
    }

    /// The Java archive of `bundletool`, which only an app bundle needs.
    ///
    /// # Errors
    ///
    /// Returns where to get it.
    pub(super) fn bundletool() -> Result<PathBuf, String> {
        let path = from_environment("BUNDLETOOL");
        if let Some(path) = path.as_ref().filter(|path| path.is_file()) {
            return Ok(path.clone());
        }
        Err(format!(
            "an app bundle needs bundletool, which the SDK does not have{}. Download \
             bundletool-all-{BUNDLETOOL}.jar from https://github.com/google/bundletool/releases \
             and set BUNDLETOOL to its path. An APK, with --apk, needs none",
            path.map_or_else(String::new, |path| format!(
                ", and {} is no file",
                path.display()
            ))
        ))
    }

    /// The NDK's compiler `name` for the Rust target `triple` and the
    /// oldest Android version an app runs on.
    pub(super) fn clang(&self, triple: &str, name: &str) -> PathBuf {
        clang(&toolchain(&self.ndk), triple, name)
    }

    /// The NDK's executable `name`.
    pub(super) fn ndk_tool(&self, name: &str) -> PathBuf {
        executable(&toolchain(&self.ndk), name)
    }

    /// A call of the JDK's executable `name`. Java decodes its arguments by
    /// the locale, so it gets one that knows every character of a path.
    pub(super) fn java(&self, name: &str) -> Command {
        let mut command = tool(executable(&self.jdk, name));
        command.env("LC_ALL", "C.UTF-8");
        command
    }

    /// The path of the JDK's executable `name`, when it is not there.
    pub(super) fn lacks(&self, name: &str) -> Option<PathBuf> {
        Some(executable(&self.jdk, name)).filter(|path| !path.is_file())
    }

    /// The NDK's list of the libraries Android has, each with the API level
    /// it came with.
    pub(super) fn system_libraries(&self) -> PathBuf {
        self.ndk.join("meta/system_libs.json")
    }

    /// What tells one set of Java tools and SDK files from another at the
    /// same paths: the versions they state, their sizes and their ages.
    ///
    /// # Errors
    ///
    /// Returns why one of them could not be read.
    pub(super) fn identity(&self) -> Result<String, String> {
        let mut identity = String::new();
        for file in [&self.aapt2, &self.platform] {
            let versions = file.with_file_name("source.properties");
            identity.push_str(&std::fs::read_to_string(versions).unwrap_or_default());
        }
        for file in [&self.r8, &self.platform, &executable(&self.jdk, "javac")] {
            let data = std::fs::metadata(file)
                .and_then(|data| Ok((data.len(), data.modified()?)))
                .map_err(|error| format!("{}: {error}", file.display()))?;
            identity.push_str(&format!("{data:?}\n"));
        }
        Ok(identity)
    }
}

/// The compiler `name` in the NDK directory `dir`, which is a script on
/// every platform.
fn clang(dir: &Path, triple: &str, name: &str) -> PathBuf {
    let suffix = if cfg!(windows) { ".cmd" } else { "" };
    dir.join(format!("{triple}{MIN_API}-{name}{suffix}"))
}

/// The executable `name` in `dir`.
fn executable(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// The path the environment variable `name` holds, made absolute, or none
/// when it is not set or empty.
fn from_environment(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| *value != OsString::new())
        .and_then(|value| std::path::absolute(value).ok())
}

/// The place Android's own installers put the SDK, or none when nothing is
/// there.
fn usual_sdk() -> Option<PathBuf> {
    let sdk = if cfg!(windows) {
        from_environment("LOCALAPPDATA")?.join("Android/Sdk")
    } else if cfg!(target_os = "macos") {
        std::env::home_dir()?.join("Library/Android/sdk")
    } else {
        std::env::home_dir()?.join("Android/Sdk")
    };
    sdk.is_dir().then_some(sdk)
}

/// The NDK's name for the platform this command runs on. One build serves
/// both kinds of Mac.
fn ndk_host() -> &'static str {
    if cfg!(windows) {
        "windows-x86_64"
    } else if cfg!(target_os = "macos") {
        "darwin-x86_64"
    } else {
        "linux-x86_64"
    }
}

/// The directory of the compilers in the NDK at `ndk`.
fn toolchain(ndk: &Path) -> PathBuf {
    ndk.join("toolchains/llvm/prebuilt")
        .join(ndk_host())
        .join("bin")
}

/// The first of the NDK's executables that `dir` does not hold.
fn lost(dir: &Path) -> Option<PathBuf> {
    ABIS.iter()
        .flat_map(|abi| ["clang", "clang++"].map(|name| clang(dir, abi.triple, name)))
        .chain(["llvm-ar", "llvm-strip", "llvm-readelf"].map(|name| executable(dir, name)))
        .find(|tool| !tool.is_file())
}

/// The directory in `dir` that is named after the highest version, among
/// those that are `complete` when there is one.
fn newest(dir: &Path, complete: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| !version(path).is_empty())
        .max_by_key(|path| (complete(path), version(path)))
}

/// The numbers of the version the directory at `path` is named after, or
/// none of them when its name is not a plain version.
fn version(path: &Path) -> Vec<u32> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u32>>>()
        .unwrap_or_default()
}
