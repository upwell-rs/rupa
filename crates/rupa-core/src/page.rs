//! Offset pagination: [`Page`], a `LIMIT` and an `OFFSET` taken together,
//! and [`Paged`], a page with the number of rows on every page.
//!
//! For long or changing result sets, keyset pagination
//! ([`cursor`](crate::cursor)) is cheaper and stable under inserts.

mod paged;
#[cfg(test)]
mod tests;

pub use paged::{Paged, PagedError};

/// One page of an ordered result: at most [`limit`](Self::limit) rows,
/// after skipping [`offset`](Self::offset). Pages are only stable over an
/// `order_by` that ends in a unique key.
///
/// ```
/// use rupa_core::page::Page;
///
/// let third = Page::number(3, 20);
///
/// assert_eq!((third.limit, third.offset), (20, 40));
/// assert_eq!(third.next(), Page::new(20, 60));
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Page {
    /// Rows per page.
    pub limit: u64,
    /// Rows skipped before the page.
    pub offset: u64,
}

impl Page {
    /// `limit` rows after the first `offset`.
    pub const fn new(limit: u64, offset: u64) -> Self {
        Self { limit, offset }
    }

    /// The first `limit` rows.
    pub const fn first(limit: u64) -> Self {
        Self::new(limit, 0)
    }

    /// Page `number` of pages of `size` rows, counting from 1; page 0 is
    /// page 1.
    pub const fn number(number: u64, size: u64) -> Self {
        Self::new(size, number.saturating_sub(1).saturating_mul(size))
    }

    /// The page after this one.
    pub const fn next(self) -> Self {
        Self::new(self.limit, self.offset.saturating_add(self.limit))
    }
}
