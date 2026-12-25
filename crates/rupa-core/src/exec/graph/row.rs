//! The row an operation writes: its statements, and what is read back.

use std::mem;

use crate::column::{ColumnMeta, Generated, column_named};
use crate::entity::Relation;
use crate::error::{ResultError, RowError, WriteError};
use crate::ir::{ColumnRef, ExprNode, Insert, Statement, TableRef, Update};
use crate::row::RowCursor;
use crate::value::{Value, ValueRef};

use super::columns::{Columns, all_equal, is_linked, linked, resolve_all, select_from, unlinked};
use super::identity;
use super::keys::{Input, Link, NodeId, StoredColumn};
use super::op::{Answer, Fate, ReadBack, Running, Step};

/// A row to write, and what is read back from it.
#[derive(Debug)]
pub(super) struct Row {
    table: TableRef,
    columns: &'static [ColumnMeta],
    key: &'static [&'static str],
    write: RowWrite,
    wanted: Vec<&'static ColumnMeta>,
    found: Vec<Value>,
    may_miss: bool,
    fate: Option<Fate>,
}

/// How a [`Row`] is written.
#[derive(Debug)]
enum RowWrite {
    /// Inserts a row of these values.
    Insert(Columns),
    /// Sets columns of the one row with the values of `filter`: its key and
    /// its links.
    Update { set: Columns, filter: Columns },
}

impl Row {
    /// Inserts a row of `E` with `values`, and with those of `links` in
    /// place of its own.
    pub(super) fn insert<'v, E: Relation>(
        values: impl IntoIterator<Item = (&'static str, ValueRef<'v>)>,
        links: &[Link],
    ) -> Self {
        let mut values = unlinked(values, links);

        values.extend(linked(links));

        Self::new::<E>(RowWrite::Insert(values))
    }

    /// Inserts a row of `E` with `values`, which are not borrowed.
    pub(super) fn insert_owned<E: Relation>(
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
    pub(super) fn update<'v, E: Relation>(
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
    pub(super) fn referring(&self, links: &[Link]) -> Self {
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

    /// Lets an update find no row, which is no error then.
    pub(super) fn allow_missing(&mut self) {
        self.may_miss = true;
    }

    /// What became of the row; `None` before it is written.
    pub(super) fn fate(&self) -> Option<Fate> {
        self.fate
    }

    /// Takes the table and the values of a new row that nothing is read back
    /// from; `None` for any other row.
    pub(super) fn take_unread_insert(&mut self) -> Option<(TableRef, Columns)> {
        match &mut self.write {
            RowWrite::Insert(values) if self.wanted.is_empty() => {
                Some((self.table, mem::take(values)))
            }
            _ => None,
        }
    }

    /// The value of `column`, where `node` is this row: the one it is
    /// written with, if the database stores that one, or else a reference to
    /// the one read back.
    pub(super) fn column(&mut self, node: NodeId, column: &str) -> Input {
        if let Some(value) = self.known(column) {
            return value.clone();
        }

        self.stored(node, column)
    }

    /// The value of `column` as the database stored it, where `node` is this
    /// row: a reference to the one read back, whatever it is written with.
    pub(super) fn stored(&mut self, node: NodeId, column: &str) -> Input {
        let known = self.wanted.iter().position(|wanted| wanted.name == column);
        let at = known.unwrap_or_else(|| {
            let meta = column_named(self.columns, column)
                .expect("a graph reads the columns of its rows' tables");

            self.wanted.push(meta);

            self.wanted.len() - 1
        });

        Input::Stored(StoredColumn { node, at })
    }

    /// The value read back at position `at` of the wanted columns.
    pub(super) fn found(&self, at: usize) -> Option<&Value> {
        self.found.get(at)
    }

    /// The value the row is written with in `column`, if it is, and if that
    /// is what the database stores: a new row may get another one in an
    /// [identity column](identity).
    fn known(&self, column: &str) -> Option<&Input> {
        let inserts = matches!(self.write, RowWrite::Insert(_));
        let (written, matched): (&[_], &[_]) = match &self.write {
            RowWrite::Insert(values) => (values, &[]),
            RowWrite::Update { set, filter } => (set, filter),
        };

        matched
            .iter()
            .chain(written)
            .find(|(name, _)| *name == column)
            .map(|(_, value)| value)
            .filter(|value| {
                !(inserts && self.is_identity(column) && identity::may_be_replaced(value))
            })
    }

    /// Refuses a row whose wanted columns `back` can't read: a `SELECT`
    /// finds a new row by a key the row supplies or an identity key.
    pub(super) fn ensure_readable(&self, back: ReadBack) -> Result<(), WriteError> {
        let by_key = matches!(self.write, RowWrite::Insert(_)) && back == ReadBack::Select;
        let findable = |column: &&str| self.known(column).is_some() || self.is_identity(column);

        if self.wanted.is_empty() || !by_key {
            return Ok(());
        }

        match !self.key.is_empty() && self.key.iter().all(findable) {
            true => Ok(()),
            false => Err(WriteError::KeyNotReturned { table: self.table }),
        }
    }

    /// Whether `column` is an identity column.
    fn is_identity(&self, column: &str) -> bool {
        column_named(self.columns, column)
            .is_some_and(|meta| meta.generated == Some(Generated::Identity))
    }

    /// Whether writing the row takes a single statement.
    pub(super) fn is_one_statement(&self, back: ReadBack) -> bool {
        match &self.write {
            RowWrite::Insert(_) => self.wanted.is_empty() || back == ReadBack::Returning,
            RowWrite::Update { set, .. } => self.wanted.is_empty() || set.is_empty(),
        }
    }

    /// The row's first statement, with its values moved in. An update that
    /// sets nothing reads the row instead, so that a missing one is noticed.
    pub(super) fn start(&mut self, earlier: &[Step], back: ReadBack) -> Running {
        let wants = !self.wanted.is_empty();

        match &mut self.write {
            RowWrite::Insert(values) => {
                let mut values = resolve_all(mem::take(values), earlier);
                let returns = wants && back == ReadBack::Returning;
                let read = (wants && !returns).then(|| self.select(self.stored_key(&mut values)));
                let (columns, row) = values.into_iter().unzip();

                Running {
                    statement: Statement::Insert(Insert {
                        table: self.table,
                        columns,
                        rows: vec![row],
                        returning: returns.then(|| self.projection().collect()),
                        on_conflict: None,
                    }),
                    answer: match returns {
                        true => Answer::Row,
                        false => Answer::Count,
                    },
                    read,
                }
            }
            RowWrite::Update { set, filter } => {
                let set = resolve_all(mem::take(set), earlier);
                let filter = resolve_all(mem::take(filter), earlier);

                if set.is_empty() {
                    return Running {
                        statement: self.select(filter),
                        answer: Answer::Row,
                        read: None,
                    };
                }

                let read = wants.then(|| self.select(filter.clone()));

                Running {
                    statement: Statement::Update(Update {
                        table: self.table,
                        set,
                        filter: Some(all_equal(filter)),
                    }),
                    answer: Answer::Count,
                    read,
                }
            }
        }
    }

    /// The key of the row inserted with `values`: what each key column is
    /// supplied with, except that in an identity column the connection's last
    /// generated value stands for one that is not supplied or may be
    /// replaced. [`ensure_readable`](Self::ensure_readable) leaves no other
    /// column without a value. See [`identity`] for what it changes in
    /// `values`.
    fn stored_key(&self, values: &mut [(&'static str, ExprNode)]) -> Vec<(&'static str, ExprNode)> {
        self.key
            .iter()
            .map(|column| {
                let supplied = values
                    .iter_mut()
                    .find(|(name, _)| name == column)
                    .map(|(_, value)| value);

                let id = match self.is_identity(column) {
                    true => identity::stored_id(supplied),
                    false => supplied
                        .expect("a key column that is not an identity has a value")
                        .clone(),
                };

                (*column, id)
            })
            .collect()
    }

    /// Reads the row with the values of `filter`.
    fn select(&self, filter: Vec<(&'static str, ExprNode)>) -> Statement {
        Statement::Select(select_from(
            self.table,
            self.projection().map(ExprNode::Column).collect(),
            Some(all_equal(filter)),
        ))
    }

    /// The wanted columns, or the key where a statement only looks for the
    /// row.
    fn projection(&self) -> impl Iterator<Item = ColumnRef> {
        let key = match self.wanted.is_empty() {
            true => self.key,
            false => &[],
        };

        self.wanted
            .iter()
            .map(|column| column.name)
            .chain(key.iter().copied())
            .map(ColumnRef::new)
    }

    /// Whether it updates a row of `table`.
    pub(super) fn updates(&self, table: TableRef) -> bool {
        self.table == table && matches!(self.write, RowWrite::Update { .. })
    }

    /// Checks that a statement wrote one row, or none where that is allowed.
    pub(super) fn count(&mut self, written: u64) -> Result<(), ResultError> {
        match written {
            0 => self.miss(),
            1 => {
                self.fate = Some(Fate::Written);

                Ok(())
            }
            _ => Err(ResultError::TooManyRows),
        }
    }

    /// Notes that an update found no row, which is an error unless
    /// [allowed](Self::allow_missing).
    fn miss(&mut self) -> Result<(), ResultError> {
        if !self.may_miss {
            return Err(WriteError::NotFound { table: self.table }.into());
        }

        self.fate = Some(Fate::Missing);

        Ok(())
    }

    /// Keeps the wanted columns of the one row `cursor` has.
    pub(super) fn read(
        &mut self,
        cursor: &mut dyn RowCursor<Error = RowError>,
    ) -> Result<(), ResultError> {
        let table = self.table;
        let not_returned = || ResultError::from(WriteError::KeyNotReturned { table });
        let Some(row) = cursor.next_row() else {
            return match self.write {
                RowWrite::Insert(_) => Err(not_returned()),
                RowWrite::Update { .. } => self.miss(),
            };
        };
        let row = row?;

        for (at, column) in self.wanted.iter().enumerate() {
            let value = row.get(at, column.sql_type)?;

            if value.is_null() && self.key.contains(&column.name) {
                return Err(not_returned());
            }

            self.found.push(value);
        }

        self.fate = Some(Fate::Written);

        match cursor.next_row() {
            None => Ok(()),
            Some(_) => Err(ResultError::TooManyRows),
        }
    }
}
