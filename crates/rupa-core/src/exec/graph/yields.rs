//! What a finished [`Graph`] yields of the rows it was built for.

use super::NodeId;
use super::keys::Input;
use super::op::Op;
use super::row::Row;
use super::state::Graph;
use crate::entity::Relation;
use crate::value::Value;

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
        assert!(
            !E::ID_COLUMNS.is_empty(),
            "expected a table with a key to give back the id of a row of"
        );

        self.yield_roots(E::ID_COLUMNS.iter().copied(), Row::column);
    }

    /// Yields every column of the roots, rows of `E`, one row after the
    /// other, as the database stored them. The insert of a root gives them
    /// back, so nothing may update a root after it.
    ///
    /// # Panics
    ///
    /// If the graph updates rows of `E`.
    pub(super) fn yield_rows<E: Relation>(&mut self) {
        let updates = |op: &Op| matches!(op, Op::Row(row) if row.updates(E::TABLE));

        assert!(
            !self.ops.iter().any(updates),
            "expected an insert that updates no row of the table it gives back"
        );

        self.yield_roots(E::COLUMNS.iter().map(|column| column.name), Row::stored);
    }

    /// Yields how many roots there are.
    pub(super) fn yield_count(&mut self) {
        let count = i64::try_from(self.roots.len()).expect("a graph holds fewer than 2^63 rows");

        self.yields = vec![Input::Value(Value::I64(count))];
    }

    fn yield_roots(
        &mut self,
        columns: impl Iterator<Item = &'static str> + Clone,
        read: fn(&mut Row, NodeId, &str) -> Input,
    ) {
        self.yields = Vec::new();

        for &node in &self.roots {
            let Some(Op::Row(row)) = self.ops.get_mut(node.0) else {
                panic!("expected the root of a graph to be one of its rows");
            };

            self.yields
                .extend(columns.clone().map(|column| read(row, node, column)));
        }
    }
}
