use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use super::{Libraries, Library, PROGRAM, parse, title};
use crate::scratch::Scratch;

/// The SHA-256 of the three letters `abc`, from the standard.
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

#[test]
fn a_list_names_files_of_the_two_repositories_only() {
    let google = "https://dl.google.com/dl/android/maven2/a/b/c/1.0/c-1.0.aar";
    let central = "https://repo1.maven.org/maven2/org/x/y/2/y-2.jar";
    let line = |address: &str| format!("{ABC}\t{address}\t3\tApache-2.0\n");
    let list = parse(&format!("{}{}", line(google), line(central))).expect("a list");
    let titles: Vec<_> = list.iter().map(|named| title(&named.address)).collect();
    assert_eq!(titles, ["a.b:c:1.0", "org.x:y:2"]);
    for wrong in [
        line("http://repo1.maven.org/maven2/org/x/y/2/y-2.jar"),
        line("https://repo1.maven.org.example.com/maven2/org/x/y/2/y-2.jar"),
        line("https://repo1.maven.org/maven2/../secret/x/y/2/y-2.jar"),
        line("https://repo1.maven.org/maven2/org/x/y/2/y-2.jar?a=b"),
        line("https://repo1.maven.org/maven2/org/x/y/2/y-2.pom"),
        line("https://repo1.maven.org/maven2/y-2.jar"),
        line(central).replace(ABC, &ABC.to_uppercase()),
        line(central).replace(ABC, "ba78"),
        line(central).replace("\t3\t", "\t99999999999\t"),
        line(central).replace("\tApache-2.0", ""),
        line(central).replace("Apache-2.0", "Apache-2.0\tmore"),
        format!("{}{}", line(central), line(central)),
        String::new(),
    ] {
        assert!(parse(&wrong).is_err(), "{wrong:?} was taken");
    }
}

#[test]
fn a_license_text_that_many_libraries_share_is_kept_once() {
    let work = Scratch::new("libraries-licenses");
    let library = |name: &str, files: &[(&str, &str)]| {
        let dir = work.join(name);
        std::fs::create_dir_all(&dir).expect("a folder");
        for (file, text) in files {
            std::fs::write(dir.join(file), text).expect("a file");
        }
        Library {
            title: format!("org:{name}:1"),
            license: String::from("Free"),
            dir,
        }
    };
    let texts = "Alpha:\nBe nice.\nBeta:\nBe kind.\n";
    let index = r#"{"Alpha": {"start": 7, "length": 9}, "Beta": {"start": 22, "length": 9}}"#;
    let none = ("licenses.txt", "");
    let google = [
        ("third_party_licenses.txt", texts),
        ("third_party_licenses.json", index),
        none,
    ];
    let mut libraries = Libraries {
        list: String::new(),
        all: vec![
            library("one", &google),
            library("two", &google),
            library("three", &[("licenses.txt", "Be nice.\n\n")]),
        ],
    };
    let text = libraries.licenses().expect("the licenses");
    assert!(text.contains("org:two:1: Free\n"), "{text}");
    assert!(
        text.contains("\nAlpha, org:three:1\n\nBe nice.\n"),
        "{text}"
    );
    assert!(text.contains("\nBeta\n\nBe kind.\n"), "{text}");
    assert_eq!(text.matches("Be nice.").count(), 1, "{text}");

    let index = index.replace("22", "99");
    let wrong = [google[0], ("third_party_licenses.json", &index), none];
    libraries.all = vec![library("four", &wrong)];
    let reason = libraries.licenses().expect_err("a text that is not there");
    assert!(reason.contains("Beta has no text"), "{reason}");
}

/// The program with what one test gives it.
struct Program {
    java: PathBuf,
    work: Scratch,
}

impl Program {
    /// Finds a JDK, or says why the test is skipped.
    fn new(name: &str) -> Option<Program> {
        let java = std::env::var_os("JAVA_HOME")
            .map(|home| Path::new(&home).join("bin/java"))
            .filter(|java| java.is_file())
            .unwrap_or_else(|| PathBuf::from("java"));
        if Command::new(&java).arg("--version").output().is_err() {
            let _ = writeln!(std::io::stderr(), "skipped, because there is no JDK");
            return None;
        }
        let work = Scratch::new(name);
        std::fs::write(work.join("Libraries.java"), PROGRAM).expect("the program");
        Some(Program { java, work })
    }

    /// Runs the program for one file and returns what it said.
    fn run(&self, hash: &str, address: &str, size: usize) -> Output {
        self.run_list(&format!("{hash}\t{address}\t{size}\tone\n"))
    }

    /// Runs the program for a whole list.
    fn run_list(&self, list: &str) -> Output {
        std::fs::write(self.work.join("list"), list).expect("the list");
        let _ = std::fs::remove_dir_all(self.work.join("out"));
        Command::new(&self.java)
            .arg(self.work.join("Libraries.java"))
            .args(["list", "cache", "out"].map(|name| self.work.join(name)))
            .arg("1000")
            .output()
            .expect("java starts")
    }

    /// Expects a refusal that names all `parts`, before anything is unpacked
    /// from a file whose hash is wrong.
    fn refuses(&self, output: &Output, parts: &[&str]) {
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "it was taken");
        for part in parts {
            assert!(said.contains(part), "{part} is not in\n{said}");
        }
    }

    /// The file in the cache with this hash.
    fn cached(&self, hash: &str, name: &str) -> PathBuf {
        self.work.join("cache").join(hash).join(name)
    }

    /// Runs the program for an archive with these `files`, whose hash it is
    /// told after it named the right one itself.
    fn unpack(&self, name: &str, files: &[(&str, &[u8])]) -> Output {
        let bytes = zip(files);
        let wrong = "0".repeat(64);
        let (address, _requests) = serve(name, "200 OK", bytes.clone());
        let said = self.run(&wrong, &address, bytes.len());
        let said = String::from_utf8_lossy(&said.stderr).into_owned();
        let hash = said
            .split_once("has the SHA-256 ")
            .and_then(|(_, rest)| rest.get(..64));
        let hash = hash.unwrap_or_else(|| panic!("no hash in\n{said}"));
        self.run(hash, &address, bytes.len())
    }
}

/// Answers every request with `body`, and returns the address of the file
/// `name` and the requests.
fn serve(name: &str, status: &str, body: Vec<u8>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let (sender, requests) = channel();
    let head = format!(
        "HTTP/1.1 {status}\r\nLocation: http://127.0.0.1:{port}/elsewhere\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = Vec::new();
            let mut part = [0; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                match stream.read(&mut part) {
                    Ok(read) if read > 0 => request.extend_from_slice(&part[..read]),
                    _ => break,
                }
            }
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let request = String::from_utf8_lossy(&request).into_owned();
            if sender.send(request).is_err() {
                return;
            }
        }
    });
    (format!("http://127.0.0.1:{port}/{name}"), requests)
}

/// An archive that holds `files` as they are.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (name, content) in files {
        let mut sum = !0_u32;
        for byte in *content {
            sum ^= u32::from(*byte);
            for _ in 0..8 {
                sum = sum >> 1 ^ (0xedb8_8320 & (sum & 1).wrapping_neg());
            }
        }
        let size = (content.len() as u32).to_le_bytes();
        bytes.extend(b"PK\x03\x04\x0a\0\0\0\0\0\0\0\0\0");
        bytes.extend((!sum).to_le_bytes());
        bytes.extend(size);
        bytes.extend(size);
        bytes.extend((name.len() as u16).to_le_bytes());
        bytes.extend([0, 0]);
        bytes.extend(name.as_bytes());
        bytes.extend(*content);
    }
    bytes
}

#[test]
fn a_file_is_downloaded_once_and_says_nothing_about_the_project() {
    let Some(program) = Program::new("libraries-once") else {
        return;
    };
    let (address, requests) = serve("a.jar", "200 OK", b"abc".to_vec());
    for _ in 0..2 {
        let output = program.run(ABC, &address, 3);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}");
        let jar = std::fs::read(program.work.join("out/one/classes.jar"));
        assert_eq!(jar.expect("the library"), b"abc");
    }
    let requests: Vec<_> = requests.try_iter().collect();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(requests[0].starts_with("GET /a.jar HTTP/1.1\r\n"));
    assert!(requests[0].contains("User-Agent: Java\r\n"));
    assert!(!requests[0].to_lowercase().contains("smudge"));
}

#[test]
fn a_file_with_another_hash_or_size_is_neither_kept_nor_unpacked() {
    let Some(program) = Program::new("libraries-hash") else {
        return;
    };
    for (body, size, reason) in [
        (&b"abd"[..], 3, "has the SHA-256"),
        (b"abcd", 3, "longer than the 3 bytes"),
        (b"ab", 3, "has the SHA-256"),
    ] {
        let (address, _requests) = serve("a.jar", "200 OK", body.to_vec());
        let output = program.run(ABC, &address, size);
        program.refuses(&output, &[&address, reason]);
        assert!(!program.cached(ABC, "a.jar").exists());
        assert!(!program.work.join("out").exists());
    }
}

#[test]
fn a_file_that_changed_in_the_cache_is_named_and_not_used() {
    let Some(program) = Program::new("libraries-cache") else {
        return;
    };
    let (address, requests) = serve("a.jar", "200 OK", b"abc".to_vec());
    let kept = program.cached(ABC, "a.jar");
    std::fs::create_dir_all(kept.parent().expect("a folder")).expect("a folder");
    std::fs::write(&kept, "abd").expect("a file");
    let output = program.run(ABC, &address, 3);
    program.refuses(&output, &["a.jar", "has the SHA-256", "Remove it"]);
    assert!(!program.work.join("out").exists());
    assert_eq!(requests.try_iter().count(), 0);
}

#[test]
fn no_answer_but_the_file_itself_counts() {
    let Some(program) = Program::new("libraries-answer") else {
        return;
    };
    for status in ["302 Found", "404 Not Found"] {
        let (address, requests) = serve("a.jar", status, b"abc".to_vec());
        let output = program.run(ABC, &address, 3);
        program.refuses(&output, &[&address, &status[..3]]);
        assert_eq!(requests.try_iter().count(), 1, "it went elsewhere");
    }
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    drop(listener);
    let address = format!("http://127.0.0.1:{port}/a.jar");
    let output = program.run(ABC, &address, 3);
    program.refuses(&output, &[&address, "One build with a network is enough"]);
}

#[test]
fn an_android_library_gives_what_an_app_needs_of_it() {
    let Some(program) = Program::new("libraries-unpack") else {
        return;
    };
    let jar = zip(&[
        ("a/B.class", b"code"),
        ("META-INF/LICENSE.txt", b"Be nice."),
    ]);
    let output = program.unpack(
        "a.aar",
        &[
            ("AndroidManifest.xml", b"<manifest/>"),
            ("classes.jar", &jar),
            ("res/values/a.xml", b"<resources/>"),
            ("proguard.txt", b"-keep class a.B"),
            ("META-INF/LICENSE-notice.md", b"By me."),
            ("R.txt", b"int a b 0"),
            ("lint.jar", b"checks"),
            ("third_party_licenses.txt", b"One:\nFree."),
            ("third_party_licenses.json", b"{}"),
        ],
    );
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    let read = |name: &str| std::fs::read(program.work.join("out/one").join(name)).ok();
    assert_eq!(
        read("AndroidManifest.xml").as_deref(),
        Some(&b"<manifest/>"[..])
    );
    assert_eq!(read("classes.jar"), Some(jar));
    assert_eq!(
        read("res/values/a.xml").as_deref(),
        Some(&b"<resources/>"[..])
    );
    assert_eq!(
        read("proguard.txt").as_deref(),
        Some(&b"-keep class a.B"[..])
    );
    let classes = String::from_utf8(read("classes.txt").expect("the classes"));
    assert_eq!(classes.expect("text").trim(), "a/B.class");
    let licenses = read("licenses.txt").expect("the licenses");
    assert_eq!(licenses, b"Be nice.\n\nBy me.\n\n");
    let theirs = read("third_party_licenses.txt");
    assert_eq!(theirs.as_deref(), Some(&b"One:\nFree."[..]));
    assert_eq!(
        read("third_party_licenses.json").as_deref(),
        Some(&b"{}"[..])
    );
    assert_eq!(read("R.txt"), None);
    assert_eq!(read("lint.jar"), None);
}

#[test]
fn a_library_with_something_else_in_it_is_refused() {
    let Some(program) = Program::new("libraries-refuse") else {
        return;
    };
    let native = zip(&[("lib/arm64-v8a/liba.so", b"code")]);
    let table = zip(&[("resources.arsc", b"table")]);
    let unknown = zip(&[("META-INF/vendor/a.properties", b"a=b")]);
    for (files, reason) in [
        (&[("../../out.txt", &b"x"[..])][..], "leads elsewhere"),
        (&[("/out.txt", b"x")], "leads elsewhere"),
        (&[("res/..\\out.xml", b"x")], "leads elsewhere"),
        (&[("C:out.txt", b"x")], "leads elsewhere"),
        (
            &[("res/a.xml", b"x"), ("res/A.xml", b"y")],
            "res/A.xml twice",
        ),
        (&[("jni/arm64-v8a/liba.so", b"x")], "jni/arm64-v8a/liba.so"),
        (&[("assets/a.txt", b"x")], "assets/a.txt"),
        (&[("libs/b.jar", b"x")], "libs/b.jar"),
        (&[("classes.jar", &native)], "lib/arm64-v8a/liba.so"),
        (&[("classes.jar", &table)], "resources.arsc"),
        (&[("classes.jar", &unknown)], "META-INF/vendor/a.properties"),
        (&[("META-INF/vendor/a.txt", b"x")], "META-INF/vendor/a.txt"),
        (&[("res/a.xml", &[b'x'; 1001])], "larger than 1000 bytes"),
        (&[("proguard.txt", b"x")], "no AndroidManifest.xml"),
    ] {
        let output = program.unpack("a.aar", files);
        program.refuses(&output, &["a.aar", reason]);
        assert!(!program.work.join("out.txt").exists());
    }
}

#[test]
fn two_libraries_never_bring_the_same_file() {
    let Some(program) = Program::new("libraries-twice") else {
        return;
    };
    let note = zip(&[("META-INF/MANIFEST.MF", b"a"), ("a/data", b"one")]);
    let other = zip(&[("META-INF/MANIFEST.MF", b"b"), ("a/Data", b"two")]);
    let hash = |name: &str, bytes: &[u8]| {
        let (address, _requests) = serve(name, "200 OK", bytes.to_vec());
        let said = program.run(&"0".repeat(64), &address, bytes.len());
        let said = String::from_utf8_lossy(&said.stderr).into_owned();
        let (_, rest) = said.split_once("has the SHA-256 ").expect("a hash");
        format!("{}\t{address}\t{}\t{name}\n", &rest[..64], bytes.len())
    };
    let list = [hash("one.jar", &note), hash("two.jar", &other)].concat();
    let output = program.run_list(&list);
    program.refuses(&output, &["two.jar: it holds a/Data", "one.jar has too"]);
}

#[cfg(unix)]
#[test]
fn a_cache_that_cannot_be_written_is_named_with_the_reason() {
    let Some(program) = Program::new("libraries-closed") else {
        return;
    };
    let (address, _requests) = serve("a.jar", "200 OK", b"abc".to_vec());
    std::fs::write(program.work.join("cache"), "a file").expect("a file");
    let output = program.run(ABC, &address, 3);
    program.refuses(&output, &["a.jar could not be written", "Exception"]);
}
