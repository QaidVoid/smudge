//! Data that tasks load into the view.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use super::{TaskHandle, sleep, spawn};
use crate::element::{Element, IntoElement, Slot, for_each};
use crate::reactive::{Owner, Read, RenderEffect, RwSignal, Set, Update, WeakOwner, With};

/// Loads data with `load` for what `source` returns, and again whenever that
/// changes.
///
/// `source` runs in a binding, so a write to a signal it reads starts a new
/// load with the next frame. The load that ran until then is cancelled, and
/// what it would have returned never shows. `load` and its future run in a
/// [task](spawn) of the scope that called `resource`, so the signals they read
/// start nothing, and the load ends with the scope.
///
/// Every value a load returned stays readable until the next one arrives. A
/// load that fails changes only [`Resource::error`] and
/// [`Resource::state`].
///
/// # Panics
///
/// Panics like [`spawn`] outside an application.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::task::{loading, resource, spawn_blocking};
/// use smudge_core::widget::panel;
///
/// let build = |path: RwSignal<String>| {
///     let text = resource(
///         move || path.get(),
///         |path| spawn_blocking(move || std::fs::read_to_string(path)),
///     );
///     let shown = text.clone();
///     loading(&text, panel, move || {
///         let length = shown.latest().map_or(0, |text| text.len());
///         panel().accessible_label(format!("{length} bytes"))
///     })
/// };
/// # let _ = build;
/// ```
pub fn resource<S, T, E, F>(
    source: impl Fn() -> S + 'static,
    load: impl Fn(S) -> F + 'static,
) -> Resource<T, E>
where
    S: 'static,
    T: 'static,
    E: 'static,
    F: Future<Output = Result<T, E>> + 'static,
{
    let resource = Resource {
        loaded: RwSignal::new(Loaded {
            state: ResourceState::Loading,
            latest: None,
            error: None,
        }),
        asked: RwSignal::new(()),
    };
    let load = Rc::new(load);
    let Resource { loaded, asked } = resource.clone();
    let mut running = None::<TaskHandle>;
    RenderEffect::new(move || {
        asked.with(|()| ());
        let source = source();
        drop(running.take());
        if loaded.read(|loaded| loaded.state != ResourceState::Loading) {
            loaded.update(|loaded| loaded.state = ResourceState::Refreshing);
        }
        let (load, loaded) = (Rc::clone(&load), loaded.clone());
        running = Some(spawn(async move {
            let result = load(source).await;
            loaded.update(|loaded| match result {
                Ok(value) => {
                    loaded.state = ResourceState::Ready;
                    loaded.latest = Some(value);
                    loaded.error = None;
                }
                Err(error) => {
                    loaded.state = ResourceState::Failed;
                    loaded.error = Some(error);
                }
            });
        }));
    });
    resource
}

/// What a [`resource`] is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResourceState {
    /// No load has ended yet.
    Loading,
    /// The last load returned a value.
    Ready,
    /// A load has ended before, and a new one runs.
    Refreshing,
    /// The last load failed.
    Failed,
}

/// Data that [`resource`] loads. Clones name the same data.
///
/// Reads in a binding rerun it when the data changes, like those of a signal.
pub struct Resource<T, E> {
    loaded: RwSignal<Loaded<T, E>>,
    /// Written to ask for another load.
    asked: RwSignal<()>,
}

struct Loaded<T, E> {
    state: ResourceState,
    latest: Option<T>,
    error: Option<E>,
}

impl<T: 'static, E: 'static> Clone for Resource<T, E> {
    fn clone(&self) -> Self {
        Resource {
            loaded: self.loaded.clone(),
            asked: self.asked.clone(),
        }
    }
}

impl<T: 'static, E: 'static> Resource<T, E> {
    /// Returns what the resource is doing.
    pub fn state(&self) -> ResourceState {
        self.loaded.with(|loaded| loaded.state)
    }

    /// Returns the value of the last load that did not fail, also while
    /// another one runs.
    pub fn latest(&self) -> Option<T>
    where
        T: Clone,
    {
        self.loaded.with(|loaded| loaded.latest.clone())
    }

    /// Returns why the last load failed, also while another one runs, or
    /// `None` when it did not.
    pub fn error(&self) -> Option<E>
    where
        E: Clone,
    {
        self.loaded.with(|loaded| loaded.error.clone())
    }

    /// Loads again for the same source, with the next frame. A load that runs
    /// is cancelled.
    pub fn refetch(&self) {
        self.asked.set(());
    }
}

/// Shows what `fallback` returns until the first load of `resource` ended, and
/// what `view` returns from then on.
///
/// `view` stays mounted during later loads, so what it shows, its scroll
/// position and its focus stay. It also shows when the first load failed, so it
/// reads [`Resource::error`] or [`Resource::state`] where that can happen.
#[cfg_attr(feature = "devtools", track_caller)]
pub fn loading<T, E, A, B>(
    resource: &Resource<T, E>,
    fallback: impl Fn() -> A + 'static,
    view: impl Fn() -> B + 'static,
) -> Element<Slot>
where
    T: 'static,
    E: 'static,
    A: IntoElement,
    B: IntoElement,
{
    let resource = resource.clone();
    for_each(
        move || vec![resource.state() != ResourceState::Loading],
        |ended| *ended,
        move |ended| {
            if ended {
                view().into_any()
            } else {
                fallback().into_any()
            }
        },
    )
}

/// Runs `request` for the newest input alone, once `debounce` has passed on
/// the app's clock without a newer one.
///
/// Use it for a search that follows what the user types. The requests are
/// [tasks](spawn) of the scope that called `latest` and end with it.
///
/// # Examples
///
/// ```
/// use std::time::Duration;
///
/// use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
/// use smudge_core::task::latest;
/// use smudge_core::widget::panel;
///
/// let build = |query: RwSignal<String>| {
///     let found = latest(Duration::from_millis(250), |query: String| async move {
///         query.len()
///     });
///     let search = found.clone();
///     RenderEffect::new(move || search.run(query.get()));
///     panel().accessible_label(move || format!("{:?} results", found.value()))
/// };
/// # let _ = build;
/// ```
pub fn latest<I, T, F>(debounce: Duration, request: impl Fn(I) -> F + 'static) -> Latest<I, T>
where
    I: 'static,
    T: 'static,
    F: Future<Output = T> + 'static,
{
    Latest(Rc::new(Requests {
        debounce,
        request: Box::new(move |input| Box::pin(request(input))),
        value: RwSignal::new(None),
        running: RefCell::new(None),
        owner: Owner::current().map(|owner| owner.downgrade()),
    }))
}

/// Requests of which only the newest counts, created with [`latest`]. Clones
/// share them.
pub struct Latest<I, T>(Rc<Requests<I, T>>);

type Request<I, T> = Box<dyn Fn(I) -> Pin<Box<dyn Future<Output = T>>>>;

struct Requests<I, T> {
    debounce: Duration,
    request: Request<I, T>,
    value: RwSignal<Option<T>>,
    running: RefCell<Option<TaskHandle>>,
    owner: Option<WeakOwner>,
}

impl<I, T> Clone for Latest<I, T> {
    fn clone(&self) -> Self {
        Latest(Rc::clone(&self.0))
    }
}

impl<I: 'static, T: 'static> Latest<I, T> {
    /// Cancels the request that waits or runs, and makes one for `input` once
    /// the time has passed. Does nothing when the scope of the requests is
    /// gone.
    pub fn run(&self, input: I) {
        let Some(owner) = &self.0.owner else {
            return;
        };
        let requests = Rc::downgrade(&self.0);
        let value = self.0.value.clone();
        let debounce = self.0.debounce;
        let task = owner.with(|| {
            spawn(async move {
                sleep(debounce).await;
                let Some(request) = requests.upgrade().map(|all| (all.request)(input)) else {
                    return;
                };
                value.set(Some(request.await));
            })
        });
        let before = self.0.running.replace(task);
        drop(before);
    }

    /// Returns the result of the newest request that ended.
    pub fn value(&self) -> Option<T>
    where
        T: Clone,
    {
        self.0.value.with(Option::clone)
    }
}
