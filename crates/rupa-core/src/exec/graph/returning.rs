//! `.returning_model()`: the models of a write read back by their keys, with
//! their joined and `#[loaded]` rows, before the write is committed.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::mem;

use super::finish::in_rows;
use super::script::ReadBack;
use super::{Graph, InsertOf, UpdateOf, Write};
use crate::dialect::DialectId;
use crate::entity::{Entity, Relation};
use crate::error::{ResultError, WriteError};
use crate::exec::{Outcome, Pending, Step};
use crate::ir::{Select, Statement};
use crate::model::{Key, KeyedRows, NestedInsert, NestedUpdate, Part, chunk_len, params};
use crate::query::{Expect, Query};
use crate::value::Value;

impl<E: Entity, M: NestedInsert<E>, R> Write<R, InsertOf<E, M>> {
    /// Returns the whole model as it is stored after the write, read back by
    /// its key, with its joined and `#[loaded]` rows: one model for
    /// `.value(..)`, and a `Vec` in the order given for `.values(..)`.
    ///
    /// It is read in the transaction of the write, before the commit, so a
    /// read that fails undoes the write. What the database makes, such as
    /// keys, defaults and the changes of triggers, is in it. So is what the
    /// model reads but does not write, and a `#[loaded]` field holds the rows
    /// that its `filter`, `order_by` and `limit` select, which need not be
    /// those that were written.
    ///
    /// A model that its own joins leave out, such as one whose `inner_join`
    /// finds no row, can't be read back: [`WriteError::NotReadBack`]. Nor can
    /// one whose supplied key the database changed as it stored the row, where
    /// it does not say so: MySQL never does, and SQLite's `RETURNING` leaves
    /// out what triggers change.
    ///
    /// The key must be known: MySQL refuses one that a default or trigger
    /// generates with [`WriteError::KeyNotReturned`], before anything is
    /// sent. For the columns of the models' own rows alone,
    /// [`returning_one`](Self::returning_one) and
    /// [`returning_all`](Self::returning_all) take no other statement where
    /// the dialect has `RETURNING`.
    pub fn returning_model<K>(self) -> Write<R::Models>
    where
        M: Part<Base = E> + Send,
        R: Inserted<E, M, K>,
    {
        self.reading_back()
    }
}

impl<E: Relation, M: NestedUpdate<E> + Part<Base = E> + Send> Write<(), UpdateOf<E, M>> {
    /// Returns the whole model as it is stored after the write, read back by
    /// its key, with its joined and `#[loaded]` rows. It is read in the
    /// transaction of the write, before the commit, so a read that fails
    /// undoes the write.
    ///
    /// It holds what the database changed, the keys of new rows, and what the
    /// model reads but does not write. Stored rows that a list kept are in it
    /// too, if its `filter` and `limit` select them.
    ///
    /// A row that does not exist is still [`WriteError::NotFound`]. A model
    /// that its own joins leave out, such as one whose `inner_join` finds no
    /// row, or whose key a trigger changed, can't be read back:
    /// [`WriteError::NotReadBack`].
    pub fn returning_model(self) -> Write<M> {
        self.reading_back()
    }
}

impl<R, W> Write<R, W> {
    /// The write, which then reads the models of its roots back into a `T`.
    pub(crate) fn reading_back<M: Part + Send, T: OfModels<M>>(self) -> Write<T> {
        Write::reading(
            self.graph,
            Graph::yield_read_keys::<M::Base>,
            |keys, dialect| Box::new(ReadModels::<M>::new(keys, dialect)),
        )
    }
}

/// The id or ids that an insert of models `M` into `E` gives back, as what it
/// gives with [`returning_model`](Write::returning_model). `K` tells
/// [`One`] from [`Many`] and is inferred. Not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{M}` can't be read back as a whole by this insert into `{E}`",
    note = "`.returning_model()` goes right after `.value(..)` or `.values(..)`"
)]
pub trait Inserted<E, M, K> {
    /// `M`, or a `Vec` of it.
    type Models: OfModels<M>;
}

/// An [`Inserted`] insert of one model.
#[doc(hidden)]
#[derive(Debug)]
#[non_exhaustive]
pub enum One {}

/// An [`Inserted`] insert of any number of models.
#[doc(hidden)]
#[derive(Debug)]
#[non_exhaustive]
pub enum Many {}

impl<E: Entity, M: Part> Inserted<E, M, One> for E::Id {
    type Models = M;
}

impl<E: Entity, M: Part> Inserted<E, M, Many> for Vec<E::Id> {
    type Models = Vec<M>;
}

/// What the models `M` of a write are given back as. Not public API.
#[doc(hidden)]
pub trait OfModels<M>: Sized {
    /// The models, one per root of the write.
    fn of(models: Vec<M>) -> Result<Self, ResultError>;
}

impl<M: Part> OfModels<M> for M {
    fn of(mut models: Vec<M>) -> Result<M, ResultError> {
        models.pop().ok_or(ResultError::NotFound)
    }
}

impl<M: Part> OfModels<M> for Vec<M> {
    fn of(models: Vec<M>) -> Result<Self, ResultError> {
        Ok(models)
    }
}

/// The queries that read models `M` back by `keys`, as many keys in each as
/// one statement can bind, with the statements of their `#[loaded]` fields.
/// The query of the last keys takes the select.
pub(super) struct ReadModels<M: Part> {
    keys: Vec<Key>,
    asked: usize,
    chunk: usize,
    select: Option<Select>,
    dialect: DialectId,
    reading: Reading<M>,
    found: KeyedRows<M>,
}

/// The query of [`ReadModels`] that runs.
enum Reading<M: Part> {
    /// Its rows are to be read.
    Rows(Box<Query<KeyedRows<M>>>),
    /// The `#[loaded]` fields of its rows are.
    Loads(Pending<KeyedRows<M>>),
    /// Every key was asked for.
    Done,
}

impl<M: Part> ReadModels<M> {
    /// Reads the models of `keys`, the key values of one after the other.
    pub(super) fn new(keys: Vec<Value>, dialect: DialectId) -> Self {
        let width = M::Base::ID_COLUMNS.len();
        let select = KeyedRows::<M>::select();
        let mut models = Self {
            keys: in_rows(keys, width).into_iter().map(Key).collect(),
            asked: 0,
            chunk: chunk_len(dialect.max_params(), params(&select), width),
            select: Some(select),
            dialect,
            reading: Reading::Done,
            found: KeyedRows::default(),
        };

        models.ask();

        models
    }

    /// Goes on to the next query, if there are keys left to ask for.
    fn ask(&mut self) {
        let count = self.keys.len();
        let end = count.min(self.asked + self.chunk);
        let keys = &self.keys[self.asked..end];

        if keys.is_empty() {
            self.reading = Reading::Done;

            return;
        }

        let select = match end == count {
            true => self.select.take(),
            false => self.select.clone(),
        };
        let select = select.expect("the select is there until the last keys are asked for");
        let query = KeyedRows::query(select, keys).in_dialect(self.dialect);

        self.reading = Reading::Rows(Box::new(query));
        self.asked = end;
    }
}

impl<M: Part + Send, T: OfModels<M>> ReadBack<T> for ReadModels<M> {
    fn next(&self) -> Option<(&Statement, Expect)> {
        match &self.reading {
            Reading::Rows(query) => Some((query.statement(), query.expect())),
            Reading::Loads(pending) => Some((pending.statement(), pending.expect())),
            Reading::Done => None,
        }
    }

    fn feed(&mut self, outcome: Outcome) -> Result<(), ResultError> {
        let step = match mem::replace(&mut self.reading, Reading::Done) {
            Reading::Rows(query) => query.finish(outcome)?,
            Reading::Loads(pending) => pending.resume(outcome)?,
            Reading::Done => panic!("expected a statement from `next` for the outcome to answer"),
        };

        match step {
            Step::Then(pending) => self.reading = Reading::Loads(pending),
            Step::Done(rows) => {
                self.found.append(rows);
                self.ask();
            }
        }

        Ok(())
    }

    /// The one row of a single key is that model, however the database
    /// compared the key. Several rows are told apart by the keys they hold.
    fn finish(self: Box<Self>) -> Result<T, ResultError> {
        let Self { keys, found, .. } = *self;
        let not_read = || {
            ResultError::from(WriteError::NotReadBack {
                table: M::Base::TABLE,
            })
        };

        match found.rows.len().cmp(&keys.len()) {
            Ordering::Less => return Err(not_read()),
            Ordering::Greater => return Err(ResultError::TooManyRows),
            Ordering::Equal if keys.len() == 1 => return T::of(found.rows),
            Ordering::Equal => {}
        }

        let mut rows: HashMap<Key, M> = found.keys.into_iter().zip(found.rows).collect();
        let models: Option<Vec<M>> = keys.iter().map(|key| rows.remove(key)).collect();

        T::of(models.ok_or_else(not_read)?)
    }
}
