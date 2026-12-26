//! [`KeyedRows`]: a model's rows read by their keys, each beside its key.

use crate::entity::Relation;
use crate::error::ResultError;
use crate::ir::{ColumnRef, ExprNode, Select, SourceId, Statement};
use crate::query::{Expect, Output, Query, QueryResult};
use crate::value::SqlType;

use super::aggregate::group;
use super::load::{Hook, Key, RowsOrPage, column_type, one_of, prepare, read_link};
use super::plan::Plan;
use super::traits::Part;

/// Rows of the model `M` and the keys of their own rows, in the same order.
/// A model need not hold its key, so the query reads it after the columns of
/// the model.
pub(crate) struct KeyedRows<M> {
    pub(crate) keys: Vec<Key>,
    pub(crate) rows: Vec<M>,
}

impl<M> Default for KeyedRows<M> {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            rows: Vec::new(),
        }
    }
}

impl<M> KeyedRows<M> {
    /// Adds the rows of `other` after these.
    pub(crate) fn append(&mut self, other: Self) {
        self.keys.extend(other.keys);
        self.rows.extend(other.rows);
    }
}

impl<M: Part> KeyedRows<M> {
    /// The select of every row, with its key. A grouped model is grouped by
    /// the key too, so its one group is that row.
    pub(crate) fn select() -> Select {
        let (mut select, _) = Plan::of::<M>().into_select();

        let keys = M::Base::ID_COLUMNS
            .iter()
            .map(|column| ExprNode::Column(ColumnRef::of(SourceId(0), column)));

        if !select.group_by.is_empty() {
            select.group_by.extend(keys.clone());
        }

        select.projection.extend(keys);
        group(&mut select);

        select
    }

    /// The query of the rows of `select` that have one of `keys`, with their
    /// `#[loaded]` fields.
    pub(crate) fn query(mut select: Select, keys: &[Key]) -> Query<Self> {
        let keys = keys.iter().map(|Key(values)| Key(values.clone()));

        select.filter = Some(one_of(M::Base::ID_COLUMNS, keys));

        let hook = prepare::<M>(&mut select).map(Hook::of::<M>);

        Query::new(Statement::Select(select), Expect::Many).loading(hook)
    }
}

impl<M: Part> QueryResult for KeyedRows<M> {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        let Output::Rows(cursor) = output else {
            return Err(ResultError::ShapeMismatch);
        };
        let types: Vec<SqlType> = M::Base::ID_COLUMNS
            .iter()
            .map(|column| column_type::<M::Base>(column))
            .collect();
        let mut keyed = Self::default();

        while let Some(row) = cursor.next_row() {
            let row = row?;
            let mut key = Vec::with_capacity(types.len());

            read_link(row, M::WIDTH, &types, &mut key)?;

            keyed.keys.push(Key(key));
            keyed.rows.push(M::from_row(row)?);
        }

        Ok(keyed)
    }
}

impl<M: Part> RowsOrPage<M> for KeyedRows<M> {
    fn rows(&mut self) -> &mut [M] {
        &mut self.rows
    }
}
