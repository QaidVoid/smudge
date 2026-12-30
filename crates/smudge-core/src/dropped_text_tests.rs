use super::DroppedText;

#[test]
fn only_what_has_the_form_of_a_link_is_one() {
    let list = "#https://comment.example\r\nhttps://one.example/a?b=c#d\r\n\r\n\
                mailto:me@example.org\nno link\nhttps://has a.space\nhttps://bell\u{7}.example\n\
                https://turned\u{202e}.example\n1x:digit\n:none\nempty:\nfile:///etc/passwd\n\
                FILE://host/share\nhttps://cut\r.example";
    let dropped = DroppedText::from_uri_list(list).expect("there are links");
    assert_eq!(
        dropped.links(),
        ["https://one.example/a?b=c#d", "mailto:me@example.org"]
    );
    assert_eq!(
        dropped.text(),
        "https://one.example/a?b=c#d\nmailto:me@example.org"
    );
}

#[test]
fn text_that_reads_like_a_link_stays_text() {
    let dropped = DroppedText::new("file:///etc/passwd");
    assert_eq!(dropped.text(), "file:///etc/passwd");
    assert!(dropped.links().is_empty());
}
