//! SQLite 3.38+ (`->`/`->>` JSON operators; `RETURNING` since 3.35).
//!
//! Where SQLite's behaviour differs from Postgres', the SQL reproduces
//! Postgres' (the reference semantics every backend matches):
//!
//! - `ORDER BY` keys get `NULLS LAST` (ascending) / `NULLS FIRST` (descending).
//! - `OFFSET` needs a `LIMIT`: `LIMIT -1` is written.
//! - `LIKE` has no default escape character: `ESCAPE '\'` is written.
//!
//! - Exact decimals are scaled `INTEGER`s (the value times `10^scale`),
//!   bound and compared as such; a cast to a decimal, which has no scale,
//!   is refused.
//!
//! Not expressible here:
//! - `LIKE` is case-insensitive by default; drivers enable
//!   `PRAGMA case_sensitive_like`.
//! - Read-only transactions are refused (`ReadOnlyTransactions` capability)
//!   rather than silently ignored.
//! - Every isolation level is accepted: SQLite transactions are serializable,
//!   which satisfies any requested level.
//!
//! A transaction begins deferred (`BEGIN`), taking the write lock at its first
//! write. [`TxAccess::Write`] begins it with `BEGIN IMMEDIATE`, so a
//! transaction that reads before it writes waits for a concurrent writer
//! instead of failing with `SQLITE_BUSY` at that first write.

use std::fmt::Write as _;

use rupa_core::ir::{PathSeg, TxAccess, TxStatement};
use rupa_core::{Capability, DialectId, SqlType};

use crate::RenderError;
use crate::mysql::json_path_literal;
use crate::writer::{NullsOrdering, Syntax, UpsertSyntax, common_tx, quoted, unnamed};

pub(crate) struct Sqlite;

impl Syntax for Sqlite {
    /// SQLite 3.24+; a conflict target names columns only, and nothing in
    /// `RETURNING` tells an inserted row from an updated one.
    fn upsert(&self) -> UpsertSyntax {
        UpsertSyntax::OnConflict {
            existing: "rupa_existing",
            constraint_target: false,
            inserted: None,
        }
    }

    fn placeholder(&self, _n: usize, out: &mut String) {
        out.push('?');
    }

    /// In backticks: SQLite reads a double-quoted name that matches no column
    /// as a string, which turns a condition on a misspelled column into a
    /// comparison of constants.
    fn quote_run_time_ident(&self, ident: &str, out: &mut String) {
        quoted(ident, '`', out);
    }

    /// SQLite reads the first row of a scalar subquery that yields several.
    fn scalar_subquery_checks_rows(&self) -> bool {
        false
    }

    /// SQLite takes the rows of a row-value `IN` only from a subquery.
    fn row_list_open(&self, out: &mut String) {
        out.push_str("VALUES ");
    }

    fn cast(&self, inner: &str, ty: SqlType) -> Result<String, RenderError> {
        let target = match ty {
            SqlType::Bool | SqlType::I16 | SqlType::I32 | SqlType::I64 => "INTEGER",
            SqlType::F32 | SqlType::F64 => "REAL",
            SqlType::Bytes => "BLOB",
            SqlType::Text
            | SqlType::Uuid
            | SqlType::Date
            | SqlType::Time
            | SqlType::Timestamp
            | SqlType::TimestampTz
            | SqlType::Json => "TEXT",
            SqlType::Custom(custom) => unnamed(custom, DialectId::Sqlite, "TEXT")?,
            SqlType::Decimal => {
                return Err(RenderError::UnsupportedCast {
                    ty,
                    dialect: DialectId::Sqlite,
                    reason: "decimals are scaled integers, and a cast has no scale",
                });
            }
        };
        Ok(format!("CAST({inner} AS {target})"))
    }

    /// `substr(x, 1, N)`: SQLite's `CAST(x AS VARCHAR(N))` ignores the
    /// length, and `substr` counts characters.
    fn varchar_cast_open(&self, out: &mut String) {
        out.push_str("substr(");
    }

    fn varchar_cast_close(&self, len: u32, out: &mut String) {
        let _ = write!(out, ", 1, {len})");
    }

    /// `"col" ->> '$."a"[0]'`: SQLite's `->>` already yields SQL `NULL` for a
    /// JSON `null`.
    fn json_path(
        &self,
        column: &str,
        path: &[PathSeg],
        as_text: bool,
        out: &mut String,
    ) -> Result<(), RenderError> {
        out.push_str(column);
        out.push_str(if as_text { " ->> " } else { " -> " });
        out.push_str(&json_path_literal(path, true)?);
        Ok(())
    }

    fn nulls_ordering(&self) -> NullsOrdering {
        NullsOrdering::Keyword
    }

    fn unbounded_limit(&self) -> Option<&'static str> {
        Some("-1")
    }

    fn like_escape(&self) -> &'static str {
        " ESCAPE '\\'"
    }

    fn tx(&self, statement: &TxStatement) -> Result<String, RenderError> {
        if let Some(sql) = common_tx(statement) {
            return Ok(sql);
        }

        let TxStatement::Begin(options) = statement else {
            unreachable!()
        };
        match options.access {
            TxAccess::ReadWrite | TxAccess::Snapshot => Ok("BEGIN".into()),
            TxAccess::Write => Ok("BEGIN IMMEDIATE".into()),
            TxAccess::ReadOnly => Err(RenderError::UnsupportedCapability(
                Capability::ReadOnlyTransactions,
            )),
            access => Err(RenderError::UnsupportedTxAccess(access)),
        }
    }
}
