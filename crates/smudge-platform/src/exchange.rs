//! What apps hand to each other through the clipboard and a drag, whichever window
//! system carries it.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use smudge_core::App;
use smudge_core::clipboard::{CopiedImage, PastedImage};
use smudge_core::drag::DragPayload;
use smudge_core::dropped_file::DroppedFile;
use smudge_core::dropped_text::DroppedText;
use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;

/// The text types a copy offers and a paste accepts, best first.
///
/// A copy serves its text as UTF-8 under every one of them.
pub(crate) const TEXT_MIMES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "TEXT",
    "STRING",
];

/// The type that marks a copy as a secret, which history tools leave out.
pub(crate) const SECRET_MIME: &str = "x-kde-passwordManagerHint";

/// The type that a copied image is offered under.
pub(crate) const PNG_MIME: &str = "image/png";

/// The type a file manager offers its file list under.
pub(crate) const URI_LIST_MIME: &str = "text/uri-list";

/// How long a paste waits for its request to reach the window system and for
/// the copying application to send its text, and how long a copy waits for
/// its request to reach the window system.
///
/// Both block the UI thread, so a window system or an application that never
/// answers costs at most this long.
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(1);

/// How long a paste that the app does not wait for may take. A program that sends
/// nothing for [`READ_TIMEOUT`] ends it earlier.
pub(crate) const LATER_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a program may send nothing of an image. It may have to encode a large one
/// first, and the app never waits for that.
pub(crate) const IMAGE_STALL: Duration = Duration::from_secs(5);

/// How long a program has for all of an image.
pub(crate) const IMAGE_TIMEOUT: Duration = Duration::from_secs(30);

/// The most bytes accepted from an incoming paste offer.
pub(crate) const READ_LIMIT: usize = 64 * 1024 * 1024;

/// The most bytes a received list may grow to before it is abandoned.
pub(crate) const LIST_LIMIT: usize = 1024 * 1024;

/// How long a copy keeps waiting for the pasting application to take the next
/// part before it gives up on that paste.
///
/// Each part that is taken starts the wait again, so a slow reader still gets
/// the whole text, while one that stopped reading holds nothing for long.
pub(crate) const SEND_STALL: Duration = Duration::from_secs(5);

/// The longest name of a type, which has to fit into a message with room to spare.
const LONGEST_TYPE: usize = 1024;

/// Bytes with the name of their type.
pub(crate) type Typed = (String, Arc<[u8]>);

/// What an app copied, which other programs get in the types that it offers.
pub(crate) struct Content {
    text: Option<Arc<str>>,
    picture: Option<Picture>,
    is_secret: bool,
}

/// An image that an app copied, and its PNG once a program asked for that.
struct Picture {
    copied: CopiedImage,
    png: OnceLock<Option<Arc<[u8]>>>,
}

impl Content {
    /// Returns a copy of `text`, which history tools leave out if it `is_secret`.
    pub(crate) fn text(text: String, is_secret: bool) -> Arc<Content> {
        Arc::new(Content {
            text: Some(text.into()),
            picture: None,
            is_secret,
        })
    }

    /// Returns a copy of an image and the text beside it.
    pub(crate) fn image(mut copied: CopiedImage) -> Arc<Content> {
        Arc::new(Content {
            text: copied.text.take().map(Arc::from),
            picture: Some(Picture {
                copied,
                png: OnceLock::new(),
            }),
            is_secret: false,
        })
    }

    #[cfg(all(feature = "x11", target_os = "linux"))]
    pub(crate) fn is_secret(&self) -> bool {
        self.is_secret
    }

    /// Returns the types that it is offered under, the best one first.
    pub(crate) fn types(&self) -> impl Iterator<Item = &'static str> + use<> {
        let text = self.text.as_ref().map(|_| TEXT_MIMES);
        self.picture
            .as_ref()
            .map(|_| PNG_MIME)
            .into_iter()
            .chain(text.into_iter().flatten())
            .chain(self.is_secret.then_some(SECRET_MIME))
    }

    /// Returns the bytes of the type `mime`, if it has that. The first call for the image
    /// encodes it, which can take long, and other calls wait for that.
    pub(crate) fn bytes(&self, mime: &str) -> Option<Arc<[u8]>> {
        if mime == PNG_MIME {
            let picture = self.picture.as_ref()?;
            let encode = || (picture.copied.encode)(&picture.copied.image).map(Arc::from);
            return picture.png.get_or_init(encode).clone();
        }
        if mime == SECRET_MIME {
            return self.is_secret.then(|| Arc::from(*b"secret"));
        }
        let text = self.text.clone().filter(|_| TEXT_MIMES.contains(&mime))?;
        Some(text.into())
    }

    /// Returns whether [`bytes`](Self::bytes) has all of the types at hand.
    #[cfg(all(feature = "x11", target_os = "linux"))]
    pub(crate) fn is_encoded(&self) -> bool {
        let mut picture = self.picture.iter();
        picture.all(|picture| picture.png.get().is_some())
    }

    /// Returns the text for the app itself.
    pub(crate) fn own_text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// Returns the image for the app itself.
    pub(crate) fn own_image(&self) -> Option<PastedImage> {
        let picture = self.picture.as_ref()?;
        Some(PastedImage::Own(picture.copied.image.clone()))
    }
}

/// Returns the text that a program sent. A program that sent nothing has none.
pub(crate) fn text_of(bytes: Option<Vec<u8>>) -> Option<String> {
    bytes.filter(|bytes| !bytes.is_empty()).map(decode)
}

/// Decodes the bytes a paste received as text.
///
/// Invalid UTF-8 is replaced with U+FFFD rather than refusing the paste, so
/// text from an application that mislabels its encoding still arrives.
pub(crate) fn decode(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    }
}

/// Which content of a drag is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The list of files or links.
    List,
    /// The plain text.
    Text,
}

impl Part {
    /// Returns how many bytes it may have.
    pub(crate) fn limit(self) -> usize {
        match self {
            Part::List => LIST_LIMIT,
            Part::Text => READ_LIMIT,
        }
    }

    /// Returns what the `bytes` that a program sent for it hold, if that is anything.
    pub(crate) fn parse(self, bytes: Vec<u8>) -> Option<Dragged> {
        match self {
            Part::Text => text_of(Some(bytes)).map(|text| Dragged::Text(DroppedText::new(text))),
            Part::List => {
                let paths = paths_from_uri_list(&bytes);
                if paths.is_empty() {
                    let links = DroppedText::from_uri_list(&decode(bytes));
                    return links.map(Dragged::Text);
                }
                let files = paths.into_iter().map(DroppedFile::from_path);
                Some(Dragged::Files(files.collect()))
            }
        }
    }
}

/// What a drag of another program carries.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Dragged {
    /// Files, which count more than a text beside them.
    Files(Vec<DroppedFile>),
    /// Text or links.
    Text(DroppedText),
}

impl Dragged {
    /// Returns what the app hears while it is over `position`.
    pub(crate) fn hovers(&self, position: Point) -> InputEvent {
        match self {
            Dragged::Files(files) => InputEvent::FileHovered {
                files: files.clone(),
                position,
            },
            Dragged::Text(_) => InputEvent::TextHovered { position },
        }
    }

    /// Returns what the app hears once it falls at `position`.
    pub(crate) fn falls(self, position: Point) -> InputEvent {
        match self {
            Dragged::Files(files) => InputEvent::FileDropped { files, position },
            Dragged::Text(text) => InputEvent::TextDropped { text, position },
        }
    }
}

/// Parses the paths of a `text/uri-list`, the type a file manager offers.
///
/// Every line is one URI. Lines that name no `file` URI, that name a file
/// on another host, or that start with a comment mark yield nothing, and
/// the percent escapes of the rest are decoded. A path containing a NUL
/// byte yields nothing. A line that ends in a carriage return keeps its
/// paths, which is the form the protocol writes.
pub(crate) fn paths_from_uri_list(list: &[u8]) -> Vec<PathBuf> {
    list.split(|&byte| byte == b'\n')
        .filter_map(|mut uri| {
            while let Some(line) = uri.strip_suffix(b"\r") {
                uri = line;
            }
            if uri.is_empty() || uri.starts_with(b"#") {
                return None;
            }
            let rest = uri.strip_prefix(b"file://")?;
            // A URI with no authority names a file of this machine, and so
            // does one whose authority is exactly `localhost`. An authority
            // of another machine names a file this app cannot open.
            let path = match rest.strip_prefix(b"localhost") {
                Some(path) if path.starts_with(b"/") => path,
                None if rest.starts_with(b"/") => rest,
                _ => return None,
            };
            let path = percent_decode(path);
            if path.contains(&0) {
                return None;
            }
            Some(PathBuf::from(OsString::from_vec(path)))
        })
        .collect()
}

/// Decodes the percent escapes of a URI into bytes.
///
/// A byte sequence that is not a valid escape stays as it is, so a list
/// that is not quite a list still yields what it can.
fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                decoded.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    decoded
}

/// What an app does with the drags of other programs.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Hears {
    /// Whether it reacts before the drag falls, so that its list is read early.
    pub(crate) hover: bool,
    /// Whether it takes text.
    pub(crate) text: bool,
}

impl Hears {
    pub(crate) fn of(app: &App) -> Hears {
        Hears {
            hover: app.wants_file_hover() || app.wants_text_hover(),
            text: app.wants_text_drop(),
        }
    }
}

/// Returns what other apps get of `payload`, under the names of its types.
pub(crate) fn types_of(payload: &DragPayload) -> Vec<Typed> {
    let texts = |text: &str| {
        let bytes: Arc<[u8]> = text.as_bytes().into();
        let each = TEXT_MIMES.iter();
        each.map(move |name| (String::from(*name), Arc::clone(&bytes)))
            .collect::<Vec<_>>()
    };
    let list = |uris: &[String]| {
        let lines: String = uris.iter().map(|uri| format!("{uri}\r\n")).collect();
        (String::from(URI_LIST_MIME), Arc::from(lines.into_bytes()))
    };
    match payload {
        DragPayload::Text(text) => texts(text),
        DragPayload::Uris(uris) => {
            let is_whole = |uri: &&String| !uri.is_empty() && !uri.contains(['\r', '\n']);
            let uris: Vec<_> = uris.iter().filter(is_whole).cloned().collect();
            if uris.is_empty() {
                return Vec::new();
            }
            let mut types = vec![list(&uris)];
            types.extend(texts(&uris.join("\n")));
            types
        }
        DragPayload::Files(paths) => {
            let paths = paths.iter().filter(|path| path.is_absolute());
            let uris: Vec<_> = paths.map(PathBuf::as_path).map(file_uri).collect();
            if uris.is_empty() {
                return Vec::new();
            }
            vec![list(&uris)]
        }
        DragPayload::Custom(name, bytes) => {
            let fits = (1..=LONGEST_TYPE).contains(&name.len()) && !name.contains('\0');
            let typed = || (name.clone(), Arc::from(bytes.as_slice()));
            fits.then(typed).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

/// Returns the URI of the file at `path`, whose bytes need not be UTF-8.
fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(byte.into());
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

#[cfg(test)]
#[path = "exchange_tests.rs"]
mod tests;
