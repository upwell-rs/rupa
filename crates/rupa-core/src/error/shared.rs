//! [`Shared`]: an error kept behind an `Arc`, so the error holding it stays
//! `Clone`.

use std::error::Error as StdError;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

/// An error `E` shared behind an [`Arc`], so that an error holding it can be
/// `Clone` although `E` is not.
///
/// It dereferences to `E` and displays as `E`, but is deliberately not an
/// [`Error`](StdError) itself: a `#[source]` field of this type (with
/// `thiserror`) makes [`source`](StdError::source) return `E` itself, so
/// callers downcast to the library's own error rather than to the wrapper.
pub struct Shared<E: ?Sized>(Arc<E>);

impl<E> Shared<E> {
    /// Shares `error`.
    pub fn new(error: E) -> Self {
        Self(Arc::new(error))
    }
}

impl Shared<dyn StdError + Send + Sync> {
    /// Shares `error` with its type erased.
    pub fn erase(error: impl StdError + Send + Sync + 'static) -> Self {
        let error: Arc<dyn StdError + Send + Sync> = Arc::new(error);

        Self(error)
    }
}

impl<E: ?Sized> Shared<E> {
    /// The `Arc` the error is kept in.
    pub fn as_arc(&self) -> &Arc<E> {
        &self.0
    }
}

impl<E: ?Sized> From<Arc<E>> for Shared<E> {
    fn from(error: Arc<E>) -> Self {
        Self(error)
    }
}

impl<E: ?Sized> Clone for Shared<E> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<E: ?Sized> Deref for Shared<E> {
    type Target = E;

    fn deref(&self) -> &E {
        &self.0
    }
}

impl<E: fmt::Debug + ?Sized> fmt::Debug for Shared<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

impl<E: fmt::Display + ?Sized> fmt::Display for Shared<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&*self.0, f)
    }
}

#[cfg(test)]
mod tests;
