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
pub(super) type SharedImages = Rc<RefCell<Images>>;

type Answer = UiSender<Option<PastedImage>>;

/// The copies and pastes of images that are on their way.
pub(super) struct Images {
    /// Wakes the loop.
    waker: Waker,
    /// What the app copied last, until the system has it.
    copy: Option<Copied>,
    /// The pastes that the loop has yet to begin.
    wanted: Vec<Answer>,
    /// The pastes that wait for the answer to a request.
    asked: Vec<(AsyncRequestSerial, Vec<Answer>)>,
}

struct Copied {
    content: Arc<Content>,
    /// Brings the PNG once it is encoded.
    png: Receiver<Option<Arc<[u8]>>>,
}

/// The clipboard of the system, whose `text` goes another way than its images.
pub(super) struct SystemClipboard {
    pub(super) text: Box<dyn Clipboard>,
    pub(super) images: SharedImages,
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
        if let Some(copy) = &self.images.borrow().copy {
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
        let waker = self.images.borrow().waker.clone();
        let encoded = Arc::clone(&content);
        let encode = move || {
            let _ = send.send(encoded.bytes(PNG_MIME));
            waker.wake();
        };
        let thread = thread::Builder::new().name("smudge-clipboard".into());
        if thread.spawn(encode).is_err() {
            return false;
        }
        self.images.borrow_mut().copy = Some(Copied { content, png });
        true
    }

    fn read_image(&mut self, types: &'static [&'static str]) -> Reading<PastedImage> {
        if let Some(copy) = &self.images.borrow().copy {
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
    pub(super) fn new(waker: Waker) -> SharedImages {
        Rc::new(RefCell::new(Images {
            waker,
            copy: None,
            wanted: Vec::new(),
            asked: Vec::new(),
        }))
    }

    /// Hands an image that is encoded to the system, and begins the pastes.
    pub(super) fn serve(&mut self, event_loop: &dyn ActiveEventLoop) {
        let png = self.copy.as_ref().map(|copy| copy.png.try_recv());
        if let Some(Ok(_) | Err(TryRecvError::Disconnected)) = png
            && let Some(copy) = self.copy.take()
        {
            put(
                event_loop,
                &copy.content,
                png.and_then(Result::ok).flatten(),
            );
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
    pub(super) fn finish(&mut self, event_loop: &dyn ActiveEventLoop) {
        if let Some(copy) = self.copy.take() {
            let png = copy.png.recv_timeout(LAST_WAIT).ok().flatten();
            put(event_loop, &copy.content, png);
        }
    }

    /// Takes the `value` that answers the request `serial`, and returns whether that
    /// was for an image.
    pub(super) fn hear(&mut self, serial: AsyncRequestSerial, value: &dyn TypedData) -> bool {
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
fn put(event_loop: &dyn ActiveEventLoop, content: &Content, png: Option<Arc<[u8]>>) {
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
