//! Joins: source handles, the join builder, and decoding joined rows.
//!
//! [`SelectBuilder::inner_join_on`](crate::builder::SelectBuilder::inner_join_on) and [`SelectBuilder::left_join_on`](crate::builder::SelectBuilder::left_join_on) turn
//! a select into a [`JoinBuilder`]. Its closures (`on`, `filter`, `order_by`)
//! receive a tuple of [`Src`] handles, one per row source in join order, and
//! columns are taken through them, so every column names its source:
//!
//! ```ignore
//! let rows: Vec<(User, Option<Order>)> = select::<User>()
//!     .left_join_on::<Order>(|(u, o)| o.col(Order::USER_ID).eq(u.col(User::ID)))
//!     .filter(|(u, _)| u.col(User::ACTIVE).eq(true))
//!     .all()
//!     .execute(&db)?;
//! ```
//!
//! `on!(Order::user_id == User::id)` writes the same closure: it finds each
//! entity's source by type ([`Has`]), which works whenever the entity is a
//! source exactly once.
//!
//! [`Src::col`] only accepts columns of its own entity. A column used without
//! a handle refers to the first source (the entity `select` started from).
//!
//! Rows decode into tuples: each element is an entity, or `Option<E>` for a
//! left-joined one, which is `None` when the join found no match. Rows of
//! more than 12 sources are tuples std gives no `Debug` or `PartialEq`;
//! decode wide joins into a `#[derive(Joined)]` struct instead.
//!
//! A join has at most 16 sources: the first table and 15 joins. Rust has no
//! variadic generics, so the source and row tuples get impls per length,
//! generated here by `macro_rules!`; the IR and the renderers take any
//! number. A 17th join fails to compile ([`TooManySources`]).

/// Invokes `$m! { (before) p (after) }` once for every position `p` of every
/// tuple length, with `before` and `after` the type parameters around `p`:
/// the per-position impls (`Has`, `PartOf`, `JoinOnto`) of every arity from
/// one list. The first list holds positions of tuple lengths that get no
/// impls; tuple lengths run from one past it to the end of the second.
macro_rules! each_position {
    (@arity $m:ident; [$($done:ident $dp:literal)*] []) => {};
    (@arity $m:ident; [$($done:ident $dp:literal)*] [$S:ident $p:literal $($rest:ident $rp:literal)*]) => {
        each_position!(@position $m; [] [$($done $dp)* $S $p]);
        each_position!(@arity $m; [$($done $dp)* $S $p] [$($rest $rp)*]);
    };
    (@position $m:ident; [$($before:ident)*] []) => {};
    (@position $m:ident; [$($before:ident)*] [$S:ident $p:literal $($after:ident $ap:literal)*]) => {
        $m! { ($($before),*) $p ($($after),*) }
        each_position!(@position $m; [$($before)* $S] [$($after $ap)*]);
    };
    ($m:ident; [$($skip:ident $sp:literal)*] [$($S:ident $p:literal)*]) => {
        each_position!(@arity $m; [$($skip $sp)*] [$($S $p)*]);
    };
}

mod build;
mod decode;
mod group;
mod part;
mod relation;

use std::fmt;
use std::marker::PhantomData;

use crate::column::Column;
use crate::entity::Entity;
use crate::ir::SourceId;
use crate::scope::InJoin;

pub use build::*;
pub use decode::*;
pub use group::JoinHaving;
pub use part::*;
pub use relation::*;

/// Handle to row source `N` of a join, an `E` table. Join closures receive
/// one per source; take columns through it with [`col`](Self::col).
pub struct Src<E, const N: u16>(PhantomData<fn() -> E>);

impl<E, const N: u16> Clone for Src<E, N> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<E, const N: u16> Copy for Src<E, N> {}

impl<E, const N: u16> fmt::Debug for Src<E, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Src<{}, {N}>", std::any::type_name::<E>())
    }
}

impl<E, const N: u16> Src<E, N> {
    /// This source's id within the statement.
    pub const ID: SourceId = SourceId(N);

    const fn new() -> Self {
        Self(PhantomData)
    }

    /// `column`, of this source. Only columns of `E` are accepted, so a
    /// column can't be read from the wrong table. The handle's scope is
    /// [`InJoin`]: it names its source, so the join's conditions accept it
    /// next to the other sources' columns.
    pub const fn col<T, K>(&self, column: Column<E, T, K>) -> Column<InJoin, T, K> {
        column.of_source(SourceId(N)).in_join()
    }
}

/// A row source handle; implemented by [`Src`].
pub trait Source: Copy {
    /// The source's entity.
    type Entity: Entity;
    /// The source's id within the statement.
    const ID: SourceId;
    /// The handle.
    fn handle() -> Self;
}

impl<E: Entity, const N: u16> Source for Src<E, N> {
    type Entity = E;
    const ID: SourceId = SourceId(N);
    fn handle() -> Self {
        Self::new()
    }
}
