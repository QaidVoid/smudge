//! Text and links that were dropped on the app.

use std::sync::Arc;

/// Text or links that another program dropped on the app.
///
/// An [`on_text_drop`](crate::element::Element::on_text_drop) handler receives it.
/// It comes from outside, so check a link before the app opens it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DroppedText {
    text: Arc<str>,
    links: Arc<[String]>,
}

impl DroppedText {
    /// Builds a drop of plain text, which has no links.
    pub fn new(text: impl Into<Arc<str>>) -> DroppedText {
        DroppedText {
            text: text.into(),
            links: Arc::new([]),
        }
    }

    /// Builds a drop of the links in `list`, which has one on each line like the MIME
    /// type `text/uri-list`. Returns `None` if there are none.
    ///
    /// Comments are left out, and so is every line that does not have the form of a
    /// link: a scheme and a colon, followed by printable ASCII characters without a
    /// space. A `file:` link is left out too, because a program that drags files
    /// drops them as [files](crate::dropped_file::DroppedFile).
    ///
    /// ```
    /// use smudge_core::dropped_text::DroppedText;
    ///
    /// let dropped = DroppedText::from_uri_list("# a page\r\nhttps://example.org\r\n");
    /// assert_eq!(dropped.unwrap().links(), ["https://example.org"]);
    /// assert_eq!(DroppedText::from_uri_list("no link"), None);
    /// ```
    pub fn from_uri_list(list: &str) -> Option<DroppedText> {
        let links: Arc<[String]> = list
            .lines()
            .filter(|line| is_link(line))
            .map(String::from)
            .collect();
        (!links.is_empty()).then(|| DroppedText {
            text: links.join("\n").into(),
            links,
        })
    }

    /// Returns the text. For links it has one on each line.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the links, or nothing for plain text, even if that text reads like one.
    pub fn links(&self) -> &[String] {
        &self.links
    }
}

/// Returns whether `line` has the form of a link that names no file.
fn is_link(line: &str) -> bool {
    let Some((scheme, rest)) = line.split_once(':') else {
        return false;
    };
    let is_scheme_byte = |byte: u8| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte);
    scheme.starts_with(|first: char| first.is_ascii_alphabetic())
        && scheme.bytes().all(is_scheme_byte)
        && !scheme.eq_ignore_ascii_case("file")
        && !rest.is_empty()
        && rest.bytes().all(|byte| byte.is_ascii_graphic())
}

#[cfg(test)]
#[path = "dropped_text_tests.rs"]
mod tests;
