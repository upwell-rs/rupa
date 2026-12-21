//! [`Syntax`]: the parts of SQL that differ between dialects.

use rupa_core::SqlType;
use rupa_core::ir::{PathSeg, TxStatement};

use crate::RenderError;

/// How a dialect gets Postgres' default NULL ordering (`NULLS LAST`
/// ascending, `NULLS FIRST` descending), which every backend must match.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NullsOrdering {
    /// The dialect's default already matches.
    Default,
    /// `NULLS LAST` / `NULLS FIRST` keywords.
    Keyword,
    /// No keyword: sort by `(x IS NULL)` first.
    Emulate,
}

/// How a dialect writes an upsert.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpsertSyntax {
    /// `INSERT INTO t AS existing .. ON CONFLICT (..) DO UPDATE SET .. / DO
    /// NOTHING`, reading the existing row through the target's alias and
    /// the proposed row as `EXCLUDED`. The alias keeps a table named
    /// `excluded` unambiguous.
    OnConflict {
        /// The target table's alias, unquoted.
        existing: &'static str,
        /// Whether `ON CONFLICT ON CONSTRAINT name` exists.
        constraint_target: bool,
        /// A `RETURNING` expression that is true for an inserted row and
        /// false for an updated one, if the dialect has one.
        inserted: Option<&'static str>,
    },
    /// `INSERT .. VALUES .. AS alias ON DUPLICATE KEY UPDATE ..`, reading the
    /// proposed row through the alias and the existing one through the
    /// table name, since MySQL cannot alias the target. No conflict target.
    DuplicateKey {
        /// The row alias, quoted.
        alias: &'static str,
    },
}

pub(crate) trait Syntax {
    /// How the dialect writes an upsert.
    fn upsert(&self) -> UpsertSyntax;

    /// Writes the placeholder for 1-based parameter `n`.
    fn placeholder(&self, n: usize, out: &mut String);

    /// Written in front of the rows of a row-value `IN`: nothing where
    /// `(a, b) IN ((1, 2))` is accepted, `VALUES ` where only a subquery
    /// is (SQLite).
    fn row_list_open(&self, out: &mut String) {
        let _ = out;
    }

    /// Writes a name known when the program was written, quoted.
    fn quote_ident(&self, ident: &str, out: &mut String) {
        quoted(ident, '"', out);
    }

    /// Writes a name chosen at run time, quoted so that it is never read as
    /// anything but a name. SQLite reads a double-quoted name that matches
    /// nothing as a string, so there it needs other quotes.
    fn quote_run_time_ident(&self, ident: &str, out: &mut String) {
        self.quote_ident(ident, out);
    }

    /// `inner` (already rendered) converted to `ty`.
    fn cast(&self, inner: &str, ty: SqlType) -> Result<String, RenderError>;

    /// Written before the operand of a cast to text of at most `len`
    /// characters, which keeps the first `len` characters of longer text.
    fn varchar_cast_open(&self, out: &mut String);

    /// Written after the operand of a cast to text of at most `len`
    /// characters.
    fn varchar_cast_close(&self, len: u32, out: &mut String);

    /// Writes a path into the already-rendered JSON column `column`.
    /// `as_text` must give SQL `NULL` for a missing key or a JSON `null`.
    fn json_path(
        &self,
        column: &str,
        path: &[PathSeg],
        as_text: bool,
        out: &mut String,
    ) -> Result<(), RenderError>;

    fn nulls_ordering(&self) -> NullsOrdering {
        NullsOrdering::Default
    }

    /// The `LIMIT` to write when only `OFFSET` is given, if the dialect
    /// requires one.
    fn unbounded_limit(&self) -> Option<&'static str> {
        None
    }

    /// Whether `SUM` of integers is cast back to a 64-bit integer.
    /// PostgreSQL sums a `bigint` into a `numeric`, and its cast refuses a
    /// sum out of range. MySQL sums into a `DECIMAL` too, but its cast to
    /// `SIGNED` clamps a sum out of range instead of refusing it, so there
    /// the sum's digits are decoded as an `i64`, which refuses it. SQLite
    /// sums integers into an integer, refusing an overflow.
    fn casts_integer_sum(&self) -> bool {
        false
    }

    /// Whether `HAVING` reads a column a grouped primary key determines as
    /// it is. MySQL resolves a `HAVING` column outside an aggregate against
    /// the select list and the keys only (error 1054), `ANY_VALUE(..)`
    /// included, so there such a column is read as `MIN(..)`: every row of
    /// the group holds the same value of it, which `MIN` returns.
    fn having_reads_determined_columns(&self) -> bool {
        true
    }

    /// Whether a scalar subquery that yields more than one row fails, as
    /// the standard asks. SQLite takes its first row instead, so there a
    /// scalar subquery renders only when it yields one row at most by its
    /// shape ([`single_row`](super::single_row)).
    fn scalar_subquery_checks_rows(&self) -> bool {
        true
    }

    /// Whether an `IN` subquery may hold `LIMIT` (or `OFFSET`). MySQL
    /// refuses one (error 1235), so there it is written as a derived table,
    /// which MySQL runs.
    fn limits_in_subqueries(&self) -> bool {
        true
    }

    /// Whether a subquery of an `UPDATE` or `DELETE` may read the target
    /// table. MySQL refuses one (error 1093), so there an uncorrelated one
    /// is written as a derived table, which MySQL materializes before the
    /// write, and a correlated one is refused.
    fn subqueries_read_write_target(&self) -> bool {
        true
    }

    /// Whether a comparison of a named type of one's own writes its operator
    /// as `OPERATOR(pg_catalog.op)`. PostgreSQL's operators for such a type
    /// take any enum, so an exact operator declared on the search path
    /// would win over a bare `=`.
    fn qualifies_custom_operators(&self) -> bool {
        false
    }

    /// Written after a `LIKE` pattern, making `\` the escape character.
    fn like_escape(&self) -> &'static str {
        ""
    }

    /// Transaction control; may hold several statements.
    fn tx(&self, statement: &TxStatement) -> Result<String, RenderError>;
}

/// Writes `ident` between two `quote`s, doubling each one inside it.
pub(crate) fn quoted(ident: &str, quote: char, out: &mut String) {
    out.push(quote);
    for c in ident.chars() {
        if c == quote {
            out.push(quote);
        }

        out.push(c);
    }

    out.push(quote);
}

/// Savepoint name for nesting depth `depth`.
pub(crate) fn savepoint(depth: u32) -> String {
    format!("rupa_sp_{depth}")
}

/// The savepoint and commit/rollback statements, identical across dialects.
pub(crate) fn common_tx(statement: &TxStatement) -> Option<String> {
    Some(match statement {
        TxStatement::Begin(_) => return None,
        TxStatement::Commit => "COMMIT".into(),
        TxStatement::Rollback => "ROLLBACK".into(),
        TxStatement::Savepoint(d) => format!("SAVEPOINT {}", savepoint(*d)),
        TxStatement::ReleaseSavepoint(d) => format!("RELEASE SAVEPOINT {}", savepoint(*d)),
        TxStatement::RollbackToSavepoint(d) => {
            let sp = savepoint(*d);
            format!("ROLLBACK TO SAVEPOINT {sp}; RELEASE SAVEPOINT {sp}")
        }
    })
}

pub(crate) fn isolation_sql(level: rupa_core::ir::IsolationLevel) -> &'static str {
    use rupa_core::ir::IsolationLevel::*;
    match level {
        ReadUncommitted => "READ UNCOMMITTED",
        ReadCommitted => "READ COMMITTED",
        RepeatableRead => "REPEATABLE READ",
        Serializable => "SERIALIZABLE",
    }
}
