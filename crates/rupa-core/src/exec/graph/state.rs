//! [`Graph`]: the operations of one write, and how far they have run.

use crate::capability::Updatable;
use crate::column::__private::with_values;
use crate::dialect::DialectId;
use crate::entity::Relation;
use crate::error::{ResultError, WriteError};
use crate::exec::Outcome;
use crate::ir::Statement;
use crate::key::{KeyError, KeyRefs, KeyWriter, key_refs_with};
use crate::model::{NestedInsert, NestedUpdate};
use crate::query::Expect;
use crate::value::{Value, ValueRef};

use super::keys::{Input, Link, NodeId};
use super::op::{Answer, Linked, Op, Running, Step, Target, When, resolve};
use super::row::Row;

#[cfg(test)]
pub(super) mod tests;

/// Everything one call writes, in order. It names no model or entity type,
/// so any connection can run it, an erased one too.
///
/// It is built whole, then run once: [`next`](Self::next) and
/// [`feed`](Self::feed) in turn until there is no statement left, then
/// [`finish`](Self::finish). The operations run in order, so those before the
/// one being run are done. After an error it only repeats that error.
#[derive(Debug, Default)]
#[must_use = "a graph writes nothing until it is run"]
pub struct Graph {
    pub(super) steps: Vec<Step>,
    at: usize,
    running: Option<Running>,
    pub(super) roots: Vec<NodeId>,
    pub(super) yields: Vec<Input>,
    failed: Option<ResultError>,
}

impl Graph {
    /// Inserts `model`, and yields the id of its own row. A model that can't
    /// be written makes a graph that fails before anything is sent.
    ///
    /// # Panics
    ///
    /// If `E`, an entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS).
    pub fn inserting<E: Relation, M: NestedInsert<E> + ?Sized>(model: &M) -> Self {
        let mut graph = Self::inserting_all::<E, M>([model]);

        graph.yield_keys::<E>();

        graph
    }

    /// Inserts every one of `models`, whose own rows are the roots of the
    /// graph, and yields nothing yet. Without a model it runs nothing. A
    /// model that can't be written makes a graph that fails before anything
    /// is sent.
    pub(super) fn inserting_all<'m, E: Relation, M: NestedInsert<E> + ?Sized + 'm>(
        models: impl IntoIterator<Item = &'m M>,
    ) -> Self {
        Self::build(|graph| {
            for model in models {
                let node = model.insert_into(graph, &[])?;

                graph.roots.push(node);
            }

            Ok(())
        })
    }

    /// Inserts each of `rows` into `E`, a value per column, and yields their
    /// ids in that order.
    pub(crate) fn inserting_rows<E: Relation, R>(rows: impl IntoIterator<Item = R>) -> Self
    where
        R: IntoIterator<Item = (&'static str, Value)>,
    {
        let mut graph = Self::default();

        for values in rows {
            let node = graph.push(Row::insert_owned::<E>(values));

            graph.roots.push(node);
        }

        graph.yield_keys::<E>();

        graph
    }

    /// Updates `model`, whose own row is the root of the graph, and yields
    /// nothing. A model that can't be written makes a graph that fails before
    /// anything is sent.
    pub fn updating<E: Relation, M: NestedUpdate<E> + ?Sized>(model: &M) -> Self {
        Self::updating_all::<E, M>([model])
    }

    /// Updates every one of `models`, as [`updating`](Self::updating) does
    /// one. Without a model it runs nothing.
    pub(super) fn updating_all<'m, E: Relation, M: NestedUpdate<E> + ?Sized + 'm>(
        models: impl IntoIterator<Item = &'m M>,
    ) -> Self {
        Self::build(|graph| {
            for model in models {
                let node = model.update_in(graph, &[])?;

                graph.roots.push(node);
            }

            Ok(())
        })
    }

    /// Updates the row that each of `shapes` identifies, if it exists. They
    /// are the roots of the graph.
    pub(super) fn updating_shapes<'v, E: Relation, V: Updatable<E> + 'v>(
        shapes: impl IntoIterator<Item = &'v V>,
    ) -> Self {
        Self::build(|graph| {
            for shape in shapes {
                let set = with_values(V::SET_COLUMNS.iter().copied(), shape.update_values())
                    .filter_map(|(column, value)| Some((column, value?)));
                let node = graph
                    .try_update(|graph| graph.update::<E>(|key| shape.write_key(key), set, &[]))?;

                graph.roots.push(node);
            }

            Ok(())
        })
    }

    /// The graph `add` fills, or one that only fails with its error.
    fn build(add: impl FnOnce(&mut Self) -> Result<(), ResultError>) -> Self {
        let mut graph = Self::default();

        graph.failed = add(&mut graph).err();

        graph
    }

    /// Adds a new row of `E` with `values`, one per column. A column of
    /// `links` takes its value from there and never from `values`.
    pub fn insert<'v, E: Relation>(
        &mut self,
        values: impl IntoIterator<Item = (&'static str, ValueRef<'v>)>,
        links: &[Link],
    ) -> NodeId {
        self.push(Row::insert::<E>(values, links))
    }

    /// Adds an update setting `set` on the row of `E` whose key `key`
    /// writes, in `Relation::ID_COLUMNS` order. The row must have the values
    /// of `links` too: those columns are never set, and one that is part of
    /// the key takes its value from there. With nothing to set, the row only
    /// has to exist.
    ///
    /// # Errors
    ///
    /// [`WriteError::NoKey`] for a key that is not there yet, and
    /// [`ResultError::Key`] for one that identifies no row.
    ///
    /// # Panics
    ///
    /// If `E` has no key: a model that updates marks its table's key with
    /// `#[id]`, which does not compile for a table without one.
    pub fn update<'v, E: Relation>(
        &mut self,
        key: impl FnOnce(&mut KeyWriter<'v>) -> Result<(), KeyError>,
        set: impl IntoIterator<Item = (&'static str, ValueRef<'v>)>,
        links: &[Link],
    ) -> Result<NodeId, ResultError> {
        let no_key = || ResultError::from(WriteError::NoKey { table: E::TABLE });

        assert!(
            !E::ID_COLUMNS.is_empty(),
            "expected a table with a key to update a row of"
        );

        let key = key_refs_with(E::ID_COLUMNS.len(), key).map_err(|error| match error {
            KeyError::Missing => no_key(),
            error => ResultError::Key(error),
        })?;

        Ok(self.push(Row::update::<E>(KeyRefs::into_owned(key), set, links)))
    }

    /// Adds a check that a joined row of `E` is the one an earlier row refers
    /// to: each pair holds the value of a referring column and that of the
    /// joined row's column. `NULL` refers to no row.
    /// [`WriteError::NotLinked`] stops the graph where the check is.
    pub fn require_linked<E: Relation>(&mut self, pairs: Vec<(Input, Input)>) {
        let table = E::TABLE;

        self.steps
            .push(Step::from(Op::Linked(Linked { table, pairs })));
    }

    /// Adds a row of `E` to update that has no key yet, so it is not stored:
    /// [`WriteError::NoKey`], before anything is sent, or where a condition
    /// of the graph lets it come to that.
    pub(crate) fn refuse_unstored<E: Relation>(&mut self) {
        let error = WriteError::NoKey { table: E::TABLE };

        self.steps.push(Step::from(Op::Refused(error)));
    }

    /// The value of `column` of the row `node`, for a row added after it.
    /// One the row is not written with is read back once it is stored, as is
    /// a zero or `NULL` that a new row is given in an identity column: the
    /// database may generate an id for it.
    ///
    /// # Panics
    ///
    /// If the row's table has no such column.
    pub fn column(&mut self, node: NodeId, column: &str) -> Input {
        match self.steps.get_mut(node.0).map(|step| &mut step.op) {
            Some(Op::Row(row)) => row.column(node, column),
            _ => panic!("a node is a row of the graph that returned it"),
        }
    }

    pub(super) fn push(&mut self, row: Row) -> NodeId {
        self.steps.push(Step::from(Op::Row(row)));

        NodeId(self.steps.len() - 1)
    }

    /// Fails for a graph that can't run on `dialect`. Check it before a
    /// transaction begins; [`next`](Self::next) checks it too.
    ///
    /// # Errors
    ///
    /// The error of a model that can't be written, one the graph already
    /// failed with, or [`WriteError::KeyNotReturned`].
    pub fn ensure_runnable(&self, dialect: DialectId) -> Result<(), ResultError> {
        let target = Target::of(dialect);
        let started = self.at + usize::from(self.running.is_some());

        if let Some(error) = &self.failed {
            return Err(error.clone());
        }

        self.steps[started..]
            .iter()
            .try_for_each(|step| match &step.op {
                Op::Row(row) => Ok(row.ensure_readable(target.back)?),
                Op::Refused(error) if step.when.is_none() => Err(error.clone().into()),
                Op::Batch(_) | Op::Delete(_) | Op::Linked(_) | Op::Refused(_) => Ok(()),
            })
    }

    /// Whether the whole graph is at most one statement on `dialect`, which
    /// is atomic without a transaction. Ask before the graph runs.
    pub fn is_one_statement(&self, dialect: DialectId) -> bool {
        match self.steps.as_slice() {
            [] => true,
            [
                Step {
                    op: Op::Row(row), ..
                },
            ] => row.is_one_statement(Target::of(dialect).back),
            _ => false,
        }
    }

    /// The next statement to run, and the result shape it yields; `None` once
    /// everything is written. The same statement again until its outcome is
    /// [fed](Self::feed).
    ///
    /// # Errors
    ///
    /// Those of [`ensure_runnable`](Self::ensure_runnable), and
    /// [`WriteError::NotLinked`].
    pub fn next(
        &mut self,
        dialect: DialectId,
    ) -> Result<Option<(&Statement, Expect)>, ResultError> {
        if (self.at == 0 || self.failed.is_some())
            && let Err(error) = self.ensure_runnable(dialect)
        {
            return Err(self.fail(error));
        }

        if self.running.is_none() {
            self.running = match self.start(Target::of(dialect)) {
                Ok(running) => running,
                Err(error) => return Err(self.fail(error)),
            };
        }

        Ok(self
            .running
            .as_ref()
            .map(|running| (&running.statement, running.answer.expect())))
    }

    /// Starts the next operation that has a statement to run. Those before it
    /// are checks, or skipped.
    fn start(&mut self, target: Target) -> Result<Option<Running>, ResultError> {
        while self.at < self.steps.len() {
            let (earlier, rest) = self.steps.split_at_mut(self.at);
            let Step { op, when } = &mut rest[0];

            if When::holds(*when, earlier)
                && let Some(running) = op.start(earlier, target)?
            {
                return Ok(Some(running));
            }

            self.at += 1;
        }

        Ok(None)
    }

    /// Takes the outcome of the statement [`next`](Self::next) returned.
    ///
    /// # Errors
    ///
    /// [`WriteError::NotFound`] when it wrote no row,
    /// [`WriteError::KeyNotReturned`] when a new row's key did not come back,
    /// [`ResultError::TooManyRows`] when it found several rows,
    /// [`ResultError::ShapeMismatch`] for an outcome of another shape, and
    /// the error of a column that can't be read. A graph that already failed
    /// returns that error again.
    ///
    /// # Panics
    ///
    /// If the graph has not failed and has no statement waiting for an
    /// outcome.
    pub fn feed(&mut self, outcome: Outcome) -> Result<(), ResultError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }

        self.take(outcome).map_err(|error| self.fail(error))
    }

    fn take(&mut self, outcome: Outcome) -> Result<(), ResultError> {
        let running = self
            .running
            .take()
            .expect("expected a statement from `next` for the outcome to answer");
        let op = &mut self.steps[self.at].op;

        op.take(running.answer, outcome)?;

        match running.read {
            Some(statement) if !op.is_missing() => {
                self.running = Some(Running {
                    statement,
                    answer: Answer::Row,
                    read: None,
                });
            }
            _ => self.at += usize::from(op.is_done()),
        }

        Ok(())
    }

    /// Keeps `error`, so that a graph that failed never runs on.
    fn fail(&mut self, error: ResultError) -> ResultError {
        self.failed.insert(error).clone()
    }

    /// What the finished graph yields: the id column values of
    /// [`inserting`](Self::inserting)
    /// ([`IdValues::from_key`](crate::entity::IdValues::from_key) reads
    /// them), nothing for an update.
    ///
    /// # Errors
    ///
    /// The error the graph failed with.
    ///
    /// # Panics
    ///
    /// If the graph has not failed and has not run to its end.
    pub fn finish(self) -> Result<Vec<Value>, ResultError> {
        let Self {
            steps,
            at,
            yields,
            failed,
            ..
        } = self;

        if let Some(error) = failed {
            return Err(error);
        }

        assert!(
            at >= steps.len(),
            "expected a graph run to its end before it is finished"
        );

        Ok(yields
            .into_iter()
            .map(|input| resolve(input, &steps))
            .collect())
    }
}
