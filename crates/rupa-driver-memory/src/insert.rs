//! Inserts and upserts.

use rupa_core::exec::Outcome;
use rupa_core::ir::{ConflictAction, ConflictReport, Insert};
use rupa_core::row::ValueRows;
use rupa_core::{SqlType, Value};

use crate::MemoryError;
use crate::eval::eval;
use crate::store::Store;
use crate::table::{ConflictScope, NoRow, RowScope, Table};

/// What an insert did with one of its rows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Written {
    Inserted,
    Updated,
}

impl Store {
    /// Runs an insert: the affected-row count, the stored rows (`RETURNING`),
    /// or an upsert's report (`true` inserted, `false` updated, no row
    /// skipped).
    pub(crate) fn run_insert(&mut self, i: &Insert) -> Result<Outcome, MemoryError> {
        let written = self.insert(i)?;

        if i.on_conflict
            .as_ref()
            .is_some_and(|c| c.report == ConflictReport::Outcome)
        {
            let report = written
                .iter()
                .map(|(_, w)| vec![Value::Bool(*w == Written::Inserted)])
                .collect();

            return Ok(Outcome::Rows(Box::new(ValueRows::new(report))));
        }

        let Some(cols) = &i.returning else {
            return Ok(Outcome::Affected(written.len() as u64));
        };
        let table = self.table(i.table)?;
        let idx = cols
            .iter()
            .map(|c| table.index(c.name))
            .collect::<Result<Vec<_>, _>>()?;
        let projected = written
            .into_iter()
            .map(|(at, _)| idx.iter().map(|&i| table.rows[at][i].clone()).collect())
            .collect();

        Ok(Outcome::Rows(Box::new(ValueRows::new(projected))))
    }

    /// Inserts rows and returns where they are stored, in insertion order.
    /// An upsert's row that conflicts on its target updates the existing row
    /// (returned instead) or is skipped (not returned).
    ///
    /// Build on a copy and swap it in at the end: a failed multi-row insert
    /// leaves no partial result, as in Postgres. As in Postgres, an upsert
    /// may not update a row the same statement already wrote, and the row
    /// an upsert proposes must satisfy NOT NULL even when it conflicts.
    fn insert(&mut self, i: &Insert) -> Result<Vec<(usize, Written)>, MemoryError> {
        i.check_conflict()?;

        let table = self.table_mut(i.table)?;
        let idx = i
            .columns
            .iter()
            .map(|c| table.index(c))
            .collect::<Result<Vec<_>, _>>()?;
        let conflict = match &i.on_conflict {
            None => None,
            Some(c) => Some((&c.action, table.conflict_key(&c.target)?)),
        };
        let mut next = table.clone();
        let mut written: Vec<(usize, Written)> = Vec::with_capacity(i.rows.len());
        for exprs in &i.rows {
            let mut row: Vec<Value> = next
                .columns
                .iter()
                .map(|c| Value::Null(c.sql_type))
                .collect();
            for (&col, e) in idx.iter().zip(exprs) {
                row[col] = eval(&NoRow, e)?;
            }

            generate(&mut next, &idx, &mut row)?;

            if conflict.is_some() {
                next.check_not_null(&row)?;
            }

            let existing = conflict
                .as_ref()
                .and_then(|(action, key)| Some((*action, next.holders(key, &row).next()?)));
            match existing {
                Some((ConflictAction::Nothing, _)) => {}
                Some((ConflictAction::Update(set), at)) => {
                    if written.iter().any(|(w, _)| *w == at) {
                        return Err(MemoryError::UpdatedTwice(i.table));
                    }

                    let scope = ConflictScope {
                        existing: RowScope {
                            store: self,
                            table: &next,
                            row: &next.rows[at],
                        },
                        proposed: &row,
                    };
                    let values = set
                        .iter()
                        .map(|(col, e)| Ok((next.index(col)?, eval(&scope, e)?)))
                        .collect::<Result<Vec<_>, MemoryError>>()?;
                    for (col, value) in values {
                        next.rows[at][col] = value;
                    }

                    next.check(i.table, &next.rows[at], Some(at))?;
                    written.push((at, Written::Updated));
                }
                None => {
                    next.check(i.table, &row, None)?;
                    next.rows.push(row);
                    written.push((next.rows.len() - 1, Written::Inserted));
                }
            }
        }

        self.check_references(i.table, &next)?;
        *self.table_mut(i.table)? = next;

        Ok(written)
    }
}

/// Fills the generated integer columns the insert leaves out from their
/// sequences. A row an upsert then skips or turns into an update still uses
/// its value up, as a Postgres identity does.
fn generate(table: &mut Table, inserted: &[usize], row: &mut [Value]) -> Result<(), MemoryError> {
    for (col, meta) in table.columns.iter().enumerate() {
        if meta.generated.is_none() || inserted.contains(&col) {
            continue;
        }

        let seq = table.sequences.entry(col).or_insert(0);
        *seq += 1;
        let overflow = || MemoryError::Type(format!("identity overflow in `{}`", meta.name));
        row[col] = match meta.sql_type {
            SqlType::I16 => Value::I16(i16::try_from(*seq).map_err(|_| overflow())?),
            SqlType::I32 => Value::I32(i32::try_from(*seq).map_err(|_| overflow())?),
            SqlType::I64 => Value::I64(*seq),
            other => {
                return Err(MemoryError::Unsupported(format!(
                    "generated column `{}` of type {other:?} (only integer identities are generated)",
                    meta.name
                )));
            }
        };
    }

    Ok(())
}
