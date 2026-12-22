//! Why an expression or an index cannot be written in DDL.

use rupa_core::SqlType;
use rupa_core::ir::TableRef;
use rupa_core::schema::ColumnType;

use super::schema::qualified;

/// Why an expression cannot be written in DDL. DDL mode binds nothing and
/// evaluates nowhere, so only what a schema object may hold is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[must_use]
#[non_exhaustive]
pub enum ExprRefusal {
    /// A call of one of the target dialect's built-in aggregate functions.
    /// A user-defined aggregate is not recognized; the database refuses it.
    #[error("the aggregate `{function}` is not allowed")]
    Aggregate {
        /// The function.
        function: &'static str,
    },
    /// A call of one of the target dialect's built-in window functions.
    #[error("the window function `{function}` is not allowed")]
    Window {
        /// The function.
        function: &'static str,
    },
    /// A call of a function whose result changes between calls, which no
    /// dialect accepts in an index or constraint. Only well-known built-ins
    /// are recognized; the database refuses the rest.
    #[error("the volatile function `{function}` is not allowed")]
    Volatile {
        /// The function.
        function: &'static str,
    },
    /// A column the schema object's table does not have: a column of another
    /// table (`table`, when the typed handle recorded it), a column of a
    /// joined source, or a name the entity has no column for.
    #[error("column `{column}`{} is not a column of table `{}`", of_table(.table.as_ref()), qualified(.expected))]
    Column {
        /// The column.
        column: &'static str,
        /// The table the column's handle belongs to, if it recorded one.
        table: Option<TableRef>,
        /// The table the schema object belongs to.
        expected: TableRef,
    },
    /// A column MySQL generates values for (`AUTO_INCREMENT`), which it
    /// refuses in a `CHECK` (error 3818).
    #[error("the auto-increment column `{column}` cannot be used in a check")]
    AutoIncrementColumn {
        /// The column.
        column: &'static str,
    },
    /// A column of a foreign key whose delete action is `CASCADE` or
    /// `SET NULL`, which MySQL refuses in a `CHECK` (error 3823).
    #[error(
        "the column `{column}` has a foreign key with a referential action and cannot be used in a check"
    )]
    ReferentialActionColumn {
        /// The column.
        column: &'static str,
    },
    /// A bound value with no safe literal form on the dialect (bytes, UUIDs,
    /// dates and times, non-finite floats, text with a NUL or, on MySQL, a
    /// backslash).
    #[error("a {ty:?} value has no safe literal form")]
    Literal {
        /// The value's type.
        ty: SqlType,
    },
    /// A subquery: a schema object reads its own row only, and no dialect
    /// accepts a query in an index or a check.
    #[error("a subquery is not allowed")]
    Subquery,
}

/// Why a dialect cannot build an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[must_use]
#[non_exhaustive]
pub enum IndexRefusal {
    /// The dialect has no such index kind.
    #[error("the {kind} kind is unsupported: {reason}")]
    Kind {
        /// The kind's name.
        kind: &'static str,
        /// Why the dialect lacks it.
        reason: &'static str,
    },
    /// The kind cannot enforce uniqueness.
    #[error("{kind} indexes cannot be unique")]
    Unique {
        /// The kind's name.
        kind: &'static str,
    },
    /// The kind covers one column only.
    #[error("{kind} indexes cover exactly one column")]
    MultiColumn {
        /// The kind's name.
        kind: &'static str,
    },
    /// A column of a type the dialect cannot index without a length.
    #[error("column `{column}` of type {ty:?} has no length; use `VarChar` or `VarBinary`")]
    Unbounded {
        /// The column.
        column: &'static str,
        /// The type.
        ty: ColumnType,
    },
    /// An expression whose result type the dialect cannot index without a
    /// length. Text is bounded by building it from `VarChar<N>` inputs, or by
    /// `.cast::<VarChar<N>>()`.
    #[error(
        "an expression of type {ty:?} has no length and cannot be indexed{}",
        bounded_by(.ty)
    )]
    UnboundedExpr {
        /// The expression's result type.
        ty: ColumnType,
    },
    /// The dialect has no partial indexes.
    #[error("the dialect has no partial indexes")]
    Partial,
    /// An operator class the dialect lacks. `extension` names the extension
    /// that provides the class where the class has one, which a dialect with
    /// extensions needs created by the plan.
    #[error("the operator class {class} is unsupported: {reason}{}", provided_by(.extension.as_deref()))]
    Class {
        /// The class's name.
        class: &'static str,
        /// Why the dialect lacks it.
        reason: &'static str,
        /// The extension that provides the class, if any.
        extension: Option<&'static str>,
    },
    /// An operator class of another index kind, which only an unchecked
    /// literal index can hold.
    #[error("the operator class {class} belongs to {class_kind} indexes, not {kind}")]
    ClassKind {
        /// The class's name.
        class: &'static str,
        /// The kind the class belongs to.
        class_kind: &'static str,
        /// The index's kind.
        kind: &'static str,
    },
}

/// How an expression of unbounded type `ty` gets a length, if it can.
fn bounded_by(ty: &ColumnType) -> &'static str {
    match ty {
        ColumnType::Text => {
            "; build it from `VarChar<N>` inputs, or bound it with `.cast::<VarChar<N>>()`"
        }
        ColumnType::Bytes => "; build it from `VarBinary<N>` inputs",
        _ => "",
    }
}

fn provided_by(extension: Option<&str>) -> String {
    extension.map_or_else(String::new, |extension| {
        format!(" (it is provided by the extension `{extension}`)")
    })
}

fn of_table(table: Option<&TableRef>) -> String {
    table.map_or_else(String::new, |table| {
        format!(" of table `{}`", qualified(table))
    })
}

/// Why a dialect cannot store an enum's label as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[must_use]
#[non_exhaustive]
pub enum LabelRefusal {
    /// The label has no safe literal form: it has a NUL or a backslash,
    /// whose meaning in a MySQL literal depends on the server's SQL mode.
    #[error("it cannot be written as a literal")]
    Literal,
    /// MySQL removes the spaces a label ends with, so it would be read back
    /// as another one.
    #[error("the spaces it ends with would be removed")]
    TrailingSpace,
    /// MySQL separates the labels of a `SET(..)` with commas, so a label of
    /// a set can't hold one.
    #[error("a label of a MySQL set cannot hold a comma")]
    Comma,
    /// PostgreSQL keeps at most 63 bytes of a label.
    #[error("PostgreSQL keeps at most 63 bytes of a label")]
    TooLong,
}

/// What `create_type` was given that no step can create as a type of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[must_use]
#[non_exhaustive]
pub enum Uncreatable {
    /// An array, which is a column type over its element's type.
    #[error("an array")]
    Array,
    /// A set, which is a column type over its enum.
    #[error("a set")]
    Set,
    /// An enum without a PostgreSQL `name`, whose columns hold its labels.
    #[error("an enum without a PostgreSQL name")]
    UnnamedEnum,
    /// A kind of type this version of rupa-sql does not know.
    #[error("a type this version of rupa-sql does not know")]
    Unknown,
}
