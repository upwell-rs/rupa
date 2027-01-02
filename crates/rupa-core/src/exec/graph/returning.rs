//! `.returning_model()`: the models of a write read back by their keys, with
//! their joined and `#[loaded]` rows, before the write is committed.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
use std::mem;

use super::script::ReadBack;
use super::{Graph, InsertOf, UpdateOf, Write};
use crate::arity::{Arity, in_rows};
use crate::dialect::DialectId;
use crate::entity::{Entity, Relation};
use crate::error::{ResultError, WriteError};
use crate::exec::{Outcome, Pending, Step};
use crate::ir::{Select, Statement};
use crate::model::{Key, KeyedRows, NestedInsert, NestedUpdate, Part, chunk_len, params};
use crate::query::{Expect, Query};
use crate::value::Value;

impl<E, M, N: Arity, R> Write<R, InsertOf<E, M, N>>
where
    E: Entity,
    M: NestedInsert<E> + Part<Base = E> + Send,
{
    /// Returns the whole model as it is stored after the write, read back by
    /// its key, with its joined and `#[loaded]` rows, or a `Vec` of several in
    /// the order given.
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
    pub fn returning_model(self) -> Write<N::Of<M>> {
        self.reading_back::<M, N>()
    }
}

impl<E, M, N: Arity> Write<(), UpdateOf<E, M, N>>
where
    E: Relation,
    M: NestedUpdate<E> + Part<Base = E> + Send,
{
    /// Returns the whole model as it is stored after the write, read back by
    /// its key, with its joined and `#[loaded]` rows, or a `Vec` of several
    /// in the order given. It is read in the transaction of the write, before
    /// the commit, so a read that fails undoes the write.
    ///
    /// It holds what the database changed, the keys of new rows, and what the
    /// model reads but does not write. Stored rows that a list kept are in it
    /// too, if its `filter` and `limit` select them.
    ///
    /// A row that does not exist is still [`WriteError::NotFound`]. A model
    /// that its own joins leave out, such as one whose `inner_join` finds no
    /// row, or whose key a trigger changed, can't be read back:
    /// [`WriteError::NotReadBack`]. Several models of which two or more name
    /// the same row are [`WriteError::SameRow`].
    pub fn returning_model(self) -> Write<N::Of<M>> {
        self.reading_back::<M, N>()
    }
}

impl<R, W> Write<R, W> {
    /// The write, which then reads the models of its roots back.
    pub(crate) fn reading_back<M: Part + Send, N: Arity>(self) -> Write<N::Of<M>> {
        Write::reading(
            self.graph,
            Graph::yield_read_keys::<M::Base>,
            |keys, dialect| Box::new(ReadModels::<M, N>::new(keys, dialect)),
        )
    }
}

/// The queries that read models `M` back by `keys`, as many keys in each as
/// one statement can bind, with the statements of their `#[loaded]` fields.
/// The query of the last keys takes the select.
pub(super) struct ReadModels<M: Part, N> {
    keys: Vec<Key>,
    asked: usize,
    chunk: usize,
    select: Option<Select>,
    dialect: DialectId,
    reading: Reading<M>,
    found: KeyedRows<M>,
    _n: PhantomData<fn() -> N>,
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

impl<M: Part, N> ReadModels<M, N> {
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
            _n: PhantomData,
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

impl<M: Part + Send, N: Arity> ReadBack<N::Of<M>> for ReadModels<M, N> {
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
    fn finish(self: Box<Self>) -> Result<N::Of<M>, ResultError> {
        let Self { keys, found, .. } = *self;
        let unread = || {
            let table = M::Base::TABLE;
            let mut seen = HashSet::with_capacity(keys.len());

            ResultError::from(match keys.iter().all(|key| seen.insert(key)) {
                true => WriteError::NotReadBack { table },
                false => WriteError::SameRow { table },
            })
        };

        match found.rows.len().cmp(&keys.len()) {
            Ordering::Less => return Err(unread()),
            Ordering::Greater => return Err(ResultError::TooManyRows),
            Ordering::Equal if keys.len() == 1 => return N::of(found.rows),
            Ordering::Equal => {}
        }

        let mut rows: HashMap<Key, M> = found.keys.into_iter().zip(found.rows).collect();
        let models: Option<Vec<M>> = keys.iter().map(|key| rows.remove(key)).collect();

        N::of(models.ok_or_else(unread)?)
    }
}
