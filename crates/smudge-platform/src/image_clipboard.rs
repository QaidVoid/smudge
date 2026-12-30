//! Images on the clipboard of Windows and macOS.
//!
//! The windowing library carries the bytes of a PNG as they are. It decodes nothing and
//! copies only what another program really sent. It reaches the clipboard through the
//! running loop alone, so a copy and a paste of an image wait for the loop, and text
//! takes a way of its own.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use smudge_core::channel::UiSender;
use smudge_core::clipboard::{Clipboard, CopiedImage, PastedImage, Reading};
use smudge_core::diagnostics::warn;
use winit::data_transfer::{DataTransferSend, DataTransferSendBuilder, TypeHint, TypedData};
use winit::event_loop::{ActiveEventLoop, AsyncRequestSerial};

use crate::backend::Waker;
use crate::exchange::{Content, PNG_MIME, READ_LIMIT};

const PNG: TypeHint = TypeHint::Image {
    extension_hint: Some("png"),
};

/// How long an app that ends waits for the image it copied last.
const LAST_WAIT: Duration = Duration::from_secs(2);

/// How often a clipboard that another program holds open is tried, and the pause in
/// between.
const TRIES: usize = 5;
const PAUSE: Duration = Duration::from_millis(5);

/// The images that wait for the loop, which the clipboard and the loop share.
pub(crate) type SharedImages = Rc<RefCell<Images>>;

type Answer = UiSender<Option<PastedImage>>;

/// The copies and pastes of images that are on their way.
pub(crate) struct Images {
    /// Wakes the loop.
    waker: Waker,
    /// What the app copied last, until the system has it or something else.
    copy: Option<Copied>,
    /// Tells what is on the clipboard of the system.
    mark: fn() -> Mark,
    /// Who owns that clipboard after a copy of an image.
    own: Option<usize>,
    /// The pastes that the loop has yet to begin.
    wanted: Vec<Answer>,
    /// The pastes that wait for the answer to a request.
    asked: Vec<(AsyncRequestSerial, Vec<Answer>)>,
}

struct Copied {
    content: Arc<Content>,
    /// Brings the PNG once it is encoded.
    png: Receiver<Encoded>,
    /// What was on the clipboard of the system when the app copied this.
    before: Mark,
}

type Encoded = Option<Arc<[u8]>>;

/// Tells one content of the clipboard from another.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mark {
    count: isize,
    /// The window that put it there, which only Windows tells.
    owner: Option<usize>,
}

/// The clipboard of the system, whose `text` goes another way than its images.
pub(crate) struct SystemClipboard {
    pub(crate) text: Box<dyn Clipboard>,
    pub(crate) images: SharedImages,
}

impl SystemClipboard {
    /// Forgets an image that a text has replaced, and returns whether it `has`.
    fn replaced(&self, has: bool) -> bool {
        if has {
            self.images.borrow_mut().copy = None;
        }
        has
    }
}

impl Clipboard for SystemClipboard {
    fn get(&mut self) -> Option<String> {
        if let Some(copy) = self.images.borrow_mut().pending() {
            return copy.content.own_text().map(String::from);
        }
        self.text.get()
    }

    fn set(&mut self, text: String) {
        self.try_set(text);
    }

    fn try_set(&mut self, text: String) -> bool {
        let has = self.text.try_set(text);
        self.replaced(has)
    }

    fn try_set_sensitive(&mut self, text: String) -> bool {
        let has = self.text.try_set_sensitive(text);
        self.replaced(has)
    }

    fn try_set_sensitive_for_cut(&mut self, text: String) -> bool {
        self.try_set_sensitive(text)
    }

    /// Encodes the image at once, because macOS wants all bytes of a copy and Windows
    /// would ask for them on the thread of the window.
    fn try_set_image(&mut self, copy: CopiedImage) -> bool {
        let content = Content::image(copy);
        let (send, png) = channel();
        let mut images = self.images.borrow_mut();
        let waker = images.waker.clone();
        let encoded = Arc::clone(&content);
        let encode = move || {
            let _ = send.send(encoded.bytes(PNG_MIME));
            waker.wake();
        };
        let thread = thread::Builder::new().name("smudge-clipboard".into());
        if thread.spawn(encode).is_err() {
            return false;
        }
        let before = (images.mark)();
        images.copy = Some(Copied {
            content,
            png,
            before,
        });
        true
    }

    fn read_image(&mut self, types: &'static [&'static str]) -> Reading<PastedImage> {
        if let Some(copy) = self.images.borrow_mut().pending() {
            return Reading::Done(copy.content.own_image());
        }
        if !types.contains(&PNG_MIME) {
            return Reading::Done(None);
        }
        let images = Rc::clone(&self.images);
        Reading::Waits(Box::new(move |answer| {
            let mut images = images.borrow_mut();
            images.wanted.push(answer);
            images.waker.wake();
        }))
    }
}

impl Images {
    pub(crate) fn new(waker: Waker, mark: fn() -> Mark) -> SharedImages {
        Rc::new(RefCell::new(Images {
            waker,
            copy: None,
            mark,
            own: None,
            wanted: Vec::new(),
            asked: Vec::new(),
        }))
    }

    /// Returns the copy that is on its way, unless another program copied something
    /// since. Windows counts on when a program takes the image that the app copied
    /// before, whose owner then stays the same.
    fn pending(&mut self) -> Option<&Copied> {
        let copy = self.copy.as_ref()?;
        let now = (self.mark)();
        let is_own = now.owner.is_some() && now.owner == self.own;
        if now.count != copy.before.count && !is_own {
            self.copy = None;
        }
        self.copy.as_ref()
    }

    /// Takes the copy once its image is encoded.
    fn encoded(&mut self) -> Option<(Arc<Content>, Encoded)> {
        let png = self.pending()?.png.try_recv();
        if matches!(png, Err(TryRecvError::Empty)) {
            return None;
        }
        Some((self.copy.take()?.content, png.ok().flatten()))
    }

    /// Takes the copy after a wait for its image, without one that takes too long.
    fn last(&mut self) -> Option<(Arc<Content>, Encoded)> {
        let png = self.pending()?.png.recv_timeout(LAST_WAIT);
        self.pending()?;
        Some((self.copy.take()?.content, png.ok().flatten()))
    }

    /// Hands an image that is encoded to the system, and begins the pastes.
    pub(crate) fn serve(&mut self, event_loop: &dyn ActiveEventLoop) {
        if let Some((content, png)) = self.encoded() {
            put(event_loop, &content, png);
            self.own = (self.mark)().owner;
        }
        if self.wanted.is_empty() {
            return;
        }
        let answers = std::mem::take(&mut self.wanted);
        match ask(event_loop) {
            Some(serial) => self.asked.push((serial, answers)),
            None => tell(answers, None),
        }
    }

    /// Hands the last copy to the system before the app ends. Its text goes alone if the
    /// image takes too long.
    pub(crate) fn finish(&mut self, event_loop: &dyn ActiveEventLoop) {
        if let Some((content, png)) = self.last() {
            put(event_loop, &content, png);
        }
    }

    /// Takes the `value` that answers the request `serial`, and returns whether that
    /// was for an image.
    pub(crate) fn hear(&mut self, serial: AsyncRequestSerial, value: &dyn TypedData) -> bool {
        let mut asked = self.asked.iter();
        let Some(index) = asked.position(|(request, _)| *request == serial) else {
            return false;
        };
        let (_, answers) = self.asked.swap_remove(index);
        let bytes = value.try_as_bytes().ok();
        let fits = bytes.filter(|bytes| (1..=READ_LIMIT).contains(&bytes.len()));
        tell(answers, fits.map(PastedImage::Encoded));
        true
    }
}

fn tell(answers: Vec<Answer>, image: Option<PastedImage>) {
    for answer in answers {
        let _ = answer.send(image.clone());
    }
}

/// Puts the image and the text of a copy on the clipboard.
fn put(event_loop: &dyn ActiveEventLoop, content: &Content, png: Encoded) {
    if png.is_none() && content.own_text().is_none() {
        return;
    }
    let data = || -> Box<dyn DataTransferSend> {
        let mut data = DataTransferSendBuilder::new(());
        if let Some(png) = png.clone() {
            data.add_type(PNG, move |(), _| Some(png.to_vec()));
        }
        if let Some(text) = content.own_text().map(String::from) {
            data.add_type(TypeHint::Plaintext, move |(), _| Some(text.clone()));
        }
        data.build()
    };
    if with_patience(|| event_loop.set_clipboard(data()).ok()).is_none() {
        warn("the clipboard did not take the copied image");
    }
}

/// Asks for the PNG on the clipboard, if it has one.
fn ask(event_loop: &dyn ActiveEventLoop) -> Option<AsyncRequestSerial> {
    let id = with_patience(|| event_loop.clipboard().ok())??;
    let offers = event_loop.data_transfer(id).ok()?;
    if !offers.has_type(&PNG) {
        return None;
    }
    event_loop.fetch_data_transfer(id, &PNG).ok()
}

/// Tries again for a moment, because Windows lets one program at a time open the
/// clipboard.
fn with_patience<T>(mut act: impl FnMut() -> Option<T>) -> Option<T> {
    for _ in 1..TRIES {
        if let Some(done) = act() {
            return Some(done);
        }
        thread::sleep(PAUSE);
    }
    act()
}

/// Returns the mark of what is on the clipboard of the system.
#[cfg(target_os = "macos")]
pub(crate) fn mark() -> Mark {
    let clipboard = objc2_app_kit::NSPasteboard::generalPasteboard();
    Mark {
        count: clipboard.changeCount(),
        owner: None,
    }
}

/// Returns the mark of what is on the clipboard of the system.
#[cfg(windows)]
pub(crate) fn mark() -> Mark {
    use clipboard_win::raw::{get_owner, seq_num};
    Mark {
        count: seq_num().map_or(0, |count| count.get() as isize),
        owner: get_owner().map(|window| window.addr().get()),
    }
}

#[cfg(test)]
#[path = "image_clipboard_tests.rs"]
mod tests;
