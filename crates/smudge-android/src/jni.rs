//! The native methods, and every use of unsafe code in this crate.
//!
//! The [`wire`] module describes the methods. Android's UI thread runs all of
//! them but `publish`, which is also the thread that loads the library.

use std::cell::RefCell;
use std::ffi::{CString, c_char, c_int, c_void};
use std::fmt::Display;
use std::os::fd::IntoRawFd;
use std::path::PathBuf;
use std::ptr;
use std::time::SystemTime;

use jni_sys::{
    JNI_ERR, JNI_OK, JNI_VERSION_1_6, JNIEnv, JNINativeMethod, JavaVM, jboolean, jbyteArray,
    jclass, jfloat, jfloatArray, jint, jintArray, jlong, jlongArray, jobject, jstring,
};

use smudge_core::geometry::Color;
use smudge_core::style::Edges;

use crate::bridge::{self, Reply};
use crate::host::appearance::Appearance;
use crate::host::keyboard::{Call, characters};
use crate::host::{self, Host, saved};
use crate::motion::{Motion, newest};
use crate::{prints, run, wire};

#[cfg(feature = "a11y")]
mod reader;

/// Android's priority of a line in the log that is good to know.
const INFO: c_int = 4;

/// Android's priority of a warning in the log.
const WARN: c_int = 5;

/// Android's priority of an error in the log.
const ERROR: c_int = 6;

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

/// What the arrays of the last motion held, in memory that the next one uses
/// again.
type Arrays = (Vec<jint>, Vec<jlong>, Vec<jfloat>);

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static ARRAYS: RefCell<Arrays> = const { RefCell::new((Vec::new(), Vec::new(), Vec::new())) };
}

/// Exports what Android calls when it loads the app's library, so the
/// activity can run `main`.
///
/// Write `smudge::android_main!(main);` once in the `src/lib.rs` of an app. It
/// takes a function without arguments that returns a [`Result`], whose error
/// it writes to Android's log. The function starts the app through one of the
/// `run` functions, which hand it over and return at once.
#[macro_export]
macro_rules! android_main {
    ($main:path) => {
        const _: () = {
            #[unsafe(no_mangle)]
            extern "system" fn JNI_OnLoad(
                vm: *mut ::core::ffi::c_void,
                _: *mut ::core::ffi::c_void,
            ) -> i32 {
                // SAFETY: Android passes the virtual machine of the process,
                // on the thread that loads the library.
                unsafe { $crate::load(vm, || $main()) }
            }
        };
    };
}

/// Registers the native methods and remembers `main` for the first view.
/// Returns the version of the interface it needs, or that it failed.
///
/// # Safety
///
/// `vm` is the machine that `JNI_OnLoad` got, and this runs inside it.
pub unsafe fn load<E: Display>(
    vm: *mut c_void,
    main: impl Fn() -> Result<(), E> + 'static,
) -> jint {
    std::panic::set_hook(Box::new(|panic| {
        let place = panic.location().map(ToString::to_string);
        let place = place.unwrap_or_default();
        let all = cfg!(debug_assertions);
        log(&host::describe_panic(&place, panic.payload(), all));
    }));
    let printed = prints::follow(|line| log_as(INFO, line), |line| log_as(WARN, line));
    if let Err(error) = printed {
        log(&format!("the log lacks what the app prints: {error}"));
    }
    let host = Host::new(
        move || {
            if let Err(error) = main() {
                log(&format!("main failed: {error}"));
            }
        },
        log,
    );
    match host {
        Ok(host) => HOST.set(Some(host)),
        Err(error) => {
            log(&format!("the app could not get a pair of sockets: {error}"));
            return JNI_ERR;
        }
    }
    let functions: [*mut c_void; wire::METHODS.len()] = [
        wakes as *mut c_void,
        create as *mut c_void,
        restore as *mut c_void,
        save as *mut c_void,
        forget as *mut c_void,
        started as *mut c_void,
        resized as *mut c_void,
        paused as *mut c_void,
        insets as *mut c_void,
        font_scale as *mut c_void,
        appearance as *mut c_void,
        locale as *mut c_void,
        back_moves as *mut c_void,
        back_stops as *mut c_void,
        back as *mut c_void,
        frame as *mut c_void,
        motion as *mut c_void,
        long_press as *mut c_void,
        focus as *mut c_void,
        key as *mut c_void,
        connect as *mut c_void,
        edit as *mut c_void,
        read as *mut c_void,
        woke as *mut c_void,
        stopped as *mut c_void,
        destroyed as *mut c_void,
        trim as *mut c_void,
        clipboard as *mut c_void,
        clip as *mut c_void,
        service as *mut c_void,
        service_text as *mut c_void,
        opened as *mut c_void,
        next_wish as *mut c_void,
        replied as *mut c_void,
        event as *mut c_void,
        publish as *mut c_void,
        view_at as *mut c_void,
        view_height as *mut c_void,
        holds as *mut c_void,
        ints as *mut c_void,
        floats as *mut c_void,
        bitmap as *mut c_void,
        system_fonts as *mut c_void,
        refresh_rate as *mut c_void,
        reads as *mut c_void,
    ];
    let table = wire::METHODS.into_iter().zip(functions);
    #[cfg(feature = "a11y")]
    let table = table.chain(wire::READER.into_iter().zip(reader::functions()));
    let methods: Vec<_> = table
        .map(|((name, signature), function)| JNINativeMethod {
            name: name.as_ptr().cast_mut(),
            signature: signature.as_ptr().cast_mut(),
            fnPtr: function,
        })
        .collect();
    let vm: *mut JavaVM = vm.cast();
    let mut env: *mut c_void = ptr::null_mut();
    // SAFETY: the caller passes the live machine, and `env` is valid for the
    // pointer the call writes.
    let found = unsafe { ((**vm).v1_2.GetEnv)(vm, &raw mut env, JNI_VERSION_1_6) };
    if found != JNI_OK {
        return found;
    }
    let env: *mut JNIEnv = env.cast();
    // SAFETY: `env` belongs to this thread, and the name ends with a zero.
    let class = unsafe { ((**env).v1_1.FindClass)(env, c"dev/smudge/Native".as_ptr()) };
    if class.is_null() {
        return JNI_ERR;
    }
    // SAFETY: the class is live, the texts live for the whole process, and
    // each function has the parameters and the result that its signature in
    // its table names.
    let registered = unsafe {
        ((**env).v1_1.RegisterNatives)(env, class, methods.as_ptr(), methods.len() as jint)
    };
    if registered == JNI_OK {
        JNI_VERSION_1_6
    } else {
        registered
    }
}

/// Writes `text` to Android's log as an error of the tag `smudge`.
fn log(text: &str) {
    log_as(ERROR, text);
}

/// Writes `text` to Android's log with `priority` and the tag `smudge`.
fn log_as(priority: c_int, text: &str) {
    let text = CString::new(text.replace('\0', " ")).unwrap_or_default();
    // SAFETY: both texts end with a zero and live until the call returns.
    unsafe { __android_log_write(priority, c"smudge".as_ptr(), text.as_ptr()) };
}

/// Runs `call` with the host of this thread.
///
/// # Panics
///
/// Panics on a thread that did not load the library, and inside another call.
fn with<R>(call: impl FnOnce(&mut Host) -> R) -> R {
    HOST.with_borrow_mut(|host| {
        call(
            host.as_mut()
                .expect("the UI thread loads the library before it calls it"),
        )
    })
}

extern "system" fn wakes(_: *mut JNIEnv, _: jclass, now: jlong) -> jint {
    match with(|host| host.wakes(now)) {
        Ok(descriptor) => descriptor.into_raw_fd(),
        Err(error) => {
            log(&format!("no other thread can wake the app: {error}"));
            -1
        }
    }
}

extern "system" fn create(
    _: *mut JNIEnv,
    _: jclass,
    view: jint,
    width: jint,
    height: jint,
    density: jfloat,
) -> jint {
    with(|host| host.create(view, width, height, density))
}

/// Returns the path that a Java string names.
///
/// # Safety
///
/// `env` belongs to this thread, and `path` is a live string.
unsafe fn path(env: *mut JNIEnv, path: jstring) -> PathBuf {
    // SAFETY: the caller keeps the promise above.
    PathBuf::from(String::from_utf16_lossy(&unsafe { units(env, path) }))
}

extern "system" fn restore(
    env: *mut JNIEnv,
    _: jclass,
    files: jstring,
    folder: jstring,
    task: jstring,
    record: jbyteArray,
    tasks: jintArray,
) -> jboolean {
    // SAFETY: Java passes the environment of this thread and three live strings.
    let (files, folder, task) = unsafe { (path(env, files), path(env, folder), units(env, task)) };
    run::keep_files_dir(files);
    let task = String::from_utf16_lossy(&task);
    // SAFETY: as above, with a live array or null.
    let record = (!record.is_null()).then(|| unsafe { bytes(env, record) });
    // SAFETY: as above, with a live array. The vector has room for the length
    // that the machine copies.
    let tasks = unsafe {
        let calls = &(**env).v1_1;
        let length = (calls.GetArrayLength)(env, tasks);
        let mut read = vec![0; length as usize];
        (calls.GetIntArrayRegion)(env, tasks, 0, length, read.as_mut_ptr());
        read
    };
    with(|host| host.restore(&folder, &task, record, &tasks, SystemTime::now()))
}

extern "system" fn save(env: *mut JNIEnv, _: jclass, view: jint, file: jstring) -> jbyteArray {
    // SAFETY: Java passes the environment of this thread and a live string.
    let file = unsafe { path(env, file) };
    let Some(record) = with(|host| host.save(view, &file)) else {
        return ptr::null_mut();
    };
    let len = record.len() as jint;
    // SAFETY: the environment is that of this thread, and the array has room for
    // the whole record. Without memory for it there is none, and Java gets the
    // exception that says so.
    unsafe {
        let array = ((**env).v1_1.NewByteArray)(env, len);
        if !array.is_null() {
            ((**env).v1_1.SetByteArrayRegion)(env, array, 0, len, record.as_ptr().cast());
        }
        array
    }
}

extern "system" fn forget(env: *mut JNIEnv, _: jclass, file: jstring) {
    // SAFETY: Java passes the environment of this thread and a live string.
    saved::forget(&unsafe { path(env, file) });
}

extern "system" fn started(_: *mut JNIEnv, _: jclass, view: jint) -> jint {
    with(|host| host.started(view))
}

extern "system" fn resized(
    _: *mut JNIEnv,
    _: jclass,
    view: jint,
    width: jint,
    height: jint,
    density: jfloat,
) -> jint {
    with(|host| host.resized(view, width, height, density))
}

extern "system" fn paused(_: *mut JNIEnv, _: jclass, view: jint, paused: jboolean) -> jint {
    with(|host| host.paused(view, paused))
}

extern "system" fn insets(
    _: *mut JNIEnv,
    _: jclass,
    view: jint,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
    keyboard: jint,
    ahead: jboolean,
) -> jint {
    let bars = Edges {
        top,
        right,
        bottom,
        left,
    };
    with(|host| host.insets(view, bars, keyboard, ahead))
}

extern "system" fn font_scale(
    _: *mut JNIEnv,
    _: jclass,
    of_8: jfloat,
    of_10: jfloat,
    of_12: jfloat,
    of_14: jfloat,
    of_16: jfloat,
    of_18: jfloat,
    of_20: jfloat,
    of_24: jfloat,
    of_30: jfloat,
    of_48: jfloat,
    of_64: jfloat,
    of_96: jfloat,
) -> jint {
    let sizes = [
        of_8, of_10, of_12, of_14, of_16, of_18, of_20, of_24, of_30, of_48, of_64, of_96,
    ];
    with(|host| host.font_scale(sizes))
}

extern "system" fn appearance(
    _: *mut JNIEnv,
    _: jclass,
    dark: jboolean,
    contrast: jboolean,
    reduced_motion: jboolean,
    solid: jboolean,
    accent: jint,
) -> jint {
    let [_, r, g, b] = accent.to_be_bytes();
    let appearance = Appearance {
        dark,
        contrast,
        reduced_motion,
        solid,
        accent: (accent != 0).then_some(Color::rgb(r, g, b)),
    };
    with(|host| host.appearance(appearance))
}

extern "system" fn locale(
    env: *mut JNIEnv,
    _: jclass,
    languages: jstring,
    formats: jstring,
    hours_24: jboolean,
    listed: jstring,
) -> jint {
    // SAFETY: Java passes the environment of this thread, two live strings and
    // one that is live or null.
    let [languages, formats, listed] = unsafe {
        [
            Some(units(env, languages)),
            Some(units(env, formats)),
            (!listed.is_null()).then(|| units(env, listed)),
        ]
    }
    .map(|text| text.map(|text| String::from_utf16_lossy(&text)));
    let [languages, formats] = [languages, formats].map(Option::unwrap_or_default);
    with(|host| host.locale(&languages, &formats, hours_24, listed))
}

extern "system" fn back_moves(
    _: *mut JNIEnv,
    _: jclass,
    view: jint,
    progress: jfloat,
    edge: jint,
) -> jint {
    with(|host| host.back_moves(view, progress, edge))
}

extern "system" fn back_stops(_: *mut JNIEnv, _: jclass, view: jint) -> jint {
    with(|host| host.back_stops(view))
}

extern "system" fn back(_: *mut JNIEnv, _: jclass, view: jint) -> jint {
    with(|host| host.back(view))
}

extern "system" fn frame(_: *mut JNIEnv, _: jclass, view: jint, time: jlong) -> jint {
    with(|host| host.frame(view, time))
}

extern "system" fn motion(
    env: *mut JNIEnv,
    _: jclass,
    view: jint,
    action: jint,
    which: jint,
    buttons: jint,
    pointers: jint,
    samples: jint,
    who: jintArray,
    times: jlongArray,
    axes: jfloatArray,
) -> jint {
    let (first, samples) = newest(samples);
    let pointers = pointers.clamp(0, 256);
    let lengths = [
        pointers * wire::WHO as jint,
        samples,
        samples * pointers * wire::AXES as jint,
    ];
    ARRAYS.with_borrow_mut(|(ints, longs, floats)| {
        ints.resize(lengths[0] as usize, 0);
        longs.resize(lengths[1] as usize, 0);
        floats.resize(lengths[2] as usize, 0.0);
        // SAFETY: Java passes the environment of this thread and three live
        // arrays of these types. Each vector has room for the length that the
        // machine copies, and an array that is shorter raises an exception
        // and copies nothing.
        unsafe {
            let calls = &(**env).v1_1;
            (calls.GetIntArrayRegion)(env, who, 0, lengths[0], ints.as_mut_ptr());
            (calls.GetLongArrayRegion)(env, times, first, lengths[1], longs.as_mut_ptr());
            (calls.GetFloatArrayRegion)(
                env,
                axes,
                first * pointers * wire::AXES as jint,
                lengths[2],
                floats.as_mut_ptr(),
            );
        }
        let motion = Motion {
            action,
            which,
            buttons,
            who: ints,
            times: longs,
            axes: floats,
        };
        with(|host| host.motion(view, motion))
    })
}

extern "system" fn long_press(_: *mut JNIEnv, _: jclass, millis: jint) -> jint {
    with(|host| host.long_press(millis))
}

extern "system" fn refresh_rate(_: *mut JNIEnv, _: jclass, rate: jfloat) -> jint {
    with(|host| host.refresh_rate(rate))
}

extern "system" fn focus(_: *mut JNIEnv, _: jclass, view: jint, focused: jboolean) -> jint {
    with(|host| host.focus(view, focused))
}

extern "system" fn key(
    _: *mut JNIEnv,
    _: jclass,
    view: jint,
    connection: jint,
    action: jint,
    code: jint,
    state: jint,
    character: jint,
) -> jint {
    with(|host| host.key(view, connection, action, code, state, character))
}

extern "system" fn connect(_: *mut JNIEnv, _: jclass, view: jint) -> jint {
    with(|host| host.connect(view))
}

extern "system" fn edit(
    env: *mut JNIEnv,
    _: jclass,
    connection: jint,
    what: jint,
    a: jint,
    b: jint,
    caret: jint,
    text: jstring,
) -> jint {
    let units = if text.is_null() {
        Vec::new()
    } else {
        // SAFETY: Java passes the environment of this thread and a live string.
        unsafe { units(env, text) }
    };
    let call = Call {
        connection,
        what,
        a,
        b,
        caret,
        text: characters(&units),
    };
    with(|host| host.edit(call))
}

extern "system" fn read(
    env: *mut JNIEnv,
    _: jclass,
    connection: jint,
    what: jint,
    a: jint,
    b: jint,
) -> jobject {
    let answer = with(|host| {
        let answer = host.read(connection, what, a, b)?;
        Some((answer.as_ptr(), answer.len()))
    });
    let Some((data, len)) = answer else {
        return ptr::null_mut();
    };
    // SAFETY: Java passes the environment of this thread. The bytes are
    // initialized and stay until the next call, before which Java has copied
    // them and dropped the buffer, and it never writes to them.
    unsafe { buffer(env, data.cast_mut().cast(), len) }
}

extern "system" fn woke(_: *mut JNIEnv, _: jclass) -> jint {
    with(Host::woke)
}

extern "system" fn stopped(_: *mut JNIEnv, _: jclass, view: jint) -> jint {
    with(|host| host.stopped(view))
}

extern "system" fn destroyed(_: *mut JNIEnv, _: jclass, view: jint, finishing: jboolean) -> jint {
    with(|host| host.destroyed(view, finishing))
}

extern "system" fn trim(_: *mut JNIEnv, _: jclass) -> jint {
    with(Host::trim)
}

extern "system" fn clipboard(
    env: *mut JNIEnv,
    _: jclass,
    view: jint,
    connection: jint,
    action: jint,
    pasted: jstring,
) -> jint {
    // SAFETY: Java passes the environment of this thread and a live text or
    // null.
    let text =
        (!pasted.is_null()).then(|| String::from_utf16_lossy(&unsafe { units(env, pasted) }));
    with(|host| host.clipboard(view, connection, action, text))
}

extern "system" fn clip(_: *mut JNIEnv, _: jclass, text: jboolean) {
    with(|host| host.clip(text));
}

extern "system" fn service(_: *mut JNIEnv, _: jclass) -> jint {
    with(|host| host.service())
}

extern "system" fn service_text(env: *mut JNIEnv, _: jclass) -> jobject {
    let (data, len) = with(|host| host.service_text());
    // SAFETY: Java passes the environment of this thread. The text is
    // initialized and stays until the next `service`, and Java copies it
    // before that and never writes to it.
    unsafe { buffer(env, data.cast_mut().cast(), len) }
}

extern "system" fn opened(_: *mut JNIEnv, _: jclass, opened: jboolean) -> jint {
    with(|host| host.opened(opened))
}

extern "system" fn next_wish(env: *mut JNIEnv, _: jclass) -> jobject {
    let (data, len) = with(|host| host.bridge());
    // SAFETY: Java passes the environment of this thread. The record is
    // initialized and stays until the next call of this method, and Java copies
    // what it needs before that and never writes to it.
    unsafe { buffer(env, data.cast_mut().cast(), len) }
}

extern "system" fn replied(
    env: *mut JNIEnv,
    _: jclass,
    call: jint,
    message: jbyteArray,
    failure: jstring,
) -> jint {
    let reply = if !message.is_null() {
        // SAFETY: Java passes the environment of this thread, and the array is
        // live.
        Reply::Ok(unsafe { bytes(env, message) })
    } else if !failure.is_null() {
        // SAFETY: as above, with a live text.
        Reply::Failed(String::from_utf16_lossy(&unsafe { units(env, failure) }))
    } else {
        Reply::Cancelled
    };
    with(|host| host.replied(call, reply))
}

extern "system" fn event(env: *mut JNIEnv, _: jclass, handler: jint, message: jbyteArray) -> jint {
    // SAFETY: Java passes the environment of this thread and a live array.
    let message = unsafe { bytes(env, message) };
    with(|host| host.event(handler, &message))
}

/// Runs on any thread, so it stays away from the host.
extern "system" fn publish(
    env: *mut JNIEnv,
    _: jclass,
    handler: jint,
    topic: jstring,
    message: jbyteArray,
) {
    // SAFETY: Java passes the environment of the thread that calls, and a live
    // text, because `SmudgeSender` takes no null.
    let topic = String::from_utf16_lossy(&unsafe { units(env, topic) });
    bridge::publish(handler, &topic, || {
        // SAFETY: as above, with a live array or null.
        (!message.is_null()).then(|| unsafe { bytes(env, message) })
    });
}

extern "system" fn view_height(
    _: *mut JNIEnv,
    _: jclass,
    number: jint,
    width: jint,
    pixels: jint,
) -> jint {
    with(|host| host.view_height(number, width, pixels))
}

extern "system" fn holds(_: *mut JNIEnv, _: jclass, view: jint, number: jint) -> jint {
    with(|host| host.holds(view, number))
}

extern "system" fn view_at(
    _: *mut JNIEnv,
    _: jclass,
    view: jint,
    x: jfloat,
    y: jfloat,
    finger: jboolean,
) -> jint {
    with(|host| host.view_at(view, x, y, finger))
}

extern "system" fn ints(env: *mut JNIEnv, _: jclass) -> jobject {
    let (data, len) = with(|host| host.ints());
    // SAFETY: Java passes the environment of this thread. The memory is
    // initialized, and it stays until a call returns another number, after
    // which Java drops the buffer unread. Java never writes to it, and Rust
    // writes to it only through cells, which keeps the pointer valid.
    unsafe { buffer(env, data.cast_mut().cast(), len * size_of::<i32>()) }
}

extern "system" fn floats(env: *mut JNIEnv, _: jclass) -> jobject {
    let (data, len) = with(|host| host.floats());
    // SAFETY: as for `ints`.
    unsafe { buffer(env, data.cast_mut().cast(), len * size_of::<f32>()) }
}

extern "system" fn bitmap(env: *mut JNIEnv, _: jclass, number: jint) -> jobject {
    let (data, len) = with(|host| host.bitmap(number));
    // SAFETY: Java passes the environment of this thread. The pixels are
    // initialized and stay until the next call, before which Java has copied
    // them and dropped the buffer, and it never writes to them.
    unsafe { buffer(env, data.cast_mut().cast(), len) }
}

/// Returns the UTF-16 units of a Java string.
///
/// # Safety
///
/// `env` belongs to this thread, and `text` is a live string.
unsafe fn units(env: *mut JNIEnv, text: jstring) -> Vec<u16> {
    // SAFETY: the caller keeps the promise above.
    let len = unsafe { ((**env).v1_1.GetStringLength)(env, text) };
    let mut units = vec![0; usize::try_from(len).unwrap_or(0)];
    // SAFETY: as above, and the vector has room for the whole string.
    unsafe { ((**env).v1_2.GetStringRegion)(env, text, 0, len, units.as_mut_ptr()) };
    units
}

/// Returns a copy of a Java array.
///
/// # Safety
///
/// `env` belongs to this thread, and `array` is a live array of bytes.
unsafe fn bytes(env: *mut JNIEnv, array: jbyteArray) -> Vec<u8> {
    // SAFETY: the caller keeps the promise above.
    let len = unsafe { ((**env).v1_1.GetArrayLength)(env, array) };
    let mut bytes = vec![0_u8; usize::try_from(len).unwrap_or(0)];
    // SAFETY: as above, and the vector has room for the whole array.
    unsafe { ((**env).v1_1.GetByteArrayRegion)(env, array, 0, len, bytes.as_mut_ptr().cast()) };
    bytes
}

extern "system" fn system_fonts(_: *mut JNIEnv, _: jclass) -> jboolean {
    smudge_text::SYSTEM_FONTS
}

extern "system" fn reads(_: *mut JNIEnv, _: jclass) -> jboolean {
    cfg!(feature = "a11y")
}

/// Returns a direct buffer over `len` bytes at `data`.
///
/// # Safety
///
/// `env` belongs to this thread, and the bytes are initialized and stay for
/// as long as Java reads the buffer.
unsafe fn buffer(env: *mut JNIEnv, data: *mut c_void, len: usize) -> jobject {
    // SAFETY: the caller keeps the promise above.
    unsafe { ((**env).v1_4.NewDirectByteBuffer)(env, data, len as jlong) }
}
