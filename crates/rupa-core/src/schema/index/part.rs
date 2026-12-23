use super::{IndexKind, IndexableColumn, OperatorClass};
use crate::column::{Column, JsonKind, Scalar};
use crate::entity::Relation;
use crate::expr::Expr;
use crate::ir::TableRef;
use crate::schema::{ColumnDef, ColumnSpec, ColumnType, DdlExpr};
use crate::scope::Within;
use crate::value::{ScalarColumn, SqlType};

/// The type of an indexed column nobody declared one for.
const UNTYPED: ColumnSpec = ColumnSpec::new("untyped", SqlType::Text).bounded();

/// The type an expression evaluates to, as an index part: the kind of column
/// it stands in for ([`Scalar`] or [`JsonKind`]) and its column type.
pub trait ExprResult: 'static {
    /// The column kind the result is indexed as.
    type Kind;

    /// The column type of the result.
    const COLUMN_TYPE: ColumnType;
}

impl<T: ScalarColumn> ExprResult for T {
    type Kind = Scalar;

    const COLUMN_TYPE: ColumnType = T::COLUMN_TYPE;
}

impl ExprResult for serde_json::Value {
    type Kind = JsonKind;

    const COLUMN_TYPE: ColumnType = ColumnType::Json;
}

impl ExprResult for Option<serde_json::Value> {
    type Kind = JsonKind;

    const COLUMN_TYPE: ColumnType = ColumnType::Json;
}

/// An expression that kind `K` can index, by the same rule as a column of
/// its result type.
#[diagnostic::on_unimplemented(
    message = "an expression of type `{Self}` cannot be indexed by `{K}`",
    label = "not accepted by this index kind",
    note = "scalar types need `IndexableBy<{K}>`; JSON results need `{K}: JsonIndexKind`"
)]
pub trait IndexableExpr<K: IndexKind> {
    /// The table the expression reads.
    type Scope;

    /// The index part, scoped to the columns of entity `E`.
    fn into_part<E: Relation>(self) -> IndexExpr
    where
        Self::Scope: Within<E>;
}

impl<K: IndexKind, T: ExprResult, S> IndexableExpr<K> for Expr<T, S>
where
    T::Kind: IndexableColumn<K, T>,
{
    type Scope = S;

    fn into_part<E: Relation>(self) -> IndexExpr
    where
        S: Within<E>,
    {
        IndexExpr {
            expr: DdlExpr::of::<E, T>(self),
            ty: T::COLUMN_TYPE,
        }
    }
}

/// An indexed column: its name and type, so rendering can check the type
/// against the dialect, the table its handle was declared for, so rendering
/// can refuse a column of another table, and its operator class, if any. The
/// table is not part of the checksum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IndexColumn {
    /// The column name.
    pub name: &'static str,
    /// The column type, with its length for bounded text.
    pub ty: ColumnType,
    /// The table the column's handle was declared for, if known. Rendering
    /// refuses a column recorded for a table other than the indexed one.
    pub table: Option<TableRef>,
    /// The operator class the column is indexed with, or `None` for the
    /// type's default class. Only indexes take one: a `UNIQUE` constraint
    /// over a classed column is refused when rendered.
    pub class: Option<OperatorClass>,
}

impl IndexColumn {
    /// A column named `name` of type `ty`, of no known table.
    pub const fn new(name: &'static str, ty: ColumnType) -> Self {
        Self {
            name,
            ty,
            table: None,
            class: None,
        }
    }

    /// The column `name`, whose type isn't at hand, as where a migration names
    /// it only. MySQL can't index unbounded text and bytes; for this column
    /// that is refused where the plans before it tell its type, and otherwise
    /// by the server.
    pub const fn untyped(name: &'static str) -> Self {
        Self::new(name, UNTYPED.column_type())
    }

    /// Whether the column was made [`untyped`](Self::untyped).
    pub fn is_untyped(&self) -> bool {
        self.ty == UNTYPED.column_type()
    }

    /// The same column, recorded for `table`: rendering then refuses it in
    /// an index or unique of any other table.
    pub const fn in_table(mut self, table: TableRef) -> Self {
        self.table = Some(table);

        self
    }

    /// The same column, indexed with operator class `class`, unchecked:
    /// prefer [`IndexKind::on_with`].
    pub const fn class(mut self, class: OperatorClass) -> Self {
        self.class = Some(class);

        self
    }

    /// The column a field handle of relation `E` describes, recording the
    /// handle's table, or `E`'s when the handle has none.
    pub fn of_relation<E: Relation, T, K>(column: Column<E, T, K>) -> Self {
        let table = column.table().unwrap_or(E::TABLE);

        Self::of(column).in_table(table)
    }

    /// The column a field handle describes, recording the handle's table.
    pub const fn of<E, T, K>(column: Column<E, T, K>) -> Self {
        Self {
            table: column.table(),
            ..Self::new(column.name(), column.column_type())
        }
    }
}

impl From<&ColumnDef> for IndexColumn {
    fn from(column: &ColumnDef) -> Self {
        Self::new(column.name, column.ty)
    }
}

/// An indexed expression and the type it evaluates to. MySQL refuses
/// expressions of unbounded type, which only rendering can tell.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexExpr {
    /// The expression.
    pub expr: DdlExpr,
    /// The type the expression evaluates to.
    pub ty: ColumnType,
}

/// One entry of an index key: a column or an expression. Deliberately
/// exhaustive, like [`SchemaOp`](crate::schema::SchemaOp): a new kind of part
/// must break every renderer's and every checksum encoder's match.
#[derive(Debug, Clone, PartialEq)]
pub enum IndexPart {
    /// A column.
    Column(IndexColumn),
    /// An expression over the table's columns.
    Expr(IndexExpr),
}

impl From<IndexColumn> for IndexPart {
    fn from(column: IndexColumn) -> Self {
        Self::Column(column)
    }
}

impl From<IndexExpr> for IndexPart {
    fn from(expr: IndexExpr) -> Self {
        Self::Expr(expr)
    }
}
