//! [`SourceError`]: a statement that names what it does not read.

use std::fmt;

use crate::ir::{AggregateFn, SourceId, TableRef};

/// A statement that names a column of a table it does not read. Every
/// backend checks it ([`Statement::check_sources`]) before executing, so
/// none runs the statement against a same-named column of the wrong table.
///
/// [`Statement::check_sources`]: crate::ir::Statement::check_sources
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum SourceError {
    /// A column whose handle was declared for one table, used on a row
    /// source of another: `select::<User>().filter(Post::ID.eq(5))` would
    /// otherwise match `users.id`.
    #[error(
        "column `{column}` of table `{table}` is used on row source {} ({}); the statement reads {}",
        row_source.0,
        Named(sources.get(usize::from(row_source.0))),
        Listed(sources)
    )]
    ForeignColumn {
        /// The column.
        column: &'static str,
        /// The table the column's handle was declared for.
        table: TableRef,
        /// The row source the column names.
        row_source: SourceId,
        /// The statement's row sources, in order: the target of an insert,
        /// update or delete; a select's base table, then its joins.
        sources: Box<[TableRef]>,
    },
    /// An aggregate where none is allowed: in a condition on rows, a
    /// grouping key, paging, another aggregate or a write; or a window
    /// aggregate (`COUNT(*) OVER ()`) in `HAVING`.
    #[error("`{}` is not allowed in {clause}", function.name())]
    MisplacedAggregate {
        /// The aggregate's function.
        function: AggregateFn,
        /// Where it is.
        clause: Clause,
    },
    /// A grouped select that reads a column outside an aggregate, where the
    /// column is not a `GROUP BY` key and its table's primary key is not
    /// grouped either: a group has no one value for it. This is
    /// PostgreSQL's rule; SQLite and some MySQL modes would return an
    /// arbitrary row's value.
    #[error(
        "column `{column}` of row source {} is read outside an aggregate in a grouped select, but neither it nor its table's primary key is grouped by",
        row_source.0
    )]
    UngroupedColumn {
        /// The column.
        column: &'static str,
        /// The row source it names.
        row_source: SourceId,
    },
    /// A column of an enclosing statement (`.outer()`, a
    /// [`ColumnRef::depth`](crate::ir::ColumnRef::depth) above 0) where
    /// the statement is not nested that deep: a correlated subquery used as
    /// a statement of its own, or `.outer()` once too often.
    #[error(
        "column `{column}` reads the statement {depth} out, but there is no such enclosing statement"
    )]
    NoEnclosingStatement {
        /// The column.
        column: &'static str,
        /// How many statements out it reads.
        depth: u8,
    },
    /// A subquery in an insert's values or conflict assignments that reads
    /// a column of the insert: the inserted rows are not a source a
    /// subquery can read.
    #[error(
        "column `{column}` of an insert is read by a subquery in it; an insert has no row a subquery can read"
    )]
    InsertCorrelation {
        /// The column.
        column: &'static str,
    },
}

/// Where in a statement an expression is, for
/// [`SourceError::MisplacedAggregate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Clause {
    /// A select's `WHERE` condition.
    Filter,
    /// A join's `ON` condition.
    JoinCondition,
    /// A `GROUP BY` key.
    GroupBy,
    /// A `HAVING` condition.
    Having,
    /// `LIMIT` or `OFFSET`.
    Paging,
    /// The argument of another aggregate.
    Aggregate,
    /// An insert, update or delete.
    Write,
}

impl fmt::Display for Clause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Clause::Filter => "a WHERE condition",
            Clause::JoinCondition => "a join condition",
            Clause::GroupBy => "a GROUP BY key",
            Clause::Having => "a HAVING condition",
            Clause::Paging => "LIMIT or OFFSET",
            Clause::Aggregate => "another aggregate",
            Clause::Write => "an insert, update or delete",
        })
    }
}

/// A table in backticks, or the absence of one.
struct Named<'a>(Option<&'a TableRef>);

impl fmt::Display for Named<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(table) => write!(f, "`{table}`"),
            None => f.write_str("no such source"),
        }
    }
}

/// Tables in backticks, separated by commas.
struct Listed<'a>(&'a [TableRef]);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (position, table) in self.0.iter().enumerate() {
            if position > 0 {
                f.write_str(", ")?;
            }

            write!(f, "`{table}`")?;
        }

        Ok(())
    }
}
