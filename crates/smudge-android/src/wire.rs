//! What crosses the boundary between Java and Rust.
//!
//! Only Java calls Rust, through the class `dev.smudge.Native`, and always on
//! Android's UI thread except for `publish`. A call returns after its work is
//! done and never calls back, apart from those of a screen reader, which make
//! objects of Android and raise its events. What the app wants from Android
//! waits in the header of the integer stream, and `SmudgeView.java` carries it
//! out after the call returned, so no call can meet a driver that still runs
//! another one.
//!
//! # The methods
//!
//! | Method | Takes | Does |
//! | --- | --- | --- |
//! | `wakes` | now | Takes the present value of `System.nanoTime`, which later times count from. Returns a file descriptor that Java then owns. It becomes readable when the app has work that no other call brings, mostly from another thread |
//! | `create` | view, width, height, density | The app shows in this view from now on. The first one starts the app |
//! | `restore` | files, folder, task, record, tasks | The app keeps its own files in `files`. A new activity has this record from before, an empty one that stands for the file of its task in `folder`, or none. Comes before the `create` of its view |
//! | `save` | file | Returns the record that Android shall keep for the activity, an empty one when it is in the file, or null when the app keeps nothing |
//! | `forget` | file | The activity finished, so the file of its task goes away |
//! | `started` | view | The activity of the view is on the screen |
//! | `resized` | view, width, height, density | The view has this size in pixels, and this number of pixels per logical pixel |
//! | `paused` | view, paused | Whether something else has the person's attention while the view may still show |
//! | `insets` | view, left, top, right, bottom, keyboard, ahead | What the system's bars and the cutout cover at each edge of the view, and how far the keyboard reaches from its bottom, in pixels. When it is ahead, the keyboard is still on its way there, and only the edges count |
//! | `fontScale` | twelve sizes | What the sizes of `TextScale::SAMPLED` are on this device with the person's text size, in logical pixels |
//! | `appearance` | dark, contrast, reduced motion, solid, accent | What Android's settings say about the look of apps. It is solid below Android 12, which cannot blur what lies behind a node. The accent is a color, or zero without one. Java calls it before `create` too, so that the first frame fits |
//! | `locale` | languages, formats, 24 hours, listed | The person's languages in order, as tags with commas between them, the tag whose formats dates and numbers take, and whether their clock counts 24 hours. In a debug build from Android 13 on, the last one has the languages that the package lists, and otherwise it is null. Java calls it before `create` too |
//! | `backMoves` | view, progress, edge | The back gesture has come this far, from 0 to 1, from the left edge (0), the right one (1) or none |
//! | `backStops` | view | The person let go of the back gesture |
//! | `back` | view | The person asked to go back while the last answer had [`BACK`] |
//! | `frame` | view, time | The display refreshed at this value of `System.nanoTime`. Draws a frame if the app asked for one |
//! | `motion` | view, action, which, buttons, pointers, samples, who, times, axes | Pointers did something, as described below |
//! | `longPress` | milliseconds | A finger rests this long before it is a long press |
//! | `focus` | view, focused | Whether the window of the view has the focus |
//! | `key` | view, connection, action, code, state, character | A key went down (0), up (1) or repeats (2), by Android's code and bits for the keys held with it, with the character it types or zero. The connection is the one that the keyboard sent it through, or [`FROM_KEYS`] |
//! | `connect` | view | Makes a connection for the keyboard to the focused field, which changes nothing |
//! | `edit` | connection, what, a, b, caret, text | The keyboard does one of the things from [`COMMIT`] on |
//! | `read` | connection, what, a, b | Returns the answer to one of the questions from [`BEFORE`] on as a direct buffer, or null. The connection zero stands for the focused field, which Java asks about for itself |
//! | `woke` | nothing | The descriptor became readable, or [`WAIT`] has passed |
//! | `stopped` | view | The activity left the screen |
//! | `destroyed` | view, finishing | The activity of the view ended. The app ends too when it finished, unless another view shows the app |
//! | `trim` | nothing | Frees what the next frame can make anew, unless the app is on the screen |
//! | `clipboard` | view, connection, action, text | The person copies, cuts, pastes or uses the menu, or the clipboard took a text or has one, as the module `host::services` lists them. The connection is the one that the keyboard asked through, [`FROM_KEYS`] or [`FROM_MENU`] |
//! | `clip` | text | Whether the clipboard has text, which Java learns from its description |
//! | `service` | nothing | Takes the next thing to do for the app after a call that asked for [`SERVICES`], and returns what it is, or zero after the last one. The module `host::services` lists them |
//! | `serviceText` | nothing | Returns the text that belongs to it in UTF-8 as a direct buffer, which counts until the next `service` |
//! | `opened` | opened | Whether an app took the link that `service` returned |
//! | `bridge` | nothing | Takes the next thing that a handler of the app shall do after a call that asked for [`BRIDGE`]. Returns it as a direct buffer, which counts until the next `bridge` and is empty after the last one. The module `bridge` describes the record |
//! | `replied` | call, message, failure | What became of a call: the message, the text of the failure, or neither when it was cancelled. A call that has its answer already changes nothing |
//! | `event` | handler, message | The handler sent an event |
//! | `publish` | handler, topic, message | The handler published a message, or one that was too long when it is null. This one runs on any thread, and never touches the app |
//! | `viewAt` | view, x, y, whether a finger asks | Returns the number of the hosted view at this place, or zero where the app has something above it, also something that fades out. Java asks only while the window has such a view |
//! | `viewHeight` | number, width, pixels | A hosted view of this number wants to be this high at this width |
//! | `holds` | view, number | Android's focus went into the hosted view with this number. Where [`HOLDER`] has another one after that, the app keeps the focus from it |
//! | `ints`, `floats` | nothing | Return the memory of a stream as a direct buffer |
//! | `bitmap` | number | Returns the pixels of a bitmap that the last picture brings or changes as a direct buffer |
//! | `systemFonts` | nothing | Returns whether text can use the fonts of the system. Java asks before the first `create`, so that it can name an emoji font first |
//! | `refreshRate` | rate | How many times a second the display refreshes now. Java tells it before a frame while the app asks for [`LIMITED`] |
//! | `reads` | nothing | Returns whether the app has the methods below |
//! | `node` | the view, view, id | Returns what Android calls the node with this number of the app's accessibility tree, or null without one. The number -1 stands for the whole view |
//! | `focused` | the view, view, kind | Returns the node that has the focus of the keyboard (1) or of the reader (2), or null |
//! | `act` | view, id, action, arguments, text | The reader does something to a node. The numbers of the actions are Android's, and the text is the one to set, or null |
//! | `hover` | view, action, x, y | A finger explores the view, in physical pixels. The action is Android's for a mouse that hovers |
//! | `hosted` | view, node | Returns the number of the hosted view that stands in this node, -1 for one that another node has, or zero for a node of the app. Java asks only while the app has a view |
//! | `slot` | view, number | Returns Android's number for the node that the hosted view with this number stands in, or -1 for the whole view while nobody asked for that node |
//! | `visits` | view, number | The reader went to the hosted view with this number |
//! | `leaves` | view, number | That view goes, or stops to show, with the reader on it |
//! | `tell` | the view | Raises the events that wait after a call that asked for [`TELL`], and returns the number of the hosted view that the reader has to go to, or zero. It is -1 while the reader has lost its place and Android has asked for no node near it, and Java calls again after the next one. Android can ask for a node meanwhile |
//! | `unread` | nothing | No reader is on anymore |
//!
//! The view that shows the app has the highest number. A call with any other
//! number changes nothing, because Android can destroy an activity after it
//! created the next one. An older view that shows again comes with a new
//! number through `create`. A size is zero until the view has one.
//!
//! Every method but `wakes`, `restore`, `save`, `forget`, `clip`, `service`,
//! `publish`, `viewAt`, `systemFonts`, `reads`, `hosted`, `slot`, `visits`,
//! `tell`, `unread` and those that return a buffer or a node returns the number
//! of the streams' memory, which starts at one and changes when a stream outgrew
//! its memory or gave it back. The buffers Java got before then point to freed
//! memory, so it calls `ints` and `floats` again before it reads.
//!
//! The methods below `reads` are the only ones that Android can cause while
//! another call runs, when a handler of the app calls Java and that asks for the
//! accessibility tree. They change nothing then, and return null or zero.
//!
//! # The pointers
//!
//! `motion` tells one `MotionEvent`. The action is one of the constants from
//! [`DOWN`] to [`WHEEL`]. It concerns the pointer at the place `which`, or
//! all of them when that is -1. The buttons are those that Android calls
//! pressed, as its own bits. The array `who` holds [`WHO`] integers for each
//! pointer: Android's number for it and the type of its tool, which is a mouse
//! for a touchpad that moves the pointer and [`TOUCHPAD`] for the fingers on
//! one that swipe or pinch. The array `times` holds the time of
//! each sample as a value of `System.nanoTime`, oldest first, and the last
//! sample is the event itself. The array `axes` holds [`AXES`] floats for each
//! pointer of each sample: its place from the top left corner of the view in
//! physical pixels, its pressure from 0 to 1, how far it leans from upright
//! and the direction it points in, both in radians. For a [`WHEEL`] the third
//! and the fourth float are how far the content scrolls to the right and down
//! instead, in physical pixels, and the buttons are Android's bits for the keys
//! held with it. Java keeps the arrays for the next event, so
//! they can be longer than what they hold.
//!
//! # The streams
//!
//! Both streams are in the machine's byte order. They hold the last picture
//! until the next one replaces it, and Java copies them when
//! [`PICTURE`] says so. The integer stream begins with [`HEADER`] integers,
//! whose places are the constants from [`INTS`] to [`BITMAPS`]. Every call
//! writes [`REQUESTS`] and [`WAIT`] anew. The commands follow. Each is one of
//! the constants from [`CLEAR`] on, then its integers, while its floats are
//! the next ones of the float stream.
//!
//! Java counts the pictures it copies. When [`COUNT`] says another number, one
//! got lost, and the picture can draw with something that never came. Java then
//! takes only the places of the hosted views from it and creates the view anew.
//!
//! Lengths are physical pixels from the top left corner of the view. Four
//! edges are the left, the top, the right and the bottom one. Four radii go
//! around the shape from its top left corner. A color is `0xAARRGGBB` with
//! straight alpha. Every number is finite, and every clip, layer, group and matrix ends
//! with a [`RESTORE`] of its own.
//!
//! # The keyboard
//!
//! Every call writes the numbers from [`ANSWER`] to [`MARK_END`] into the
//! header, for the field that has the focus. The bits from [`BEGIN`] to
//! [`HIDE`] say what Java tells Android about it. Java copies all of them
//! before it does so, because Android can connect again at once.
//!
//! A connection counts until Java closes it, however many newer ones there
//! are, and its calls change nothing once its field has lost the focus. Edits
//! apply at once, also inside a batch. What Android is told waits for the end
//! of the batch, except to show or hide the keyboard, and to begin again once a
//! frame ran meanwhile. Offsets and lengths count UTF-16 units.
//!
//! An answer to [`AROUND`] holds 65,536 units at most. Where the text that was
//! asked for is longer, it is the part around the selection, or around the
//! caret when the selection alone is longer. The numbers still tell where the
//! whole selection is.
//!
//! The answer to [`BEFORE`], [`AFTER`], [`SELECTED`] and [`AROUND`] holds five
//! integers and then the units of the text: where the text starts in the
//! field, where the selection was begun, where the caret is, and where the
//! mark starts and ends. A field that keeps its text to itself gives none.
//!
//! The answer to [`PLACES`] holds integers. The two ends of the selection and
//! the start of the mark are followed by the flags of the caret and its four
//! edges, and then by each marked character, its flags and its four edges. An
//! edge is the bits of a float, in physical pixels of the view. The flags are
//! those of `CursorAnchorInfo`.
//!
//! # The menu
//!
//! Every call also writes the numbers from [`MENU`] to [`MENU_TEXT_Y`]. Java
//! shows the system's floating menu with these items while there are any, and
//! closes it when there are none. It keeps the four edges free, which hold the
//! part of the selection that shows and its handles. While the start of the text
//! moves, something scrolls the field, and Java hides the menu until it rests.
//!
//! # The hosted views
//!
//! A handler of the app can make views of Android's own. A picture has a
//! [`PLACE`] for each one that is in the layout, and a [`HOSTED`] between its
//! commands where it is drawn, so what follows lies above it. A view that hides
//! when something covers it keeps its [`HOSTED`], and its [`PLACE`] says that it
//! is not drawn. Without a view the streams hold nothing about them.
//!
//! A finger that goes down on a view enters the app with [`HANDED`] too, so it
//! can scroll what is around the view. The view keeps the finger until an
//! answer has [`PANS`]. The app loses it while the view claims it, and a mouse
//! and a pen do not enter at all. Before the view hears the end of a touch,
//! Java asks `viewAt` whether the app has put something above it since.
//!
//! The element of a view is one stop of the app's focus, and [`HOLDER`] says
//! which view has it. Java then moves Android's focus into that view. Once Tab
//! finds nothing more in it, Java takes the focus back and hands that Tab to the
//! app, which goes on from the element. It does so at once where the view has
//! nothing to focus or does not show.
//!
//! # The bitmaps, the paths and the parts
//!
//! Java keeps bitmaps, paths and parts of the picture, each under numbers that
//! start at zero, and the commands draw from them. What changes in them with a
//! picture stands after its commands, from [`BITMAPS`] to the end of the integer
//! stream. Java applies it when it copies the picture, before any other call,
//! because Rust lets the pixels go after that. The records are the constants
//! from [`BITMAP`] on.
//!
//! A pixel is one byte of coverage or four bytes of premultiplied RGBA, in
//! rows without padding. Android's render thread may still draw an earlier
//! picture, so a new bitmap is a new object even when its number is an old
//! one, and a bitmap that changes keeps every pixel that a picture reads.

use std::ffi::CStr;

/// The native methods, by name and signature.
pub(crate) const METHODS: [(&CStr, &CStr); 45] = [
    (c"wakes", c"(J)I"),
    (c"create", c"(IIIF)I"),
    (
        c"restore",
        c"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[B[I)Z",
    ),
    (c"save", c"(ILjava/lang/String;)[B"),
    (c"forget", c"(Ljava/lang/String;)V"),
    (c"started", c"(I)I"),
    (c"resized", c"(IIIF)I"),
    (c"paused", c"(IZ)I"),
    (c"insets", c"(IIIIIIZ)I"),
    (c"fontScale", c"(FFFFFFFFFFFF)I"),
    (c"appearance", c"(ZZZZI)I"),
    (
        c"locale",
        c"(Ljava/lang/String;Ljava/lang/String;ZLjava/lang/String;)I",
    ),
    (c"backMoves", c"(IFI)I"),
    (c"backStops", c"(I)I"),
    (c"back", c"(I)I"),
    (c"frame", c"(IJ)I"),
    (c"motion", c"(IIIIII[I[J[F)I"),
    (c"longPress", c"(I)I"),
    (c"focus", c"(IZ)I"),
    (c"key", c"(IIIIII)I"),
    (c"connect", c"(I)I"),
    (c"edit", c"(IIIIILjava/lang/String;)I"),
    (c"read", c"(IIII)Ljava/nio/ByteBuffer;"),
    (c"woke", c"()I"),
    (c"stopped", c"(I)I"),
    (c"destroyed", c"(IZ)I"),
    (c"trim", c"()I"),
    (c"clipboard", c"(IIILjava/lang/String;)I"),
    (c"clip", c"(Z)V"),
    (c"service", c"()I"),
    (c"serviceText", c"()Ljava/nio/ByteBuffer;"),
    (c"opened", c"(Z)I"),
    (c"bridge", c"()Ljava/nio/ByteBuffer;"),
    (c"replied", c"(I[BLjava/lang/String;)I"),
    (c"event", c"(I[B)I"),
    (c"publish", c"(ILjava/lang/String;[B)V"),
    (c"viewAt", c"(IFFZ)I"),
    (c"viewHeight", c"(III)I"),
    (c"holds", c"(II)I"),
    (c"ints", c"()Ljava/nio/ByteBuffer;"),
    (c"floats", c"()Ljava/nio/ByteBuffer;"),
    (c"bitmap", c"(I)Ljava/nio/ByteBuffer;"),
    (c"systemFonts", c"()Z"),
    (c"refreshRate", c"(F)I"),
    (c"reads", c"()Z"),
];

/// The native methods that only an app has that a screen reader can read.
#[cfg(any(feature = "a11y", test))]
pub(crate) const READER: [(&CStr, &CStr); 10] = [
    (
        c"node",
        c"(Landroid/view/View;II)Landroid/view/accessibility/AccessibilityNodeInfo;",
    ),
    (
        c"focused",
        c"(Landroid/view/View;II)Landroid/view/accessibility/AccessibilityNodeInfo;",
    ),
    (c"act", c"(IIILandroid/os/Bundle;Ljava/lang/String;)I"),
    (c"hover", c"(IIFF)I"),
    (c"hosted", c"(II)I"),
    (c"slot", c"(II)I"),
    (c"visits", c"(II)V"),
    (c"leaves", c"(II)I"),
    (c"tell", c"(Landroid/view/View;)I"),
    (c"unread", c"()V"),
];

/// Where the length of the integer stream is, with its header.
pub(crate) const INTS: usize = 0;
/// Where the length of the float stream is.
pub(crate) const FLOATS: usize = 1;
/// Where the width is that the picture was drawn for.
pub(crate) const WIDTH: usize = 2;
/// Where the height is that the picture was drawn for.
pub(crate) const HEIGHT: usize = 3;
/// Where the requests are, the constants from [`FRAME`] to [`TELL`], added up.
pub(crate) const REQUESTS: usize = 4;
/// Where the time is after which to call `woke`, in milliseconds, or -1 to
/// wait for another thread.
pub(crate) const WAIT: usize = 5;
/// Where the place in the integer stream is at which the commands end and the
/// changes of the bitmaps begin.
pub(crate) const BITMAPS: usize = 6;
/// Where one is after `edit`, `key` and the `clipboard` of a connection did what
/// they were called for, and zero otherwise. After a [`BATCH_END`] it says
/// whether another batch is open.
pub(crate) const ANSWER: usize = 7;
/// Where the kind of the focused field is, from [`PLAIN`] to [`PASSWORD`] and
/// with [`LINES`] and [`SECRET`], or zero without one.
pub(crate) const KIND: usize = 8;
/// Where the number of the connection is that `connect` made, or zero.
pub(crate) const CONNECTION: usize = 9;
/// Where the action is that the keyboard offers for it, [`NEXT`] or [`DONE`].
pub(crate) const ACTION_KEY: usize = 10;
/// Where the end of the selection is that it was begun at.
pub(crate) const SELECTION_START: usize = 11;
/// Where the caret is.
pub(crate) const SELECTION_END: usize = 12;
/// Where the text starts that the keyboard still works on, or -1.
pub(crate) const MARK_START: usize = 13;
/// Where that text ends, or -1.
pub(crate) const MARK_END: usize = 14;
/// Where the items of the menu are, from [`MENU_CUT`] to [`MENU_ALL`], added
/// up, or zero while it is closed.
pub(crate) const MENU: usize = 15;
/// Where the left edge of the text is that the menu stands beside.
pub(crate) const MENU_LEFT: usize = 16;
/// Where its top edge is.
pub(crate) const MENU_TOP: usize = 17;
/// Where its right edge is.
pub(crate) const MENU_RIGHT: usize = 18;
/// Where its bottom edge is.
pub(crate) const MENU_BOTTOM: usize = 19;
/// Where the text of the field starts, from the left, which can lie outside of
/// the view. For a selection over many texts it is the first one that shows,
/// and its number is added, so another text in the same place differs too.
pub(crate) const MENU_TEXT_X: usize = 20;
/// Where it starts from the top.
pub(crate) const MENU_TEXT_Y: usize = 21;
/// Where the number of the picture is, which is one for the first picture after
/// Java started with nothing kept, and one more for each that follows.
pub(crate) const COUNT: usize = 22;
/// Where the look of the mouse pointer is, as a type of Android's `PointerIcon`,
/// or -1 for the one that the system chooses.
pub(crate) const ICON: usize = 23;
/// Where the number of the hosted view is whose element has the focus of the app,
/// or zero, also where another element shows that view.
pub(crate) const HOLDER: usize = 24;
/// Where the number of that element is, which is zero while no element of a
/// hosted view has the focus.
#[cfg_attr(not(test), expect(dead_code, reason = "it stands right after HOLDER"))]
pub(crate) const STOP: usize = 25;
/// How many integers come before the commands.
pub(crate) const HEADER: usize = 26;

/// Call `frame` at the next refresh of the display.
pub(crate) const FRAME: i32 = 1;
/// The streams hold a new picture.
pub(crate) const PICTURE: i32 = 2;
/// The app has ended, so finish the activity.
pub(crate) const FINISH: i32 = 4;
/// The app takes the back action. Without it the action is the system's.
pub(crate) const BACK: i32 = 8;
/// Call `service` until it returns zero.
pub(crate) const SERVICES: i32 = 16;
/// Keep the screen on. Without it the screen may go off.
pub(crate) const SCREEN_ON: i32 = 32;
/// The keyboard works on another field now, or on a text that the app changed,
/// so it connects again.
pub(crate) const BEGIN: i32 = 64;
/// The selection or the mark changed.
pub(crate) const SELECTION: i32 = 128;
/// The text changed that a connection watches.
pub(crate) const TEXT: i32 = 256;
/// The places changed that a connection watches, or it asked for them.
pub(crate) const CARET: i32 = 512;
/// Show the keyboard.
pub(crate) const SHOW: i32 = 1024;
/// Hide the keyboard.
pub(crate) const HIDE: i32 = 2048;
/// Call `bridge` until the buffer it returns is empty.
pub(crate) const BRIDGE: i32 = 4096;
/// A finger moved the caret or an end of the selection, so give the light
/// touch of the phone for that.
pub(crate) const TICK: i32 = 8192;
/// A finger scrolls the app, which has hosted views, or did so before it was
/// lifted in this call. The one that has the finger loses it.
pub(crate) const PANS: i32 = 16384;
/// The app limits its frame rate, so leave the mode of the display to Android.
pub(crate) const LIMITED: i32 = 32768;
/// The new picture is light behind the bar at the top, so the icons there have
/// to be dark. A new picture without it needs light ones.
pub(crate) const DARK_ICONS: i32 = 65536;
/// The same for the bar at the bottom.
pub(crate) const DARK_ICONS_BELOW: i32 = 131072;
/// The app is laid out from right to left, so the view is too.
pub(crate) const MIRRORED: i32 = 524288;
/// Call `tell`, because a screen reader has something to hear.
#[cfg(feature = "a11y")]
pub(crate) const TELL: i32 = 262144;

/// The item that cuts.
pub(crate) const MENU_CUT: i32 = 1;
/// The item that copies.
pub(crate) const MENU_COPY: i32 = 2;
/// The item that pastes.
pub(crate) const MENU_PASTE: i32 = 4;
/// The item that selects everything.
pub(crate) const MENU_ALL: i32 = 8;

/// Stands for a real keyboard where a call names a connection.
pub(crate) const FROM_KEYS: i32 = 0;
/// Stands for the menu where a call names a connection.
pub(crate) const FROM_MENU: i32 = -1;

/// A field for any text.
pub(crate) const PLAIN: i32 = 1;
/// A field for a number.
pub(crate) const NUMBER: i32 = 2;
/// A field for an email address.
pub(crate) const EMAIL: i32 = 3;
/// A field that hides its text.
pub(crate) const PASSWORD: i32 = 4;
/// A field for a phone number.
pub(crate) const PHONE: i32 = 5;
/// A field for a URL.
pub(crate) const URL: i32 = 6;
/// The text can have several lines. This is added to the kind.
pub(crate) const LINES: i32 = 16;
/// The field shows its text and keeps it to itself. This is added to the kind.
pub(crate) const SECRET: i32 = 32;

/// Android's number for the action that goes to the next field.
pub(crate) const NEXT: i32 = 5;
/// Android's number for the action that is done with the last one.
pub(crate) const DONE: i32 = 6;

/// `key` tells that a key was let go of.
pub(crate) const KEY_UP: i32 = 1;
/// `key` tells that a key is still held down.
pub(crate) const KEY_REPEAT: i32 = 2;
/// This bit of the state of a key says that Alt took part in the character it
/// types, so the key is no shortcut. Android gives the bit no meaning.
pub(crate) const ALT_TYPED: i32 = 16777216;

/// Puts the text in the place of the mark, or else of the selection. A one in
/// `a` puts the caret behind a text that replaces nothing where `caret` is
/// zero, as some versions of Android do.
pub(crate) const COMMIT: i32 = 1;
/// Does what [`COMMIT`] does and marks the text.
pub(crate) const COMPOSE: i32 = 2;
/// Marks the text from `a` to `b`, or none when they are the same.
pub(crate) const REGION: i32 = 3;
/// Ends the mark and keeps its text.
pub(crate) const FINISH_MARK: i32 = 4;
/// Deletes `a` units before the selection and the mark, and `b` behind them.
pub(crate) const DELETE: i32 = 5;
/// Does what [`DELETE`] does and counts characters.
pub(crate) const DELETE_POINTS: i32 = 6;
/// Selects from `a` to `b`, unless one of them lies outside the text.
pub(crate) const SELECT: i32 = 7;
/// Selects everything.
pub(crate) const SELECT_ALL: i32 = 8;
/// Puts the text in the place of what lies from `a` to `b`.
pub(crate) const REPLACE: i32 = 9;
/// Opens a batch.
pub(crate) const BATCH: i32 = 10;
/// Ends a batch.
pub(crate) const BATCH_END: i32 = 11;
/// Presses the action key. In `a` is Android's number for the action.
pub(crate) const ACTION: i32 = 12;
/// Watches the text while `a` is one.
pub(crate) const WATCH_TEXT: i32 = 13;
/// Asks for the places once where `a` has the bit 1, and watches them while
/// it has the bit 2.
pub(crate) const WATCH_PLACES: i32 = 14;
/// Closes the connection, which ends the mark and keeps its text.
pub(crate) const CLOSE_CONNECTION: i32 = 15;

/// The `a` units of text before the selection.
pub(crate) const BEFORE: i32 = 1;
/// The `a` units of text behind the selection.
pub(crate) const AFTER: i32 = 2;
/// The selected text.
pub(crate) const SELECTED: i32 = 3;
/// The selected text with `a` units before it and `b` behind it.
pub(crate) const AROUND: i32 = 4;
/// Where the caret and the marked characters are on the view.
pub(crate) const PLACES: i32 = 5;

/// Fills the view. Integers: the color.
pub(crate) const CLEAR: i32 = 1;
/// Fills a rectangle. Integers: the color. Floats: four edges.
pub(crate) const RECT: i32 = 2;
/// Fills a rectangle with equal corners. Integers: the color. Floats: four
/// edges and one radius.
pub(crate) const ROUND: i32 = 3;
/// Fills a rectangle whose corners differ. Integers: the color. Floats: four
/// edges and four radii.
pub(crate) const CORNERS: i32 = 4;
/// Fills what lies between two rounded rectangles. Integers: the color.
/// Floats: the outer four edges and four radii, the inner four edges, then
/// four horizontal and four vertical inner radii.
pub(crate) const RING: i32 = 5;
/// Clips to whole pixels until the matching [`RESTORE`]. Floats: four edges.
pub(crate) const CLIP: i32 = 6;
/// Clips to edges inside pixels, which show in part. Integers: one to draw
/// what follows into a layer that is clipped once, which another [`RESTORE`]
/// ends, zero to clip every shape, or two to clip to the nearest whole pixels
/// instead. Floats: four edges.
pub(crate) const CLIP_PART: i32 = 7;
/// Clips to a rounded rectangle. Integers: that of [`CLIP_PART`]. Floats: four
/// edges and four radii.
pub(crate) const CLIP_CORNERS: i32 = 8;
/// Draws what follows as one layer until the matching [`RESTORE`]. Integers:
/// its alpha from 1 to 254. Floats: the four edges of its bounds.
pub(crate) const GROUP: i32 = 9;
/// Ends the innermost clip, group or matrix.
pub(crate) const RESTORE: i32 = 10;
/// Fills like [`RING`], where only a part of the inner rounded rectangle is
/// open. Floats: those of a [`RING`], then the four edges of that part.
pub(crate) const RING_CUT: i32 = 11;
/// Draws glyphs from a bitmap pixel by pixel. Integers: the number of the
/// bitmap, the color, which tints coverage and fades colors by its alpha, and
/// how many glyphs. Floats: for each glyph the points of its upper left, upper
/// right, lower left and lower right corner on the view, and then for each
/// glyph the same corners in the bitmap.
pub(crate) const GLYPHS: i32 = 12;

/// Draws parts of a bitmap stretched and smooth, with the numbers of
/// [`GLYPHS`].
pub(crate) const STRETCH: i32 = 13;
/// Draws a whole bitmap over a rounded rectangle, smooth. Integers: the number
/// of the bitmap, the color, which tints coverage, and the number of the shader
/// that Java keeps for this bitmap in this size. Floats: four edges and four
/// radii.
pub(crate) const IMAGE: i32 = 14;
/// Fills a path. Integers: its number, the color, and the number of the
/// gradient that it has instead, or -1. Floats: the place of its
/// origin from the left and from the top, and the number of physical pixels
/// for each of its units.
pub(crate) const FILL_PATH: i32 = 15;
/// Strokes a path. Integers: the three of [`FILL_PATH`], its ends, which are
/// zero for flat, one for round and two for square, and its joins, which are
/// zero for a miter, one for round and two for a bevel. Floats: the three of
/// [`FILL_PATH`], the width and the limit of a miter, both in units of the
/// path.
pub(crate) const STROKE_PATH: i32 = 16;

/// Draws a hosted view at the place that [`PLACE`] gave it, or nothing when that
/// says that the picture does not draw it. Integers: its number.
pub(crate) const HOSTED: i32 = 17;

/// Draws a part that Java keeps. Integers: its number, and where its own pixels
/// start from the left and from the top.
pub(crate) const PIECE: i32 = 18;
/// Stands before the commands of a part that Java keeps from this picture on,
/// and draws nothing. Integers: how many integers and how many floats they take.
pub(crate) const KEPT: i32 = 19;

/// Fills a path inside a group, with the integers and floats of [`FILL_PATH`],
/// but only where the group holds something, whose colors it replaces.
pub(crate) const MASK_PATH: i32 = 20;

/// Draws what follows through a matrix until the matching [`RESTORE`]. Floats:
/// the nine numbers of the matrix, row by row.
pub(crate) const TURN: i32 = 21;

/// Filters what the commands after it draw, on pixels of their own. Integers:
/// how many integers and how many floats those commands take. Floats: where
/// their pixels start from the left and from the top, their width and height,
/// the standard deviation of the blur in pixels, and for each of red, green and
/// blue how much it gets of red, green, blue and white. It has no [`RESTORE`].
/// Below Android 12 only the colors change.
pub(crate) const FILTER: i32 = 22;
/// Draws what all the commands before it drew once more, filtered, inside of the
/// open clips, from Android 12 on. Floats: the edges of the part to filter in
/// the pixels of the view, the thirteen numbers of the filter as for [`FILTER`],
/// and the matrix that leads from the pixels of the view to the current ones.
pub(crate) const BACKDROP: i32 = 23;

/// The most glyphs of one [`GLYPHS`]. Java counts their corners in a short.
pub(crate) const GLYPHS_MOST: usize = 4096;

/// Makes a bitmap and copies its pixels. Integers: its number, its width, its
/// height, and one for colors or zero for coverage.
pub(crate) const BITMAP: i32 = 1;
/// Copies the pixels of a bitmap again, which got more of them. Integers: its
/// number.
pub(crate) const REFILL: i32 = 2;
/// Lets a bitmap go. Integers: its number.
pub(crate) const FREE: i32 = 3;
/// Makes a path. Integers: its number, where its floats start, one to fill it
/// by the even-odd rule or zero for the winding one, and how many lengths its
/// dashes have. Its segments follow, each a constant from [`MOVE`] on, up to
/// [`END`]. Floats: with dashes, where they start and then their lengths, and
/// for every segment its points.
pub(crate) const PATH: i32 = 4;
/// Lets a path or a gradient go. Integers: its number.
pub(crate) const PATH_FREE: i32 = 5;
/// Says where a hosted view is, once for each that the layout has. A view
/// that a picture leaves out leaves the window. Integers: its number, its four
/// edges in whole pixels, one while the picture draws it, [`COVERED`] while it
/// does so where no reader reaches it or else zero, the width at which Java
/// asks the view for its height and tells `viewHeight`, or zero, and one for a
/// view that is laid out from right to left or else zero.
pub(crate) const PLACE: i32 = 6;
/// In a [`PLACE`]: the picture draws the view, but a dialog keeps the keyboard
/// and a screen reader from it, or only a row of its pixels is left.
pub(crate) const COVERED: i32 = 2;
/// Makes a gradient. Integers: its number, which no path has at the time, where
/// its floats start, one for a linear shape, two for a radial and three for a
/// conic one, what lies beyond its ends, which is zero for the last color, one
/// for the colors again and two for the colors backwards, how many colors it
/// has, and these. Floats: the four of its shape and the offset of each color.
/// The shape is a start and an end, a center and a radius, or a center and an
/// angle in degrees.
pub(crate) const GRADIENT: i32 = 9;

/// Keeps a part, whose lengths count from the top left corner of its own pixels.
/// Integers: its number, where its commands start among all integers and how many
/// they are, the same for its floats, its width and its height.
pub(crate) const KEEP: i32 = 7;
/// Lets a part go. Integers: its number.
pub(crate) const DROP: i32 = 8;

/// Ends the segments of a path.
pub(crate) const END: i32 = 0;
/// Moves to a point.
pub(crate) const MOVE: i32 = 1;
/// Draws a line to a point.
pub(crate) const LINE: i32 = 2;
/// Draws a curve with one control point to a second point.
pub(crate) const QUAD: i32 = 3;
/// Draws a curve with two control points to a third point.
pub(crate) const CUBIC: i32 = 4;
/// Closes the outline.
pub(crate) const CLOSE: i32 = 5;

/// How many integers `who` holds for a pointer.
pub(crate) const WHO: usize = 2;
/// The tool of a finger that swipes or pinches on a touchpad.
pub(crate) const TOUCHPAD: i32 = -1;
/// How many floats `axes` holds for a pointer of a sample.
pub(crate) const AXES: usize = 5;

/// A finger or the tip of a pen came down, or the first button of a mouse.
pub(crate) const DOWN: i32 = 1;
/// A finger or the tip of a pen was lifted, or the last button of a mouse.
pub(crate) const UP: i32 = 2;
/// Pointers that are down moved, or another button changed.
pub(crate) const MOVED: i32 = 3;
/// The system took one pointer away, or all of them.
pub(crate) const CANCEL: i32 = 4;
/// A mouse or a pen moved over the view.
pub(crate) const HOVER: i32 = 5;
/// A mouse or a pen no longer hovers, because it left or because it pressed.
pub(crate) const LEAVE: i32 = 6;
/// Another view handed a finger over. The first sample is where and when it
/// went down, and the others are its moves since.
pub(crate) const HANDED: i32 = 7;
/// The wheel of a mouse turned.
pub(crate) const WHEEL: i32 = 8;

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
