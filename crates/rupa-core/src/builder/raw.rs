//! Raw SQL with bound parameters.

use std::borrow::Cow;

use crate::expr::IntoExpr;
use crate::ir::{ExprNode, RawPart, RawSql, Statement};
use crate::query::{AffectedResult, Expect, Query, RowsResult};
use crate::value::{ScalarColumn, Value};

#[cfg(test)]
mod tests;

/// Raw SQL with bound parameters. The SQL is not portable across dialects.
///
/// | What | Method |
/// |---|---|
/// | SQL written in the source | [`sql`](RawBuilder::sql) |
/// | a value | [`bind`](RawBuilder::bind) |
/// | a table or column name known only at run time | [`ident`](RawBuilder::ident) |
/// | SQL text made at run time | [`sql_unchecked`](RawBuilder::sql_unchecked) |
pub fn raw() -> RawBuilder {
    RawBuilder::default()
}

#[derive(Debug, Clone, Default)]
#[must_use = "raw SQL does nothing until it is built into a query and executed"]
/// Raw SQL being built from fragments, names and bound values.
pub struct RawBuilder {
    raw: RawSql,
}

impl RawBuilder {
    /// Appends a static SQL fragment.
    pub fn sql(mut self, fragment: &'static str) -> Self {
        self.raw.parts.push(RawPart::Sql(fragment));
        self
    }

    /// Appends one name chosen at run time (a table, a column, a schema),
    /// quoted for the dialect the statement is rendered for.
    ///
    /// The name is always quoted, so it is matched exactly, letter case
    /// included where the database's quoted names are. It is one name: a dot in
    /// it is part of the name, and a qualified name takes two calls. An empty
    /// name, or one holding NUL, fails when the statement is rendered.
    ///
    /// Quoting stops a name from being read as SQL. It doesn't decide which
    /// tables a caller may read: check a name that comes from outside against
    /// the names you allow. The database's own rules still apply, and
    /// PostgreSQL cuts a name longer than 63 bytes short.
    ///
    /// A statement with a run-time name is rendered on every call, and neither
    /// its SQL nor its prepared statement is cached.
    ///
    /// ```
    /// use rupa_core::builder::raw;
    ///
    /// let (tenant, table) = (String::from("tenant_7"), String::from("events"));
    /// let purge = raw()
    ///     .sql("DELETE FROM ")
    ///     .ident(tenant)
    ///     .sql(".")
    ///     .ident(table)
    ///     .sql(" WHERE age > ")
    ///     .bind(30i64)
    ///     .affected();
    /// ```
    pub fn ident(mut self, name: impl Into<Cow<'static, str>>) -> Self {
        self.raw.parts.push(RawPart::Ident(name.into()));
        self
    }

    /// Appends SQL text made at run time, exactly as it is.
    ///
    /// # Security
    ///
    /// Nothing checks, quotes or escapes `sql`: whoever controls the text
    /// controls the statement. **Never pass user input**, and never format a
    /// value into the text. Bind values with [`bind`](Self::bind), and write
    /// names with [`ident`](Self::ident). What is left for this method is text
    /// your own program made, such as a condition it generated.
    ///
    /// Write no placeholders (`$1`, `?`) in the text: they are numbered as
    /// values are bound.
    ///
    /// A statement with run-time text is rendered on every call, and neither
    /// its SQL nor its prepared statement is cached. Use [`sql`](Self::sql) for
    /// text written in the source.
    ///
    /// ```
    /// use rupa_core::builder::raw;
    ///
    /// let newest_first = true;
    /// let order = format!(" ORDER BY id {}", if newest_first { "DESC" } else { "ASC" });
    /// let ids = raw()
    ///     .sql("SELECT id FROM events WHERE kind = ")
    ///     .bind("login".to_owned())
    ///     .sql_unchecked(order)
    ///     .rows::<Vec<i64>>();
    /// ```
    pub fn sql_unchecked(mut self, sql: impl Into<Cow<'static, str>>) -> Self {
        self.raw.parts.push(RawPart::Unchecked(sql.into()));
        self
    }

    /// Appends a bound parameter.
    pub fn bind<T: ScalarColumn>(mut self, value: T) -> Self {
        self.raw.parts.push(RawPart::Value(value.into_value()));
        self
    }

    /// Appends a bound parameter, as an untyped [`Value`].
    pub fn bind_value(mut self, value: Value) -> Self {
        self.raw.parts.push(RawPart::Value(value));
        self
    }

    /// Binds a parameter-like value (`&str`, `&T`, `T`), typed as `B`.
    ///
    /// # Panics
    /// If `value` is an expression rather than a value (a column, say): raw
    /// SQL fragments are opaque, so only values can be bound into them.
    pub fn bind_param<B, V: IntoExpr<B>>(mut self, value: V) -> Self {
        match value.into_node() {
            ExprNode::Value(v) => self.bind_value(v),
            ExprNode::Param(slot) => {
                self.raw.parts.push(RawPart::Param(slot));
                self
            }
            other => panic!("raw SQL can only bind values, not expressions ({other:?})"),
        }
    }

    /// Finishes as a row-returning query.
    ///
    /// Name `R` here (`.rows::<Vec<T>>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn rows<R: RowsResult>(self) -> Query<R> {
        Query::new(Statement::Raw(self.raw), R::EXPECT)
    }

    /// Finishes as an affected-row result (`u64` or `bool`).
    ///
    /// Name `R` here (`.build::<bool>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn build<R: AffectedResult>(self) -> Query<R> {
        Query::new(Statement::Raw(self.raw), Expect::Affected)
    }

    /// Finishes, returning the number of affected rows.
    pub fn affected(self) -> Query<u64> {
        self.build()
    }
}
