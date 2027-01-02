//! What a finished [`Graph`] yields of the rows it was built for.

use super::NodeId;
use super::keys::Input;
use super::op::{Op, Step};
#[cfg(any(feature = "sync", feature = "async"))]
use super::op::{ReadBack, Target};
use super::row::Row;
use super::state::Graph;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::dialect::DialectId;
use crate::entity::Relation;
use crate::value::Value;

/// The value of a column of the row that the node is.
type ReadColumn = fn(&mut Row, NodeId, &str) -> Input;

impl Graph {
    /// How many models the graph inserts, those nested in them not counted.
    pub(super) fn roots(&self) -> usize {
        self.roots.len()
    }

    /// Yields the ids of the roots, rows of `E`, one after the other: as the
    /// application supplied them, or read back.
    ///
    /// # Panics
    ///
    /// If `E` has no key.
    pub(super) fn yield_keys<E: Relation>(&mut self) {
        self.yield_ids::<E>(Row::column);
    }

    /// Yields the ids to read the roots, rows of `E`, back by on `dialect`:
    /// as the database stored them, which need not be as they were supplied.
    ///
    /// The id of a single root is the supplied one where reading the stored
    /// one gives nothing: an update found its row by it, and without
    /// `RETURNING` a `SELECT` would look for a new row by it.
    ///
    /// # Panics
    ///
    /// If `E` has no key.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(super) fn yield_read_keys<E: Relation>(&mut self, dialect: DialectId) {
        let returns = Target::of(dialect).back == ReadBack::Returning;
        let supplied = match self.roots.as_slice() {
            [NodeId(root)] => !returns || self.steps[*root].updates(E::TABLE),
            _ => false,
        };

        self.yield_ids::<E>(match supplied {
            true => Row::column,
            false => Row::stored,
        });
    }

    /// Yields every column of the roots, rows of `E`, one row after the
    /// other, as the database stored them. The insert of a root gives them
    /// back, so nothing may change or delete a root after it.
    ///
    /// # Panics
    ///
    /// If the graph updates or deletes rows of `E`.
    pub(super) fn yield_rows<E: Relation>(&mut self) {
        let changes = |step: &Step| match &step.op {
            Op::Delete(delete) => delete.deletes(E::TABLE),
            _ => step.updates(E::TABLE),
        };

        assert!(
            !self.steps.iter().any(changes),
            "expected an insert that changes no stored row of the table it gives back"
        );

        self.yield_roots(E::COLUMNS.iter().map(|column| column.name), Row::stored);
    }

    /// Yields how many roots there are.
    pub(super) fn yield_count(&mut self) {
        let count = i64::try_from(self.roots.len()).expect("a graph holds fewer than 2^63 rows");

        self.yields = vec![Input::Value(Value::I64(count))];
    }

    fn yield_ids<E: Relation>(&mut self, read: ReadColumn) {
        assert!(
            !E::ID_COLUMNS.is_empty(),
            "expected a table with a key to give back the id of a row of"
        );

        self.yield_roots(E::ID_COLUMNS.iter().copied(), read);
    }

    fn yield_roots(
        &mut self,
        columns: impl Iterator<Item = &'static str> + Clone,
        read: ReadColumn,
    ) {
        self.yields = Vec::new();

        for &node in &self.roots {
            let Some(Op::Row(row)) = self.steps.get_mut(node.0).map(|step| &mut step.op) else {
                panic!("expected the root of a graph to be one of its rows");
            };

            self.yields
                .extend(columns.clone().map(|column| read(row, node, column)));
        }
    }
}
