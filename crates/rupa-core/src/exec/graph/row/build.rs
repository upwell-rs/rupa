//! The rows an operation can start as: an insert, or an update.

use crate::column::ColumnMeta;
use crate::entity::Relation;
use crate::exec::graph::columns::{Columns, is_linked, linked, unlinked};
use crate::exec::graph::keys::{Input, Link};
use crate::ir::TableRef;
use crate::value::{Value, ValueRef};

use super::types::{Row, RowWrite};

impl Row {
    /// Inserts a row of `E` with `values`, and with those of `links` in
    /// place of its own.
    pub(in crate::exec::graph) fn insert<'v, E: Relation>(
        values: impl IntoIterator<Item = (&'static str, ValueRef<'v>)>,
        links: &[Link],
    ) -> Self {
        let mut values = unlinked(values, links);

        values.extend(linked(links));

        Self::new::<E>(RowWrite::Insert(values))
    }

    /// Inserts a row of `E` with `values`, which are not borrowed.
    pub(in crate::exec::graph) fn insert_owned<E: Relation>(
        values: impl IntoIterator<Item = (&'static str, Value)>,
    ) -> Self {
        let values = values
            .into_iter()
            .map(|(column, value)| (column, Input::Value(value)))
            .collect();

        Self::new::<E>(RowWrite::Insert(values))
    }

    /// Sets `set` on the row of `E` with the key `key`, if it has the values
    /// of `links`, which take the place of the row's own.
    pub(in crate::exec::graph) fn update<'v, E: Relation>(
        key: Vec<Value>,
        set: impl IntoIterator<Item = (&'static str, ValueRef<'v>)>,
        links: &[Link],
    ) -> Self {
        let mut filter: Columns = E::ID_COLUMNS
            .iter()
            .copied()
            .zip(key.into_iter().map(Input::Value))
            .filter(|(column, _)| !is_linked(links, column))
            .collect();

        filter.extend(linked(links));

        Self::new::<E>(RowWrite::Update {
            set: unlinked(set, links),
            filter,
        })
    }

    /// Sets the columns of `links` on the row that this update finds.
    pub(in crate::exec::graph) fn referring(&self, links: &[Link]) -> Self {
        let RowWrite::Update { filter, .. } = &self.write else {
            panic!("expected an updated row to change what it refers to");
        };

        assert!(
            !filter.iter().any(|(column, _)| is_linked(links, column)),
            "expected no change to a column that `{}` finds its row by",
            self.table.name
        );

        let write = RowWrite::Update {
            set: linked(links).collect(),
            filter: filter.clone(),
        };

        Self::of(self.table, self.columns, self.key, write)
    }

    fn new<E: Relation>(write: RowWrite) -> Self {
        Self::of(E::TABLE, E::COLUMNS, E::ID_COLUMNS, write)
    }

    fn of(
        table: TableRef,
        columns: &'static [ColumnMeta],
        key: &'static [&'static str],
        write: RowWrite,
    ) -> Self {
        Self {
            table,
            columns,
            key,
            write,
            wanted: Vec::new(),
            found: Vec::new(),
            may_miss: false,
            fate: None,
        }
    }
}
