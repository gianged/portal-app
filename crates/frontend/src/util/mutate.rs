//! Shared write-side plumbing, the mirror of [`super::load`].
//!
//! Every mutation on a page runs the same discipline: refuse to fire while one
//! is already in flight, flag busy so the button disables, await, route a
//! failure to the toast host, and clear busy on both paths. [`mutate`] is that
//! discipline in one call; [`Invalidate`] is the tick a successful mutation
//! bumps to make the page reload.

use leptos::{prelude::*, task};

use crate::api::error::FrontendError;
use crate::state::toast::ToastState;

/// Reload tick shared between a page and the rows inside it. Read it inside the
/// `Effect` that calls [`super::load`]; bump it after a mutation and the page
/// refetches, with no callback threaded through every level.
#[derive(Clone, Copy)]
pub struct Invalidate(RwSignal<u32>);

impl Default for Invalidate {
    fn default() -> Self {
        Self::new()
    }
}

impl Invalidate {
    #[must_use]
    pub fn new() -> Self {
        Self(RwSignal::new(0))
    }

    /// Tracked read; the reload `Effect` depends on this.
    pub fn get(self) -> u32 {
        self.0.get()
    }

    /// Re-run every reader.
    pub fn bump(self) {
        self.0.update(|n| *n += 1);
    }
}

/// Runs `fut` under the busy guard. Returns without firing when `busy` is
/// already set, so a double click cannot submit twice; `on_ok` runs only on
/// success, and a failure reaches the user as a toast. `busy` is cleared on
/// both paths.
pub fn mutate<T, Fut>(
    busy: RwSignal<bool>,
    toast: ToastState,
    fut: Fut,
    on_ok: impl FnOnce(T) + 'static,
) where
    T: 'static,
    Fut: Future<Output = Result<T, FrontendError>> + 'static,
{
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    task::spawn_local(async move {
        match fut.await {
            Ok(value) => on_ok(value),
            Err(e) => toast.error_from(&e),
        }
        busy.set(false);
    });
}

/// [`mutate`] for forms that also show the failure inline: `err` is cleared
/// before the call and set to the message on failure, alongside the toast.
pub fn mutate_reporting<T, Fut>(
    busy: RwSignal<bool>,
    toast: ToastState,
    err: RwSignal<Option<String>>,
    fut: Fut,
    on_ok: impl FnOnce(T) + 'static,
) where
    T: 'static,
    Fut: Future<Output = Result<T, FrontendError>> + 'static,
{
    if busy.get_untracked() {
        return;
    }
    err.set(None);
    busy.set(true);
    task::spawn_local(async move {
        match fut.await {
            Ok(value) => on_ok(value),
            Err(e) => {
                toast.error_from(&e);
                err.set(Some(e.to_string()));
            }
        }
        busy.set(false);
    });
}

/// [`mutate`] for edits that can lose a race: a 409 tells the user the content
/// just changed and runs `on_stale` so the page refetches instead of leaving a
/// stale view on screen.
pub fn mutate_versioned<T, Fut>(
    busy: RwSignal<bool>,
    toast: ToastState,
    fut: Fut,
    on_ok: impl FnOnce(T) + 'static,
    on_stale: impl FnOnce() + 'static,
) where
    T: 'static,
    Fut: Future<Output = Result<T, FrontendError>> + 'static,
{
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    task::spawn_local(async move {
        match fut.await {
            Ok(value) => on_ok(value),
            Err(e) => {
                if toast.error_or_conflict(&e) {
                    on_stale();
                }
            }
        }
        busy.set(false);
    });
}
