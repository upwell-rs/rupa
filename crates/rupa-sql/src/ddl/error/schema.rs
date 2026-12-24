//! [`SchemaError`], the refusal of one schema operation, and what an alteration attempted.

use rupa_core::DialectId;
use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnType, TypeRef};

use super::refusal::{ExprRefusal, IndexRefusal, LabelRefusal, Uncreatable};

/// A schema operation a dialect cannot express as written. Nothing is
/// approximated: the operation must be changed, or written as SQL.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[must_use]
#[non_exhaustive]
pub enum SchemaError {
    /// `CREATE TABLE` without columns.
    #[error("table `{0}` has no columns")]
    NoColumns(&'static str),
    /// A `CREATE TABLE` primary or foreign key names a column the table does
    /// not have. Alterations of existing tables carry no column list to
    /// check against; the server rejects those.
    #[error("table `{table}` has no column `{column}`")]
    UnknownColumn {
        /// The table.
        table: &'static str,
        /// The missing column.
        column: &'static str,
    },
    /// A column kind this dialect cannot store.
    #[error("{dialect:?} cannot store column `{column}` of kind {kind}: {reason}")]
    UnsupportedType {
        /// The column.
        column: &'static str,
        /// The kind's name.
        kind: &'static str,
        /// The dialect.
        dialect: DialectId,
        /// Why the dialect lacks it.
        reason: &'static str,
    },
    /// `VarChar(0)`, `VarBinary(0)`, `Binary(0)` or an impossible decimal.
    #[error("column `{column}` has an invalid type {ty:?}")]
    InvalidType {
        /// The column.
        column: &'static str,
        /// The type.
        ty: ColumnType,
    },
    /// A length beyond the longest this dialect stores for the type, such as
    /// MySQL `VARBINARY` over 65,535 bytes.
    #[error("{dialect:?} cannot store column `{column}` of type {ty:?}: at most {max} bytes fit")]
    TypeLength {
        /// The column.
        column: &'static str,
        /// The type.
        ty: ColumnType,
        /// The dialect.
        dialect: DialectId,
        /// The longest length the dialect stores.
        max: u32,
    },
    /// A column whose type needs a length check on this dialect, such as
    /// `Binary(N)` on MySQL, in a foreign key that cascades or sets null:
    /// MySQL refuses the check there (error 3823), and without it short
    /// values would be stored.
    #[error(
        "{dialect:?} cannot check the length of column `{column}` of type {ty:?}: it is in a foreign key with a referential action"
    )]
    LengthCheckedKey {
        /// The column.
        column: &'static str,
        /// The type.
        ty: ColumnType,
        /// The dialect.
        dialect: DialectId,
    },
    /// A label of an enum column that this dialect would not store as
    /// written.
    #[error("{dialect:?} cannot store the label `{label}` of column `{column}`: {reason}")]
    EnumLabel {
        /// The column.
        column: &'static str,
        /// The label.
        label: String,
        /// The dialect.
        dialect: DialectId,
        /// What the dialect would do with it.
        reason: LabelRefusal,
    },
    /// A set column of an enum that is only named, where the dialect lists its
    /// labels and no step before tells them.
    #[error(
        "{dialect:?} lists the labels of column `{column}`, but no earlier migration creates the enum `{ty}`"
    )]
    UnknownEnum {
        /// The column.
        column: &'static str,
        /// The enum.
        ty: TypeRef,
        /// The dialect.
        dialect: DialectId,
    },
    /// A decimal column without a precision, as `ColumnType::from(SqlType::Decimal)`
    /// makes: only `Decimal<P, S>` declares one.
    #[error(
        "column `{column}` is a decimal without a precision and scale: declare it as `Decimal<P, S>`"
    )]
    UndeclaredDecimal {
        /// The column.
        column: &'static str,
    },
    /// A decimal with more digits than this dialect stores exactly: SQLite
    /// keeps a decimal as a scaled 64-bit integer, which holds 18 digits.
    #[error(
        "{dialect:?} cannot store column `{column}` as NUMERIC({precision},{scale}) exactly: \
         it holds at most {max} digits"
    )]
    DecimalPrecision {
        /// The column.
        column: &'static str,
        /// The declared precision.
        precision: u8,
        /// The declared scale.
        scale: u8,
        /// The dialect.
        dialect: DialectId,
        /// The most digits the dialect stores exactly.
        max: u8,
    },
    /// An identity column of a non-integer type, or with a default.
    #[error("identity column `{0}` needs an integer type and no default")]
    IdentityType(&'static str),
    /// An identity column that is not the table's whole primary key.
    #[error("identity column `{0}` must be the table's whole primary key")]
    IdentityKey(&'static str),
    /// More than one identity column in a table.
    #[error("table `{0}` has more than one identity column")]
    SeveralIdentities(&'static str),
    /// A database-generated column without a default to generate it.
    #[error("column `{0}` is generated by the database but has no default")]
    MissingDefault(&'static str),
    /// A default value with no safe literal form on this dialect.
    #[error("the default of column `{column}` cannot be written as a {dialect:?} literal")]
    Default {
        /// The column.
        column: &'static str,
        /// The dialect.
        dialect: DialectId,
    },
    /// [`ColumnDefault::Now`](rupa_core::schema::ColumnDefault::Now) on a
    /// column that holds no date or time.
    #[error(
        "column `{column}` of type {ty:?} cannot default to now: only `Date`, `Time`, `Timestamp` and `TimestampTz` can"
    )]
    NowDefault {
        /// The column.
        column: &'static str,
        /// The type.
        ty: ColumnType,
    },
    /// A current time keyword as a default, such as `CURRENT_TIMESTAMP`, that
    /// is stored in another form than bound values of the column's type.
    #[error(
        "the default `{sql}` of column `{column}` stores text on {dialect:?} that is not in the form bound values of the column have: in a new migration use `ColumnDefault::Now` (`default = now`), in one that is already applied `ColumnDefault::Verbatim` (`default = verbatim(\"..\")`), which keeps its checksum"
    )]
    RawNowDefault {
        /// The column.
        column: &'static str,
        /// The default.
        sql: &'static str,
        /// The dialect.
        dialect: DialectId,
    },
    /// A table or column comment with no safe literal form on this dialect:
    /// text with a NUL or, on MySQL, a backslash.
    #[error(
        "the comment of {} cannot be written as a {dialect:?} literal",
        commented(.table, .column.as_deref())
    )]
    Comment {
        /// The table.
        table: TableRef,
        /// The commented column, or `None` for the table's own comment.
        column: Option<&'static str>,
        /// The dialect.
        dialect: DialectId,
    },
    /// A comment longer than MySQL keeps. A server outside strict mode cuts
    /// such text and only warns, so it is refused before anything is sent.
    #[error(
        "the comment of {} is longer than the {limit} characters MySQL keeps",
        commented(.table, .column.as_deref())
    )]
    CommentLength {
        /// The table.
        table: TableRef,
        /// The commented column, or `None` for the table's own comment.
        column: Option<&'static str>,
        /// The longest comment, in characters.
        limit: usize,
    },
    /// A comment with a character above U+FFFF, which MySQL stores as
    /// `utf8mb3` and replaces with `?`, warning only, even in strict mode.
    #[error(
        "the comment of {} has U+{:04X}, which MySQL cannot keep above U+FFFF",
        commented(.table, .column.as_deref()),
        u32::from(*.character)
    )]
    CommentCharacter {
        /// The table.
        table: TableRef,
        /// The commented column, or `None` for the table's own comment.
        column: Option<&'static str>,
        /// The first character MySQL cannot keep.
        character: char,
    },
    /// A column this dialect cannot add to an existing table.
    #[error("{dialect:?} cannot add column `{column}`: {reason}")]
    AddColumn {
        /// The column.
        column: &'static str,
        /// The dialect.
        dialect: DialectId,
        /// What the dialect requires.
        reason: &'static str,
    },
    /// A primary key or `UNIQUE` column of a type this dialect cannot index
    /// without a length.
    #[error(
        "{dialect:?} cannot use column `{column}` of type {ty:?} in a key; use `VarChar` or `VarBinary`"
    )]
    Unindexable {
        /// The column.
        column: &'static str,
        /// The type.
        ty: ColumnType,
        /// The dialect.
        dialect: DialectId,
    },
    /// A foreign key whose column count differs from the referenced key's.
    #[error("a foreign key of table `{0}` does not match the referenced key's columns")]
    ForeignKeyArity(&'static str),
    /// A SQLite foreign key into another attached database.
    #[error("SQLite foreign keys of table `{0}` cannot reference another schema")]
    CrossSchemaReference(&'static str),
    /// An index without columns.
    #[error("index `{0}` has no columns")]
    EmptyIndex(&'static str),
    /// A constraint without columns.
    #[error("constraint `{0}` has no columns")]
    EmptyConstraint(&'static str),
    /// A constraint added to or dropped from an existing table on a dialect
    /// that cannot alter constraints.
    #[error("{dialect:?} cannot {change} constraint `{constraint}` on an existing table")]
    ConstraintAlteration {
        /// The constraint.
        constraint: &'static str,
        /// The dialect.
        dialect: DialectId,
        /// What was attempted.
        change: ConstraintChange,
    },
    /// A column of an index or `UNIQUE` constraint whose handle was declared
    /// for another table, which would index a same-named column of the wrong
    /// table.
    #[error(
        "`{object}` names column `{column}` of table `{}`, but belongs to table `{}`",
        qualified(.recorded),
        qualified(.expected)
    )]
    ForeignColumn {
        /// The index or constraint.
        object: &'static str,
        /// The column.
        column: &'static str,
        /// The table the column's handle was declared for.
        recorded: TableRef,
        /// The table the index or constraint belongs to.
        expected: TableRef,
    },
    /// An index this dialect cannot build as declared.
    #[error("{dialect:?} cannot build index `{index}`: {reason}")]
    Index {
        /// The index.
        index: &'static str,
        /// The dialect.
        dialect: DialectId,
        /// What the dialect refuses.
        reason: IndexRefusal,
    },
    /// A `UNIQUE` constraint over a column with an operator class: only an
    /// index can name a class.
    #[error(
        "constraint `{constraint}` cannot name an operator class for column `{column}`; use a unique index"
    )]
    ConstraintClass {
        /// The constraint.
        constraint: &'static str,
        /// The classed column.
        column: &'static str,
    },
    /// An expression of a schema object that DDL cannot hold.
    #[error("{dialect:?} cannot use the expression of `{object}`: {reason}")]
    Expression {
        /// The schema object (index, constraint) holding the expression.
        object: &'static str,
        /// The dialect.
        dialect: DialectId,
        /// What DDL refuses.
        reason: ExprRefusal,
    },
    /// A `create_type` of something no step can create: an enum without a
    /// PostgreSQL name, an array or a set.
    #[error("cannot create {what} as a type: only a named enum or a composite is one")]
    UncreatableType {
        /// What was to be created.
        what: Uncreatable,
    },
    /// A change of a type that this version of rupa-sql does not know.
    #[error("this version of rupa-sql does not know the change of type `{0}`")]
    UnknownTypeChange(TypeRef),
    /// A label of an enum type that PostgreSQL would not store as written.
    #[error("enum `{ty}` cannot have the label `{label}`: {reason}")]
    TypeLabel {
        /// The enum.
        ty: TypeRef,
        /// The label.
        label: &'static str,
        /// What PostgreSQL would do with it.
        reason: LabelRefusal,
    },
}

/// What an alteration of an existing table's constraints attempted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConstraintChange {
    /// `ADD CONSTRAINT`.
    Add,
    /// `DROP CONSTRAINT`.
    Drop,
}

impl std::fmt::Display for ConstraintChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Add => "add",
            Self::Drop => "drop",
        })
    }
}

pub(super) fn qualified(table: &TableRef) -> String {
    match table.schema {
        Some(schema) => format!("{schema}.{}", table.name),
        None => table.name.to_owned(),
    }
}

fn commented(table: &TableRef, column: Option<&str>) -> String {
    let table = qualified(table);

    match column {
        Some(column) => format!("column `{column}` of table `{table}`"),
        None => format!("table `{table}`"),
    }
}
