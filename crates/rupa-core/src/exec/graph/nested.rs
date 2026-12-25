//! Adding the rows nested in a row: new children that share an insert, a
//! child that is updated or else inserted, and children to delete.

use crate::entity::Relation;
use crate::error::ResultError;
use crate::ir::Select;

use super::Graph;
use super::batch::Batch;
use super::delete::Delete;
use super::kept::Kept;
use super::keys::{Link, NodeId};
use super::op::{Fate, Op, Step, When};

impl Graph {
    /// Adds a new child with `add`. One that adds nothing but its own row,
    /// whose columns no one reads, shares a multi-row insert with those
    /// added right before it.
    pub(crate) fn insert_child(
        &mut self,
        add: impl FnOnce(&mut Self) -> Result<NodeId, ResultError>,
    ) -> Result<(), ResultError> {
        self.insert_under(None, add)
    }

    /// Adds a new child with `add`, as [`insert_child`](Self::insert_child)
    /// does, written only when the update `node` of
    /// [`try_update`](Self::try_update) found no row.
    pub(crate) fn insert_missing(
        &mut self,
        node: NodeId,
        add: impl FnOnce(&mut Self) -> Result<NodeId, ResultError>,
    ) -> Result<(), ResultError> {
        let fate = Fate::Missing;

        self.insert_under(Some(When { node, fate }), add)
    }

    fn insert_under(
        &mut self,
        when: Option<When>,
        add: impl FnOnce(&mut Self) -> Result<NodeId, ResultError>,
    ) -> Result<(), ResultError> {
        let at = self.steps.len();

        add(self)?;

        if let Some(when) = when {
            self.require(at, when);
        }

        if self.steps.len() == at + 1 {
            self.batch_last();
        }

        Ok(())
    }

    /// Adds an update with `add` whose row may be missing. Then nothing that
    /// `add` adds after the row itself is written.
    pub(crate) fn try_update(
        &mut self,
        add: impl FnOnce(&mut Self) -> Result<NodeId, ResultError>,
    ) -> Result<NodeId, ResultError> {
        let node = add(self)?;
        let fate = Fate::Written;

        if let Some(Op::Row(row)) = self.steps.get_mut(node.0).map(|step| &mut step.op) {
            row.allow_missing();
        }

        self.require(node.0 + 1, When { node, fate });

        Ok(node)
    }

    /// Has the row that the update `node` writes refer to other rows, by the
    /// columns of `links`, and returns the row as it is from then on. Without
    /// links that is `node`, and nothing more is written.
    ///
    /// # Panics
    ///
    /// If `node` is no update, or if `links` has a column that `node` finds
    /// its row by: a part of the key, or a column that refers to a parent.
    pub fn refer(&mut self, node: NodeId, links: &[Link]) -> NodeId {
        if links.is_empty() {
            return node;
        }

        let Some(Op::Row(row)) = self.steps.get(node.0).map(|step| &step.op) else {
            panic!("a node is a row of the graph that returned it");
        };
        let row = row.referring(links);

        self.push(row)
    }

    /// Adds the deletion of the rows of `E` that `loaded` selects and that
    /// have the values of `links`, except those of `kept`.
    pub(crate) fn delete_except<E: Relation>(
        &mut self,
        loaded: Select,
        links: Vec<Link>,
        kept: Vec<Kept>,
    ) {
        let delete = Delete::new::<E>(loaded, links, kept);

        self.steps.push(Step::from(Op::Delete(Box::new(delete))));
    }

    /// Puts every operation from `at` on that has no condition yet under
    /// `when`. One that has a condition refers to an operation that is put
    /// under `when` itself.
    fn require(&mut self, at: usize, when: When) {
        for step in &mut self.steps[at..] {
            match &mut step.op {
                Op::Batch(batch) => batch.require(when),
                _ => {
                    step.when.get_or_insert(when);
                }
            }
        }
    }

    /// Turns the last operation into a batch, if it only inserts a row, and
    /// joins it to a batch of the same columns right before it.
    fn batch_last(&mut self) {
        let Some(Step {
            op: Op::Row(row),
            when,
        }) = self.steps.last_mut()
        else {
            return;
        };
        let when = *when;
        let Some((table, values)) = row.take_unread_insert() else {
            return;
        };
        let batch = Batch::new(table, values, when);

        self.steps.pop();

        let unjoined = match self.steps.last_mut().map(|step| &mut step.op) {
            Some(Op::Batch(before)) => before.append(batch).err(),
            _ => Some(batch),
        };

        self.steps
            .extend(unjoined.map(|batch| Step::from(Op::Batch(batch))));
    }
}
