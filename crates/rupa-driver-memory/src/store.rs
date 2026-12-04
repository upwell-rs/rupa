//! The database's state: tables, transaction snapshots, and the evaluation
//! of statements against them.

use std::collections::HashMap;

use rupa_core::column::{ColumnMeta, Reference};
use rupa_core::exec::Outcome;
use rupa_core::ir::{
    Delete, FromClause, JoinKind, Select, Statement, TableRef, TxAccess, TxStatement, Update,
};
use rupa_core::row::ValueRows;
use rupa_core::{UniqueKey, Value};

use crate::MemoryError;
use crate::eval::{Scope, eval, keeps, sort_cmp};
use crate::group::{Unit, UnitScope, units};
use crate::table::{ForeignKey, JoinScope, JoinedRow, NoRow, RowScope, Sources, Table};

/// The tables and the snapshots of the open transaction levels.
#[derive(Debug, Clone, Default)]
pub(crate) struct Store {
    tables: HashMap<TableRef, Table>,
    /// Table states to restore on rollback, one per open transaction level.
    snapshots: Vec<HashMap<TableRef, Table>>,
    /// Whether the open transaction is read-only.
    read_only: bool,
}

impl Store {
    /// Creates (or empties) a table from column metadata.
    pub(crate) fn create_table(
        &mut self,
        table: TableRef,
        columns: Vec<ColumnMeta>,
        key: &[&'static str],
    ) {
        let key = positions(&columns, key);
        self.tables.insert(
            table,
            Table {
                columns,
                key,
                uniques: Vec::new(),
                references: Vec::new(),
                rows: Vec::new(),
                sequences: HashMap::new(),
            },
        );
    }

    /// Adds a unique key to a registered table.
    pub(crate) fn add_unique(&mut self, table: TableRef, key: UniqueKey) {
        let t = self
            .tables
            .get_mut(&table)
            .expect("the table must be registered before its unique keys");
        let columns = positions(&t.columns, key.columns);

        t.uniques.push((key.name, columns));
    }

    /// Adds a foreign key to a registered table: its `columns` reference
    /// `reference`, a registered table's columns.
    pub(crate) fn add_foreign_key(
        &mut self,
        table: TableRef,
        columns: &[&'static str],
        reference: Reference,
    ) {
        let parent = self
            .tables
            .get(&reference.table)
            .expect("the referenced table must be registered before the foreign key");
        let referenced = positions(&parent.columns, reference.columns);
        let t = self
            .tables
            .get_mut(&table)
            .expect("the table must be registered before its foreign keys");
        let columns = positions(&t.columns, columns);

        t.references.push(ForeignKey {
            columns,
            table: reference.table,
            referenced,
        });
    }

    /// Checks the foreign keys `name` takes part in, as referencing or
    /// referenced table, with `candidate` as its state. Called before a
    /// statement's result is stored, so a failed one changes nothing.
    pub(crate) fn check_references(
        &self,
        name: TableRef,
        candidate: &Table,
    ) -> Result<(), MemoryError> {
        let state = |t: TableRef| {
            if t == name {
                Ok(candidate)
            } else {
                self.table(t)
            }
        };

        for (&child_name, stored) in &self.tables {
            let child = if child_name == name {
                candidate
            } else {
                stored
            };
            let keys = child
                .references
                .iter()
                .filter(|fk| child_name == name || fk.table == name);
            for fk in keys {
                let parent = state(fk.table)?;
                if !child.rows.iter().all(|row| fk.holds(parent, row)) {
                    return Err(MemoryError::ForeignKeyViolation(child_name));
                }
            }
        }

        Ok(())
    }

    /// Whether a foreign key references `table`.
    fn is_referenced(&self, table: TableRef) -> bool {
        self.tables
            .values()
            .any(|t| t.references.iter().any(|fk| fk.table == table))
    }

    /// All rows of a table, in insertion order.
    pub(crate) fn rows(&self, table: TableRef) -> Option<&[Vec<Value>]> {
        self.tables.get(&table).map(|t| t.rows.as_slice())
    }

    pub(crate) fn table(&self, t: TableRef) -> Result<&Table, MemoryError> {
        self.tables.get(&t).ok_or(MemoryError::NoSuchTable(t))
    }

    pub(crate) fn table_mut(&mut self, t: TableRef) -> Result<&mut Table, MemoryError> {
        self.tables.get_mut(&t).ok_or(MemoryError::NoSuchTable(t))
    }

    pub(crate) fn run_statement(&mut self, statement: &Statement) -> Result<Outcome, MemoryError> {
        statement.check_sources()?;

        let writes = matches!(
            statement,
            Statement::Insert(_) | Statement::Update(_) | Statement::Delete(_) | Statement::Raw(_)
        );
        if writes && self.read_only {
            return Err(MemoryError::ReadOnly);
        }

        match statement {
            Statement::Select(s) => Ok(Outcome::Rows(Box::new(ValueRows::new(
                self.select_rows(s, None)?,
            )))),
            Statement::Exists(s) => {
                let (_, units, _) = self.select_units(s, None)?;
                Ok(Outcome::Rows(Box::new(ValueRows::new(vec![vec![
                    Value::Bool(!units.is_empty()),
                ]]))))
            }
            Statement::Count(s) => {
                let (_, units, _) = self.select_units(s, None)?;

                Ok(Outcome::Rows(Box::new(ValueRows::new(vec![vec![
                    crate::group::count(units.len())?,
                ]]))))
            }
            Statement::Insert(i) => self.run_insert(i),
            Statement::Update(u) => self.update(u).map(Outcome::Affected),
            Statement::Delete(d) => self.delete(d).map(Outcome::Affected),
            Statement::Raw(_) => Err(MemoryError::Unsupported("raw SQL".into())),
            Statement::ApplySecurity(_) => Err(MemoryError::Unsupported(
                "row-level security (no native policies)".into(),
            )),
            Statement::Lock(_) => Err(MemoryError::Unsupported(
                "advisory locks outside the database's session".into(),
            )),
        }
    }

    /// The rows of a subquery's statement: a select's projected rows, its
    /// columns of the enclosing statement read from `outer`, that
    /// statement's row.
    pub(crate) fn query_rows(
        &self,
        query: &Statement,
        outer: &dyn Scope,
    ) -> Result<Vec<Vec<Value>>, MemoryError> {
        match query {
            Statement::Select(s) => self.select_rows(s, Some(outer)),
            Statement::Raw(_) => Err(MemoryError::Unsupported("raw SQL".into())),
            _ => Err(MemoryError::Unsupported(
                "a subquery that is not a select".into(),
            )),
        }
    }

    /// The projected rows a select yields.
    fn select_rows(
        &self,
        s: &Select,
        outer: Option<&dyn Scope>,
    ) -> Result<Vec<Vec<Value>>, MemoryError> {
        let (sources, units, total) = self.select_units(s, outer)?;

        units
            .iter()
            .map(|unit| {
                let scope = UnitScope {
                    sources: &sources,
                    unit,
                    total,
                };

                s.projection
                    .iter()
                    .map(|node| eval(&scope, node))
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect()
    }

    /// The units (rows, or groups) a select yields, ordered and paged, and
    /// how many there were before paging (what `COUNT(*) OVER ()` reads).
    /// Joins are nested loops: each row of the earlier sources pairs with
    /// every matching row of the joined table, in table order (or one
    /// unmatched row for a left join).
    fn select_units<'a>(
        &'a self,
        s: &Select,
        outer: Option<&'a dyn Scope>,
    ) -> Result<(Sources<'a>, Vec<Unit<'a>>, usize), MemoryError> {
        let sources = Sources::new(self, &s.from, outer)?;
        let mut joined: Vec<JoinedRow<'_>> =
            sources.0[0].rows.iter().map(|r| vec![Some(r)]).collect();
        if let FromClause::Join { joins, .. } = &s.from {
            for (join, table) in joins.iter().zip(&sources.0[1..]) {
                let mut next = Vec::new();
                for partial in joined {
                    let mut matched = false;
                    for r in &table.rows {
                        let mut candidate = partial.clone();
                        candidate.push(Some(r));
                        let scope = JoinScope {
                            sources: &sources,
                            row: &candidate,
                        };
                        if keeps(&scope, Some(&join.on))? {
                            matched = true;
                            next.push(candidate);
                        }
                    }

                    if !matched && join.kind == JoinKind::Left {
                        let mut padded = partial;
                        padded.push(None);
                        next.push(padded);
                    }
                }

                joined = next;
            }
        }

        let mut rows = Vec::new();
        for row in joined {
            if keeps(
                &JoinScope {
                    sources: &sources,
                    row: &row,
                },
                s.filter.as_ref(),
            )? {
                rows.push(row);
            }
        }

        let mut units = units(&sources, s, rows)?;
        let total = units.len();
        if !s.order_by.is_empty() {
            let mut keyed = units
                .into_iter()
                .map(|unit| {
                    let scope = UnitScope {
                        sources: &sources,
                        unit: &unit,
                        total,
                    };
                    let keys = s
                        .order_by
                        .iter()
                        .map(|o| eval(&scope, &o.expr))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok((keys, unit))
                })
                .collect::<Result<Vec<_>, MemoryError>>()?;
            let mut err = None;
            keyed.sort_by(|(a, _), (b, _)| {
                for ((x, y), o) in a.iter().zip(b).zip(&s.order_by) {
                    let ord = sort_cmp(x, y).unwrap_or_else(|e| {
                        err.get_or_insert(e);
                        std::cmp::Ordering::Equal
                    });
                    let ord = match o.direction {
                        rupa_core::ir::Direction::Asc => ord,
                        rupa_core::ir::Direction::Desc => ord.reverse(),
                    };
                    if ord.is_ne() {
                        return ord;
                    }
                }

                std::cmp::Ordering::Equal
            });
            if let Some(e) = err {
                return Err(e);
            }

            units = keyed.into_iter().map(|(_, unit)| unit).collect();
        }

        let count = |e: &Option<rupa_core::ir::ExprNode>| -> Result<Option<usize>, MemoryError> {
            match e {
                None => Ok(None),
                Some(e) => match eval(&NoRow, e)? {
                    Value::I64(n) if n >= 0 => Ok(Some(usize::try_from(n).unwrap_or(usize::MAX))),
                    Value::Null(_) => Ok(None),
                    other => Err(MemoryError::Type(format!(
                        "LIMIT/OFFSET must be a non-negative integer, got {other:?}"
                    ))),
                },
            }
        };
        let offset = count(&s.offset)?.unwrap_or(0);
        let limit = count(&s.limit)?.unwrap_or(usize::MAX);
        let units = units.into_iter().skip(offset).take(limit).collect();
        Ok((sources, units, total))
    }

    /// Every SET expression sees the row as it was before the update.
    fn update(&mut self, u: &Update) -> Result<u64, MemoryError> {
        let table = self.table(u.table)?;
        let set = u
            .set
            .iter()
            .map(|(c, e)| Ok((table.index(c)?, e)))
            .collect::<Result<Vec<_>, MemoryError>>()?;
        let mut changes = Vec::new();
        for (i, row) in table.rows.iter().enumerate() {
            let scope = RowScope {
                store: self,
                table,
                row,
            };
            if keeps(&scope, u.filter.as_ref())? {
                let mut new = row.clone();
                for (col, e) in &set {
                    new[*col] = eval(&scope, e)?;
                }

                changes.push((i, new));
            }
        }

        let mut next = self.table(u.table)?.clone();
        for (i, new) in &changes {
            next.rows[*i] = new.clone();
        }

        for (i, new) in &changes {
            next.check(u.table, new, Some(*i))?;
        }

        self.check_references(u.table, &next)?;
        *self.table_mut(u.table)? = next;
        Ok(changes.len() as u64)
    }

    fn delete(&mut self, d: &Delete) -> Result<u64, MemoryError> {
        let table = self.table(d.table)?;
        let mut keep = Vec::with_capacity(table.rows.len());
        for row in &table.rows {
            let scope = RowScope {
                store: self,
                table,
                row,
            };

            keep.push(!keeps(&scope, d.filter.as_ref())?);
        }

        let before = table.rows.len();
        let mut it = keep.into_iter();
        let mut retain = |t: &mut Table| t.rows.retain(|_| it.next().unwrap_or(true));
        let after = if self.is_referenced(d.table) {
            let mut next = table.clone();
            retain(&mut next);
            self.check_references(d.table, &next)?;
            let after = next.rows.len();
            *self.table_mut(d.table)? = next;
            after
        } else {
            let table = self.table_mut(d.table)?;
            retain(table);
            table.rows.len()
        };

        Ok((before - after) as u64)
    }
}

impl Store {
    /// Applies a transaction-control statement to the snapshot stack.
    ///
    /// The backend is single-threaded, so every isolation level behaves as
    /// serializable; read-only is enforced.
    pub(crate) fn control_now(&mut self, statement: TxStatement) {
        match statement {
            TxStatement::Begin(options) => {
                self.read_only = matches!(options.access, TxAccess::ReadOnly | TxAccess::Snapshot);
                self.snapshots.push(self.tables.clone());
            }
            TxStatement::Savepoint(_) => self.snapshots.push(self.tables.clone()),
            TxStatement::Commit | TxStatement::ReleaseSavepoint(_) => {
                self.snapshots.pop();
            }
            TxStatement::Rollback | TxStatement::RollbackToSavepoint(_) => {
                if let Some(snapshot) = self.snapshots.pop() {
                    self.tables = snapshot;
                }
            }
        }

        if self.snapshots.is_empty() {
            self.read_only = false;
        }
    }
}

/// The indexes of `names` among `columns`.
fn positions(columns: &[ColumnMeta], names: &[&'static str]) -> Vec<usize> {
    names
        .iter()
        .map(|k| {
            columns
                .iter()
                .position(|c| c.name == *k)
                .expect("key column must be one of the columns")
        })
        .collect()
}
