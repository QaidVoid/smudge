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
