//! The native methods for a screen reader.
//!
//! They answer while no other call runs. The app can call Java from a handler,
//! and what Android asks meanwhile gets no answer.

#![forbid(unsafe_code)]

use std::ffi::c_void;

use accesskit_android::PlatformAction;
use accesskit_android::jni::errors::{LogErrorAndDefault, Result};
use accesskit_android::jni::objects::{JClass, JObject, JString};
use accesskit_android::jni::sys::{jfloat, jint};
use accesskit_android::jni::{Env, EnvUnowned};

use super::{HOST, log};
use crate::host::{Host, lend};
use crate::wire;

/// The functions of [`wire::READER`], in its order.
pub(super) fn functions() -> [*mut c_void; wire::READER.len()] {
    [
        node as *mut c_void,
        focused as *mut c_void,
        act as *mut c_void,
        hover as *mut c_void,
        hosted as *mut c_void,
        slot as *mut c_void,
        visits as *mut c_void,
        leaves as *mut c_void,
        tell as *mut c_void,
        unread as *mut c_void,
    ]
}

/// Runs `call`, and answers with the default when it fails. Neither its error
/// nor an exception reaches Java.
fn answer<'local, T: Default>(
    mut env: EnvUnowned<'local>,
    call: impl FnOnce(&mut Env<'local>) -> Result<T>,
) -> T {
    env.with_env(|env| -> Result<T> {
        let answer = call(env);
        if let Err(error) = &answer {
            env.exception_clear();
            log(&format!("a screen reader got no answer: {error}"));
        }
        Ok(answer.unwrap_or_default())
    })
    .resolve::<LogErrorAndDefault>()
}

/// Runs `call` with the host, unless another call runs.
fn with<R>(call: impl FnOnce(&mut Host) -> R) -> Option<R> {
    HOST.with(|host| lend(host, call))
}

extern "system" fn node<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    view: JObject<'local>,
    number: jint,
    id: jint,
) -> JObject<'local> {
    answer(env, |env| {
        with(|host| host.node(env, &view, number, id)).unwrap_or_else(|| Ok(JObject::null()))
    })
}

extern "system" fn focused<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    view: JObject<'local>,
    number: jint,
    kind: jint,
) -> JObject<'local> {
    answer(env, |env| {
        with(|host| host.focused(env, &view, number, kind)).unwrap_or_else(|| Ok(JObject::null()))
    })
}

extern "system" fn act<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    number: jint,
    id: jint,
    action: jint,
    arguments: JObject<'local>,
    text: JString<'local>,
) -> jint {
    answer(env, |env| {
        let text = (!text.is_null()).then(|| text.try_to_string(env));
        let text = text.transpose()?;
        let Some(read) = PlatformAction::from_java(env, action, &arguments)? else {
            return Ok(0);
        };
        Ok(with(|host| host.act(env, number, id, action, &read, text)).unwrap_or(0))
    })
}

extern "system" fn hover<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    number: jint,
    action: jint,
    x: jfloat,
    y: jfloat,
) -> jint {
    answer(env, |_| {
        Ok(with(|host| host.hover(number, action, x, y)).unwrap_or(0))
    })
}

extern "system" fn hosted<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    view: jint,
    id: jint,
) -> jint {
    answer(env, |env| {
        Ok(with(|host| host.hosted(env, view, id)).unwrap_or(0))
    })
}

extern "system" fn slot<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    view: jint,
    number: jint,
) -> jint {
    answer(env, |_| {
        Ok(with(|host| host.slot(view, number)).flatten().unwrap_or(-1))
    })
}

extern "system" fn visits<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    view: jint,
    number: jint,
) {
    answer(env, |_| {
        with(|host| host.visits(view, number));
        Ok(())
    })
}

extern "system" fn leaves<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    view: jint,
    number: jint,
) -> jint {
    answer(env, |_| {
        Ok(with(|host| host.leaves(view, number)).unwrap_or(0))
    })
}

extern "system" fn tell<'local>(
    env: EnvUnowned<'local>,
    _: JClass<'local>,
    view: JObject<'local>,
) -> jint {
    answer(env, |env| {
        let told = with(|host| host.told(env)).transpose()?;
        let (events, number) = told.unwrap_or_default();
        for events in events {
            events.raise(env, &view)?;
        }
        Ok(number)
    })
}

extern "system" fn unread<'local>(env: EnvUnowned<'local>, _: JClass<'local>) {
    answer(env, |_| {
        with(Host::unread);
        Ok(())
    })
}
