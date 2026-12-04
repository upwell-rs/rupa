//! Tables and the row scopes expressions are evaluated in.

use std::collections::HashMap;

use rupa_core::column::ColumnMeta;
use rupa_core::ir::{ColumnRef, ConflictTarget, FromClause, SourceId, Statement, TableRef};
use rupa_core::{ConflictError, Value};

use crate::MemoryError;
use crate::eval::Scope;
use crate::store::Store;

#[derive(Debug, Clone)]
pub(crate) struct Table {
    pub(crate) columns: Vec<ColumnMeta>,
    pub(crate) key: Vec<usize>,
    /// Unique keys besides the primary key: the constraint name, if any, and
    /// the column indexes.
    pub(crate) uniques: Vec<(Option<&'static str>, Vec<usize>)>,
    /// Foreign keys the table's rows must satisfy.
    pub(crate) references: Vec<ForeignKey>,
    pub(crate) rows: Vec<Vec<Value>>,
    /// Last value handed out per generated integer column (identity semantics).
    pub(crate) sequences: HashMap<usize, i64>,
}

/// A foreign key: the referencing columns of a table, paired in order with
/// the referenced columns of `table`.
#[derive(Debug, Clone)]
pub(crate) struct ForeignKey {
    pub(crate) columns: Vec<usize>,
    pub(crate) table: TableRef,
    pub(crate) referenced: Vec<usize>,
}

impl ForeignKey {
    /// Whether `parent` holds the row `row` references. A key with a `NULL`
    /// in it references nothing, as in SQL.
    pub(crate) fn holds(&self, parent: &Table, row: &[Value]) -> bool {
        self.columns.iter().any(|&c| row[c].is_null())
            || parent.rows.iter().any(|p| {
                self.columns
                    .iter()
                    .zip(&self.referenced)
                    .all(|(&c, &r)| p[r] == row[c])
            })
    }
}

impl Table {
    pub(crate) fn index(&self, name: &'static str) -> Result<usize, MemoryError> {
        self.columns
            .iter()
            .position(|c| c.name == name)
            .ok_or(MemoryError::NoSuchColumn(name))
    }

    /// Validates `row` against NOT NULL, the primary key and the unique
    /// keys; `skip` is the row's own index when it is already in the table.
    pub(crate) fn check(
        &self,
        name: TableRef,
        row: &[Value],
        skip: Option<usize>,
    ) -> Result<(), MemoryError> {
        self.check_not_null(row)?;

        let keys = std::iter::once(&self.key)
            .filter(|k| !k.is_empty())
            .chain(self.uniques.iter().map(|(_, k)| k));
        for key in keys {
            if self.holders(key, row).any(|i| Some(i) != skip) {
                return Err(MemoryError::DuplicateKey(name));
            }
        }

        Ok(())
    }

    /// Validates `row` against NOT NULL alone, as PostgreSQL checks a row
    /// an upsert proposes before it looks for a conflict.
    pub(crate) fn check_not_null(&self, row: &[Value]) -> Result<(), MemoryError> {
        for (meta, v) in self.columns.iter().zip(row) {
            if v.is_null() && !meta.nullable {
                return Err(MemoryError::NotNull(meta.name));
            }
        }

        Ok(())
    }

    /// The rows that hold `row`'s values of `key`. A key with a `NULL` in it
    /// matches nothing, as in SQL.
    pub(crate) fn holders<'s>(
        &'s self,
        key: &'s [usize],
        row: &'s [Value],
    ) -> impl Iterator<Item = usize> + 's {
        let null = key.iter().any(|&i| row[i].is_null());

        self.rows
            .iter()
            .enumerate()
            .filter(move |(_, r)| !null && key.iter().all(|&i| r[i] == row[i]))
            .map(|(i, _)| i)
    }

    /// The key an upsert's target names: the primary key or a unique key
    /// with exactly those columns, or the unique key of that name.
    pub(crate) fn conflict_key(&self, target: &ConflictTarget) -> Result<Vec<usize>, MemoryError> {
        let found = match target {
            ConflictTarget::Columns(columns) => {
                let wanted = columns
                    .iter()
                    .map(|c| self.index(c))
                    .collect::<Result<Vec<_>, _>>()?;
                let same = |key: &[usize]| {
                    key.len() == wanted.len() && key.iter().all(|i| wanted.contains(i))
                };

                std::iter::once(&self.key)
                    .chain(self.uniques.iter().map(|(_, k)| k))
                    .find(|k| !k.is_empty() && same(k))
            }
            ConflictTarget::Constraint(name) => self
                .uniques
                .iter()
                .find(|(n, _)| *n == Some(*name))
                .map(|(_, k)| k),
        };

        found.cloned().ok_or(ConflictError::UnknownTarget.into())
    }
}

/// The scope of an upsert's update: the existing row, and the proposed one
/// as `excluded(..)`.
pub(crate) struct ConflictScope<'a> {
    pub(crate) existing: RowScope<'a>,
    pub(crate) proposed: &'a [Value],
}

impl Scope for ConflictScope<'_> {
    fn column(&self, col: ColumnRef) -> Result<Value, MemoryError> {
        self.existing.column(col)
    }

    fn excluded(&self, column: &'static str) -> Result<Value, MemoryError> {
        Ok(self.proposed[self.existing.table.index(column)?].clone())
    }

    fn subquery(&self, query: &Statement) -> Result<Vec<Vec<Value>>, MemoryError> {
        self.existing.subquery(query)
    }
}

/// A row of the target table of an update, a delete or an upsert, read
/// with the store its subqueries run against.
pub(crate) struct RowScope<'a> {
    pub(crate) store: &'a Store,
    pub(crate) table: &'a Table,
    pub(crate) row: &'a [Value],
}

impl Scope for RowScope<'_> {
    fn column(&self, col: ColumnRef) -> Result<Value, MemoryError> {
        if col.source != SourceId(0) || col.depth > 0 {
            return Err(MemoryError::NoSuchSource(col.source));
        }

        Ok(self.row[self.table.index(col.name)?].clone())
    }

    fn subquery(&self, query: &Statement) -> Result<Vec<Vec<Value>>, MemoryError> {
        self.store.query_rows(query, self)
    }
}

/// One row of a select's sources: a row per source, `None` where a left
/// join found no match.
pub(crate) type JoinedRow<'a> = Vec<Option<&'a Vec<Value>>>;

/// The tables a select reads, by source, the store its subqueries run
/// against, and the row of the statement it is nested in, if it is a
/// subquery: what its columns of an enclosing statement read.
pub(crate) struct Sources<'a>(
    pub(crate) Vec<&'a Table>,
    pub(crate) &'a Store,
    pub(crate) Option<&'a dyn Scope>,
);

impl<'a> Sources<'a> {
    pub(crate) fn new(
        db: &'a Store,
        from: &FromClause,
        outer: Option<&'a dyn Scope>,
    ) -> Result<Self, MemoryError> {
        let tables = match from {
            FromClause::Table(t) => vec![db.table(*t)?],
            FromClause::Join { base, joins } => std::iter::once(*base)
                .chain(joins.iter().map(|j| j.table))
                .map(|t| db.table(t))
                .collect::<Result<_, _>>()?,
        };
        Ok(Self(tables, db, outer))
    }

    /// Where `col` lives: its source and its index in that source's rows.
    pub(crate) fn locate(&self, col: ColumnRef) -> Result<(usize, usize), MemoryError> {
        let source = usize::from(col.source.0);
        let table = self
            .0
            .get(source)
            .ok_or(MemoryError::NoSuchSource(col.source))?;
        Ok((source, table.index(col.name)?))
    }

    /// `col` of `row`; typed `NULL` for a source a left join left unmatched.
    /// While a join's `ON` is evaluated, `row` holds only the sources joined so
    /// far, so a later source is `NoSuchSource` too. A column of an
    /// enclosing statement is read from that statement's row.
    pub(crate) fn value(
        &self,
        row: &[Option<&Vec<Value>>],
        col: ColumnRef,
    ) -> Result<Value, MemoryError> {
        if col.depth > 0 {
            return match self.2 {
                Some(outer) => outer.column(col.inward()),
                None => Err(MemoryError::NoSuchSource(col.source)),
            };
        }

        let (source, index) = self.locate(col)?;
        match row.get(source) {
            None => Err(MemoryError::NoSuchSource(col.source)),
            Some(Some(r)) => Ok(r[index].clone()),
            Some(None) => Ok(Value::Null(self.0[source].columns[index].sql_type)),
        }
    }
}

pub(crate) struct JoinScope<'s, 'a> {
    pub(crate) sources: &'s Sources<'a>,
    pub(crate) row: &'s [Option<&'a Vec<Value>>],
}

impl Scope for JoinScope<'_, '_> {
    fn column(&self, col: ColumnRef) -> Result<Value, MemoryError> {
        self.sources.value(self.row, col)
    }

    fn subquery(&self, query: &Statement) -> Result<Vec<Vec<Value>>, MemoryError> {
        self.sources.1.query_rows(query, self)
    }
}

/// Scope for expressions evaluated without a row (`LIMIT`, `OFFSET`).
pub(crate) struct NoRow;

impl Scope for NoRow {
    fn column(&self, col: ColumnRef) -> Result<Value, MemoryError> {
        Err(MemoryError::NoSuchColumn(col.name))
    }
}
