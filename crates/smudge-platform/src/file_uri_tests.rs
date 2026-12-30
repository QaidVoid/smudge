use super::*;

#[test]
fn a_uri_on_windows_names_a_drive_or_another_machine() {
    let path = |rest: &str| windows_path(rest.as_bytes());
    let named = |path: &str| Some(String::from(path));
    assert_eq!(
        path("/C:/My%20Files/%C3%A9.txt"),
        named(r"C:\My Files\é.txt")
    );
    assert_eq!(path("localhost/d:/a"), named(r"d:\a"));
    assert_eq!(path("server/share/a.txt"), named(r"\\server\share\a.txt"));
    for bad in ["/home/a.txt", "/C:", "server", "", "/C:/a%00", "/C:/%FF"] {
        assert_eq!(path(bad), None, "{bad}");
    }
}

#[test]
fn a_path_on_windows_becomes_a_uri_that_names_it() {
    let there_and_back = [
        (r"C:\My Files\é.txt", "file:///C:/My%20Files/%C3%A9.txt"),
        (r"\\server\share\a.txt", "file://server/share/a.txt"),
    ];
    for (path, uri) in there_and_back {
        assert_eq!(windows_uri(path), uri);
        let rest = uri.strip_prefix("file://").expect("a file");
        assert_eq!(windows_path(rest.as_bytes()).as_deref(), Some(path));
    }
    assert_eq!(windows_uri(r"\\?\C:\a"), "file:///C:/a");
    assert_eq!(windows_uri(r"\\?\UNC\server\a"), "file://server/a");
}
