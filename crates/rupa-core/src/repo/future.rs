//! The future an async repository trait method returns.

use std::fmt;
use std::future::Future;
use std::marker::PhantomPinned;
use std::pin::Pin;
use std::task::{Context, Poll};

pin_project_lite::pin_project! {
    /// The future an async repository trait method returns: `Send`, and
    /// borrowing the repository and the method's arguments for `'a`.
    ///
    /// `#[repository]` declares every `async fn` of a repository trait as
    /// `fn m<'rupa>(&'rupa self, ..) -> RepoFuture<'rupa, Result<T, E>>`, so the
    /// trait works as `Arc<dyn Trait>`. A concrete `{Trait}Repo<C>` returns
    /// unboxed futures from its inherent methods of the same names instead;
    /// only calls through the trait box. Hand-written implementations return
    /// `RepoFuture::new(async move { .. })`, or write `async fn` under
    /// `#[repository]` on the impl block.
    ///
    /// The storage is opaque, so it can change without an API break: today it
    /// is one heap allocation, and it is meant to hold small futures inline
    /// later. For that reason it is `!Unpin`, like the futures `async fn`
    /// returns. `.await` and `select!` pin it for you; to poll it by hand, pin
    /// it first with [`std::pin::pin!`].
    ///
    /// ```compile_fail
    /// fn unpin<T: Unpin>(_: T) {}
    ///
    /// unpin(rupa_core::RepoFuture::new(async {}));
    /// ```
    #[must_use = "futures do nothing unless awaited"]
    pub struct RepoFuture<'a, T> {
        inner: Pin<Box<dyn Future<Output = T> + Send + 'a>>,
        #[pin]
        pinned: PhantomPinned,
    }
}

impl<'a, T> RepoFuture<'a, T> {
    /// Wraps `future`: what a hand-written repository method returns.
    pub fn new(future: impl Future<Output = T> + Send + 'a) -> Self {
        Self {
            inner: Box::pin(future),
            pinned: PhantomPinned,
        }
    }
}

impl<T> Future for RepoFuture<'_, T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        self.project().inner.as_mut().poll(cx)
    }
}

impl<T> fmt::Debug for RepoFuture<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RepoFuture").finish_non_exhaustive()
    }
}
