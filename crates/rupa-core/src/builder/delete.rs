//! `DELETE`.

use std::marker::PhantomData;

use crate::capability::Deletable;
use crate::entity::{Entity, Relation};
use crate::expr::IntoExpr;
use crate::ir::{Delete, Statement};
use crate::key::{IdArg, KeyError};
use crate::query::{AffectedResult, Expect, Query};

use super::{and_filter, id_filter, key_filter};

/// Starts a delete from `E`, an entity or a `rupa::table!` relation.
/// Requires `E: Deletable<E>`.
pub fn delete<E: Relation + Deletable<E>>() -> DeleteBuilder<E> {
    DeleteBuilder {
        delete: Delete {
            table: E::TABLE,
            filter: None,
        },
        refused: None,
        _e: PhantomData,
    }
}

#[derive(Debug, Clone)]
/// A delete being built.
pub struct DeleteBuilder<E> {
    delete: Delete,
    refused: Option<KeyError>,
    _e: PhantomData<fn() -> E>,
}

impl<E: Entity + Deletable<E>> DeleteBuilder<E> {
    /// Deletes the row `value` identifies.
    pub fn one<V: Deletable<E>>(mut self, value: &V) -> Self {
        and_filter(
            &mut self.delete.filter,
            key_filter(E::ID_COLUMNS, value.delete_key()),
        );
        self
    }

    /// Deletes the row with id `id`: any [key](crate::key) of `E::Id`, such
    /// as `&str` for a `String` id. A key that cannot identify a row makes
    /// the query fail with [`ResultError::Key`](crate::ResultError::Key)
    /// before it runs, so nothing is deleted.
    pub fn by_id(mut self, id: &(impl IdArg<E::Id> + ?Sized)) -> Self {
        let (filter, refused) = id_filter::<E, _>(id);

        and_filter(&mut self.delete.filter, filter);
        self.refused = self.refused.or(refused);
        self
    }
}

impl<E: Relation + Deletable<E>> DeleteBuilder<E> {
    /// Adds a condition; repeated calls are ANDed. Without one, every row is
    /// deleted.
    pub fn filter(mut self, cond: impl IntoExpr<bool>) -> Self {
        and_filter(&mut self.delete.filter, cond.into_node());
        self
    }

    /// Finishes as an affected-row result (`u64` or `bool`).
    pub fn build<R: AffectedResult>(self) -> Query<R> {
        Query::new(Statement::Delete(self.delete), Expect::Affected).refusing(self.refused)
    }

    /// Finishes, returning the number of deleted rows.
    pub fn affected(self) -> Query<u64> {
        self.build()
    }
}
