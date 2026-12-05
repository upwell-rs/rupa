//! `DELETE`.

use std::marker::PhantomData;

use crate::capability::CanDelete;
use crate::entity::{Entity, Relation};
use crate::expr::IntoExpr;
use crate::ir::{Delete, Statement};
use crate::key::{IdArg, KeyError};
use crate::query::{AffectedResult, Expect, Query};
use crate::scope::Within;

use super::{and_filter, id_filter, slot_filter};

/// Starts a delete from `E`, an entity or a `rupa::table!` relation.
/// Requires the table's `delete` capability ([`CanDelete`]).
pub fn delete<E: Relation + CanDelete>() -> DeleteBuilder<E> {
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
/// A delete being built. Only [`delete`] starts one, so every builder is of a
/// table with the `delete` capability.
pub struct DeleteBuilder<E> {
    delete: Delete,
    refused: Option<KeyError>,
    _e: PhantomData<fn() -> E>,
}

impl<E: Entity> DeleteBuilder<E> {
    /// Deletes the row of `entity`, identified by its id ([`Entity::id`]).
    pub fn one(self, entity: &E) -> Self {
        self.by_id(&entity.id())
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

    /// [`by_id`](Self::by_id) built once: the id columns equal to slots
    /// `0..`, which a call binds to the key's values
    /// ([`get_key`](crate::key::get_key)). Not public API.
    #[doc(hidden)]
    pub fn by_id_slots(mut self) -> Self {
        and_filter(&mut self.delete.filter, slot_filter(E::ID_COLUMNS, 0));
        self
    }
}

impl<E: Relation> DeleteBuilder<E> {
    /// Adds a condition over the columns of `E`; repeated calls are ANDed.
    /// Without one, every row is deleted. A condition over another table's
    /// columns fails to compile.
    pub fn filter(mut self, cond: impl IntoExpr<bool, Scope: Within<E>>) -> Self {
        and_filter(&mut self.delete.filter, cond.into_node());
        self
    }

    /// Finishes as an affected-row result (`u64` or `bool`).
    ///
    /// Name `R` here (`.build::<u64>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn build<R: AffectedResult>(self) -> Query<R> {
        Query::new(Statement::Delete(self.delete), Expect::Affected).refusing(self.refused)
    }

    /// Finishes, returning the number of deleted rows.
    pub fn affected(self) -> Query<u64> {
        self.build()
    }
}
