//! Keyset pagination: pages that continue after the last row of the
//! previous one, whatever was inserted or deleted before it.
//!
//! ```ignore
//! let first = select::<Book>()
//!     .order_by(Book::YEAR.desc())
//!     .order_by(Book::ID.asc())
//!     .limit(20)
//!     .cursor_page()
//!     .execute(&db)?;
//! let second = select::<Book>()
//!     .order_by(Book::YEAR.desc())
//!     .order_by(Book::ID.asc())
//!     .after(first.next.as_ref())
//!     .limit(20)
//!     .cursor_page()
//!     .execute(&db)?;
//! ```
//!
//! The sort keys must be columns of the entity and must hold a unique
//! key: every column of the primary key, or of a declared unique key whose
//! columns are all `NOT NULL`. Otherwise two rows could tie and a page
//! boundary could skip or repeat one. `#[query]` checks this at compile
//! time, over joins and groups as well; the builders refuse the query with
//! [`CursorError::NotUnique`] when it is built, before it runs. What
//! compile time cannot see (a join condition through a `$param` filter, an
//! entity spelled differently from its join, a hand-written row type) is
//! left to that check, which runs for `#[query]` too.
//!
//! A join pages the same way, its sort keys being columns of any of its
//! sources. A joined row is one row of each source (or `NULL`s where a left
//! join found none), so the keys must fix the row of every source: hold a
//! unique key of it, or reach it through a join condition. A join that
//! equates a source's primary key, or one of its unique keys, with fixed
//! values matches at most one of its rows, so that source needs no key of
//! its own (functional dependence). That is the parent a child's foreign
//! key references:
//!
//! ```ignore
//! select::<Review>()
//!     .join::<Item>()
//!     .inner()
//!     .order_by(|(review, _)| review.col(Review::ID).asc())
//!     .limit(20)
//!     .cursor_page()
//! ```
//!
//! - It holds for an `INNER JOIN` and for a `LEFT JOIN` alike: a left join
//!   adds one row of `NULL`s where nothing matches, never a second row.
//!   A left join's condition must read only fixed columns of the other
//!   sources, so whether it matches is fixed too.
//! - It follows chains: a chapter's key fixes its book, which fixes the
//!   book's author.
//! - It never goes from parent to children: an item's key leaves its
//!   reviews open, so `Item ⋈ Review` sorted by the item's key alone is
//!   refused. The item's key with a key of the review within its item
//!   (a unique `(item_id, n)`) is enough.
//! - An inner join equating a nullable unique key counts too, since `NULL`
//!   never equals anything.
//!
//! Groups (a model with aggregate fields) sort by keys that must
//! fix every grouping key: hold it, or a key that determines it the same
//! way (a grouped primary key, or a joined parent's reference). They may
//! sort by aggregates too: the condition on the position then goes in
//! `HAVING`.
//!
//! A [`Cursor`] is opaque text that holds the last row's key values and a
//! fingerprint of the tables, joins and sort keys. The values are always
//! bound as parameters. A cursor of another query or sort order is refused
//! with [`CursorError::OtherQuery`], and an altered one with
//! [`CursorError::Malformed`]. A cursor is not signed: it is a position,
//! and anyone may write one for any position.
//!
//! The query fetches one row more than the limit, to know whether there
//! is a next page. `NULL`s sort as in PostgreSQL on every backend: last
//! ascending, first descending.

mod codec;
mod dependence;
mod error;
mod key;
mod keyset;
mod rows;
mod source;
#[cfg(test)]
mod tests;
mod token;

pub use dependence::{
    FixedColumn, GroupKey, JoinShape, RelationEdge, RelationKey, Side, SourceColumn, cursor_unique,
    fixed_width,
};
pub use error::CursorError;
pub use keyset::Keyset;
pub use rows::CursorPage;
pub use source::{CursorRows, SourceKeys, unique_order};
pub use token::Cursor;
pub(crate) use token::Position;
