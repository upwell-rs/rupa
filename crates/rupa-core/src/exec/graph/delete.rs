//! Deleting the children of a row that are not in its list.

use std::collections::HashSet;

use crate::builder::and_filter;
use crate::column::{ColumnMeta, column_named};
use crate::entity::Relation;
use crate::error::{ResultError, RowError};
use crate::ir::{self, ColumnRef, ExprNode, FromClause, Select, Statement, TableRef, UnOp};
use crate::model::{Key, one_of, params};
use crate::row::RowCursor;

use super::columns::{all_equal, linked, resolve_all, select_from};
use super::kept::{Kept, first};
use super::keys::Link;
use super::op::{Answer, Running, Step};

/// Deletes the rows a list was loaded from that the list no longer has.
///
/// One `DELETE .. NOT IN (<the list>)`, with one more `NOT` for the rows
/// kept by other columns, so that the database compares the keys. Two cases
/// take more statements: a list too long for one statement, and one loaded
/// with joins, which a `DELETE` has none of. Then the keys to keep and the
/// keys that were loaded are read first, both as the database
/// stores them, and the difference is deleted.
#[derive(Debug)]
pub(super) struct Delete {
    table: TableRef,
    key: Vec<&'static ColumnMeta>,
    loaded: Option<Select>,
    links: Vec<Link>,
    kept: Vec<Kept>,
    stored: HashSet<Key>,
    stage: Stage,
}

/// What a [`Delete`] runs next.
#[derive(Debug)]
enum Stage {
    /// Nothing ran yet.
    Start,
    /// Reads the stored keys of the listed rows, some at a time.
    ReadKept,
    /// Reads the keys of the rows that were loaded.
    ReadLoaded,
    /// Deletes the rows with these keys, some at a time.
    Missing(Vec<Key>),
    /// Nothing is left to do.
    Done,
}

impl Delete {
    /// Deletes the rows of `E` that `loaded` selects and that have the
    /// values of `links`, except those of `kept`.
    pub(super) fn new<E: Relation>(loaded: Select, links: Vec<Link>, kept: Vec<Kept>) -> Self {
        let key = E::ID_COLUMNS
            .iter()
            .map(|id| column_named(E::COLUMNS, id).expect("a key column is a column of its table"))
            .collect();

        Self {
            table: E::TABLE,
            key,
            stage: match kept.iter().any(Kept::is_everything) {
                true => Stage::Done,
                false => Stage::Start,
            },
            loaded: Some(loaded),
            links,
            kept,
            stored: HashSet::new(),
        }
    }

    /// Whether it deletes rows of `table`.
    pub(super) fn deletes(&self, table: TableRef) -> bool {
        self.table == table
    }

    /// The next statement; `None` when nothing is left to delete.
    pub(super) fn start(&mut self, earlier: &[Step], max_params: usize) -> Option<Running> {
        let linked = linked(&self.links).collect();
        let mut filter = Some(all_equal(resolve_all(linked, earlier)));
        let bound = self.links.len();

        if let Stage::Start = self.stage {
            self.kept.retain(|kept| kept.is_any(earlier));

            if self.fits_one_statement(max_params) {
                return Some(self.delete_at_once(filter, earlier, max_params));
            }

            self.stage = self.after_kept();
        }

        match &mut self.stage {
            Stage::Start | Stage::Done => None,
            Stage::ReadKept => {
                let kept = self.kept.last_mut().expect("some keys are not read yet");

                and_filter(&mut filter, kept.condition(earlier, max_params, bound));

                if kept.is_taken() {
                    self.kept.pop();
                }

                Some(self.read_keys(select_from(self.table, Vec::new(), filter)))
            }
            Stage::ReadLoaded => {
                let mut loaded = self.take_loaded();

                if let Some(declared) = loaded.filter.take() {
                    and_filter(&mut filter, declared);
                }

                loaded.filter = filter;
                loaded.order_by.clear();

                Some(self.read_keys(loaded))
            }
            Stage::Missing(missing) => {
                let columns: Vec<_> = self.key.iter().map(|column| column.name).collect();
                let some = first(missing, max_params, bound, columns.len());

                and_filter(&mut filter, one_of(&columns, some));

                Some(self.delete(filter))
            }
        }
    }

    /// Whether one `DELETE` can name the rows that were loaded and every key
    /// to keep.
    fn fits_one_statement(&self, max_params: usize) -> bool {
        let is_one_table = |loaded: &Select| {
            let kept: usize = self.kept.iter().map(Kept::params).sum();

            matches!(loaded.from, FromClause::Table(_))
                && self.links.len() + params(loaded) + kept <= max_params
        };

        self.loaded.as_ref().is_some_and(is_one_table)
    }

    /// Deletes every row to delete among those `filter` finds.
    fn delete_at_once(
        &mut self,
        mut filter: Option<ExprNode>,
        earlier: &[Step],
        max_params: usize,
    ) -> Running {
        self.stage = Stage::Done;

        if let Some(declared) = self.take_loaded().filter {
            and_filter(&mut filter, declared);
        }

        for mut kept in self.kept.drain(..) {
            let kept = kept.condition(earlier, max_params, 0);

            and_filter(&mut filter, ExprNode::Unary(UnOp::Not, Box::new(kept)));
        }

        self.delete(filter)
    }

    /// The select of the rows that were loaded, for the one statement that
    /// needs it.
    fn take_loaded(&mut self) -> Select {
        self.loaded.take().expect("the loaded rows are read once")
    }

    /// What follows once some of the listed keys were read, or none yet.
    fn after_kept(&self) -> Stage {
        match self.kept.is_empty() {
            true => Stage::ReadLoaded,
            false => Stage::ReadKept,
        }
    }

    fn delete(&self, filter: Option<ExprNode>) -> Running {
        Running {
            statement: Statement::Delete(ir::Delete {
                table: self.table,
                filter,
            }),
            answer: Answer::Count,
            read: None,
        }
    }

    /// Reads the keys of the rows `select` finds.
    fn read_keys(&self, select: Select) -> Running {
        let key = self.key.iter();

        Running {
            statement: Statement::Select(Select {
                projection: key
                    .map(|column| ExprNode::Column(ColumnRef::new(column.name)))
                    .collect(),
                ..select
            }),
            answer: Answer::Rows,
            read: None,
        }
    }

    /// Takes the keys a statement read.
    pub(super) fn read(
        &mut self,
        cursor: &mut dyn RowCursor<Error = RowError>,
    ) -> Result<(), ResultError> {
        let mut found = Vec::new();

        while let Some(row) = cursor.next_row() {
            let row = row?;
            let key: Result<_, _> = self
                .key
                .iter()
                .enumerate()
                .map(|(at, column)| row.get(at, column.sql_type))
                .collect();

            found.push(Key(key?));
        }

        self.stage = match self.stage {
            Stage::ReadKept => {
                self.stored.extend(found);
                self.after_kept()
            }
            _ => {
                found.retain(|key| !self.stored.contains(key));

                Stage::Missing(found)
            }
        };

        Ok(())
    }

    /// Whether every row to delete is deleted.
    pub(super) fn is_done(&self) -> bool {
        match &self.stage {
            Stage::Missing(missing) => missing.is_empty(),
            Stage::Done => true,
            Stage::Start | Stage::ReadKept | Stage::ReadLoaded => false,
        }
    }
}
