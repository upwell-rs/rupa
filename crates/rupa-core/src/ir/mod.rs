//! Untyped, dialect-free query IR.
//!
//! Invariants:
//! - Data enters only through the three parameter leaves: [`ExprNode::Param`]
//!   (a slot of the values bound with the statement), [`ExprNode::Value`] (a
//!   value carried in the tree) and [`ExprNode::Const`] (a constant of the
//!   statement). All three render as bound parameters. Every other string in
//!   the IR (identifiers, operators, function names, JSON keys, raw SQL
//!   fragments) is `&'static str`: author-controlled source text, never
//!   runtime input.
//! - Raw SQL is the one exception. [`RawPart::Ident`] holds a name chosen at
//!   run time, which renderers check and quote. [`RawPart::Unchecked`] holds
//!   SQL text made at run time, which nothing checks: it is the only way such
//!   text enters a statement. SQL holding either is kept in no cache.
//! - A DSL lowering sees the statement's structure and its constants, never a
//!   bound value: [`DslCall::lower`] hands it every [`ExprNode::Value`] as a
//!   [`ExprNode::Param`] slot.
//! - DSL function calls stay un-lowered ([`ExprNode::Dsl`]) until rendering, so a
//!   statement can be rendered for any dialect or evaluated by the memory backend.
//! - Column references name their source by [`SourceId`], not by table, and
//!   projections are positional. Joins number their sources in order
//!   ([`FromClause::Join`]). A column a typed handle wrote also records its
//!   table, and [`Statement::check_sources`] refuses one whose table is not
//!   its source's before any backend runs the statement.

mod aggregate;
mod conflict;
mod correlation;
mod dsl;
mod grouping;
mod lock;
mod slots;
mod sources;
mod subquery;
mod tx;

use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};

use crate::value::{SqlType, Value};

pub use aggregate::{Aggregate, AggregateArg, AggregateFn, Window};
pub(crate) use conflict::KeyProof;
pub use conflict::{ConflictAction, ConflictReport, ConflictTarget, OnConflict};
pub use dsl::{DslCall, DslConstant, DslFnDef, EvalFn, LowerFn};
pub use lock::{LockAction, LockScope, LockStatement, LockWait};
pub use slots::{Binding, UnboundSlot};
pub use subquery::{Subquery, SubqueryKind};
pub use tx::{IsolationLevel, TxAccess, TxOptions, TxStatement};

#[derive(Debug, Clone, PartialEq)]
/// One statement.
pub enum Statement {
    /// `SELECT`.
    Select(Select),
    /// `SELECT EXISTS (SELECT 1 FROM .. WHERE ..)`; yields one boolean row.
    Exists(Select),
    /// `SELECT COUNT(*) FROM (<select>) AS ..`: how many rows the select
    /// yields, one per group when it is grouped; yields one integer row.
    Count(Select),
    /// `INSERT`.
    Insert(Insert),
    /// `UPDATE`.
    Update(Update),
    /// `DELETE`.
    Delete(Delete),
    /// Raw SQL: fragments, names and bound parameters.
    Raw(RawSql),
    /// Applies a security context inside the current transaction
    /// (transaction-local settings). Requires `Capability::NativeRls`.
    ApplySecurity(crate::security::SecurityContext),
    /// Takes or releases an advisory lock. Requires `Capability::AdvisoryLocks`.
    Lock(LockStatement),
}

#[derive(Debug, Clone, Copy)]
/// A table, optionally schema-qualified, and its primary key when known.
///
/// Two references to the same schema and name are equal whatever keys they
/// know: the key describes the table, it doesn't name another one.
pub struct TableRef {
    /// The schema (`None`: the connection's default).
    pub schema: Option<&'static str>,
    /// The table name.
    pub name: &'static str,
    /// The primary key's columns, empty when unknown (a table known only by
    /// name). A select grouped by every one of them reads any column of
    /// this table, which the key determines (functional dependence).
    ///
    /// A reference to the slice keeps a `TableRef` (held by every column
    /// reference of the IR) one pointer wider, not two.
    pub primary_key: &'static &'static [&'static str],
}

impl TableRef {
    /// A table in the default schema.
    pub const fn new(name: &'static str) -> Self {
        Self {
            schema: None,
            name,
            primary_key: &NO_KEY,
        }
    }

    /// A table in `schema`.
    pub const fn with_schema(schema: &'static str, name: &'static str) -> Self {
        Self {
            schema: Some(schema),
            name,
            primary_key: &NO_KEY,
        }
    }

    /// This table, whose primary key is `columns`:
    ///
    /// ```
    /// use rupa_core::ir::TableRef;
    ///
    /// const KEY: &[&str] = &["tenant", "id"];
    /// const ACCOUNTS: TableRef = TableRef::new("accounts").with_primary_key(&KEY);
    ///
    /// assert_eq!(*ACCOUNTS.primary_key, ["tenant", "id"]);
    /// ```
    pub const fn with_primary_key(self, columns: &'static &'static [&'static str]) -> Self {
        Self {
            primary_key: columns,
            ..self
        }
    }
}

/// The key of a table known only by name.
const NO_KEY: &[&str] = &[];

impl PartialEq for TableRef {
    fn eq(&self, other: &Self) -> bool {
        self.schema == other.schema && self.name == other.name
    }
}

impl Eq for TableRef {}

impl Hash for TableRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.schema.hash(state);
        self.name.hash(state);
    }
}

/// `schema.name`, or `name` in the default schema; unquoted, for messages.
impl fmt::Display for TableRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(schema) = self.schema {
            write!(f, "{schema}.")?;
        }

        f.write_str(self.name)
    }
}

/// Index of a row source within a statement: the base table is `SourceId(0)`,
/// the n-th join `SourceId(n)`. Statements without joins only use `SourceId(0)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SourceId(pub u16);

/// Deliberately exhaustive: a new kind of row source must break every
/// renderer's match.
#[derive(Debug, Clone, PartialEq)]
pub enum FromClause {
    /// A single table.
    Table(TableRef),
    /// A base table (`SourceId(0)`) joined with further tables, which are
    /// numbered `SourceId(1)`, `SourceId(2)`, .. in order.
    Join {
        /// The first source.
        base: TableRef,
        /// The joined sources, in order.
        joins: Vec<Join>,
    },
}

impl FromClause {
    /// The number of row sources.
    pub fn source_count(&self) -> usize {
        match self {
            FromClause::Table(_) => 1,
            FromClause::Join { joins, .. } => 1 + joins.len(),
        }
    }

    /// The table of source `id`, if it exists.
    pub fn source(&self, id: SourceId) -> Option<TableRef> {
        match (self, id.0) {
            (FromClause::Table(t), 0) | (FromClause::Join { base: t, .. }, 0) => Some(*t),
            (FromClause::Table(_), _) => None,
            (FromClause::Join { joins, .. }, n) => joins.get(usize::from(n) - 1).map(|j| j.table),
        }
    }
}

/// Deliberately exhaustive, like [`FromClause`]: `RIGHT`/`FULL` would need
/// capabilities (MySQL has no `FULL JOIN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JoinKind {
    /// `INNER JOIN`: only rows with a match.
    Inner,
    /// `LEFT JOIN`: every row of the earlier sources; the joined source's
    /// columns are `NULL` where nothing matches.
    Left,
}

#[derive(Debug, Clone, PartialEq)]
/// One joined source.
pub struct Join {
    /// Inner or left.
    pub kind: JoinKind,
    /// The joined table.
    pub table: TableRef,
    /// The join condition. It may refer to this source and every earlier one.
    pub on: ExprNode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// A column of one of the statement's row sources.
pub struct ColumnRef {
    /// Which source.
    pub source: SourceId,
    /// The column name.
    pub name: &'static str,
    /// The table the column belongs to, when it came from a typed handle
    /// (an entity's, a `rupa::table!` marker's or [`Column::dynamic`]).
    /// Rendering, caching and evaluation never read it: it lets
    /// [`Statement::check_sources`] refuse a column of a table other than
    /// its source's, and a schema object a column of another table.
    ///
    /// `None` (columns the builders write themselves, and
    /// [`ColumnRef::new`] or [`ColumnRef::of`] by hand) is never refused:
    /// the column is taken to belong to the source it names.
    ///
    /// [`Column::dynamic`]: crate::column::Column::dynamic
    pub table: Option<TableRef>,
    /// How many statements out the column's source is: 0 for the statement
    /// the column is in, 1 for the statement a subquery is nested in
    /// ([`Column::outer`]), and so on. A column of an enclosing statement
    /// makes its subquery correlated.
    ///
    /// [`Column::outer`]: crate::column::Column::outer
    pub depth: u8,
}

impl ColumnRef {
    /// A column of the statement's first (or only) table.
    pub const fn new(name: &'static str) -> Self {
        Self::of(SourceId(0), name)
    }

    /// A column of source `source`.
    pub const fn of(source: SourceId, name: &'static str) -> Self {
        Self {
            source,
            name,
            table: None,
            depth: 0,
        }
    }

    /// The same column, of the statement one further out: what a subquery
    /// reads of the statement it is nested in.
    ///
    /// # Panics
    ///
    /// Past 255 statements out.
    pub const fn outer(mut self) -> Self {
        assert!(
            self.depth < u8::MAX,
            "a column more than 255 statements out"
        );
        self.depth += 1;

        self
    }

    /// The same column, one statement further in: as the enclosing
    /// statement reads it, for a column with a `depth` above 0.
    pub const fn inward(mut self) -> Self {
        self.depth = self.depth.saturating_sub(1);

        self
    }

    /// The same column, recorded as belonging to `table`.
    pub const fn in_table(mut self, table: TableRef) -> Self {
        self.table = Some(table);

        self
    }
}

#[derive(Debug, Clone, PartialEq)]
/// A `SELECT`.
pub struct Select {
    /// The rows' source.
    pub from: FromClause,
    /// Rows are decoded by position against this list: columns, and in a
    /// grouped select, grouped expressions and aggregates.
    pub projection: Vec<ExprNode>,
    /// The `WHERE` condition.
    pub filter: Option<ExprNode>,
    /// `GROUP BY` keys. A select with keys, a `HAVING` condition or an
    /// aggregate outside a window is grouped: it yields a row per group
    /// (one group over every row when there are no keys), and reads a column
    /// only through a key or an aggregate.
    pub group_by: Vec<ExprNode>,
    /// The `HAVING` condition, over each group.
    pub having: Option<ExprNode>,
    /// Sort keys, in order.
    pub order_by: Vec<OrderBy>,
    /// `LIMIT` (a bound integer).
    pub limit: Option<ExprNode>,
    /// `OFFSET` (a bound integer).
    pub offset: Option<ExprNode>,
}

#[derive(Debug, Clone, PartialEq)]
/// An `INSERT` of one or more rows with the same columns.
pub struct Insert {
    /// The target table.
    pub table: TableRef,
    /// The columns every row sets.
    pub columns: Vec<&'static str>,
    /// The rows' values, in `columns` order.
    pub rows: Vec<Vec<ExprNode>>,
    /// `RETURNING` projection: the inserted rows come back, decoded by position.
    /// Requires [`Capability::Returning`](crate::Capability::Returning).
    pub returning: Option<Vec<ColumnRef>>,
    /// What to do with a row that conflicts with an existing one on a unique
    /// key, which makes the insert an upsert. `None`: a conflict is an error.
    pub on_conflict: Option<OnConflict>,
}

#[derive(Debug, Clone, PartialEq)]
/// An `UPDATE`.
pub struct Update {
    /// The target table.
    pub table: TableRef,
    /// `column = expression` assignments.
    pub set: Vec<(&'static str, ExprNode)>,
    /// The `WHERE` condition (`None`: every row).
    pub filter: Option<ExprNode>,
}

#[derive(Debug, Clone, PartialEq)]
/// A `DELETE`.
pub struct Delete {
    /// The target table.
    pub table: TableRef,
    /// The `WHERE` condition (`None`: every row).
    pub filter: Option<ExprNode>,
}

/// Raw SQL escape hatch. Fragments are static text, unless added as
/// [`RawPart::Unchecked`]; parameters are bound and rendered with the target
/// dialect's placeholder syntax. Not portable across dialects: the SQL text
/// itself is the author's responsibility.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawSql {
    /// The fragments, names and parameters, in order.
    pub parts: Vec<RawPart>,
}

#[derive(Debug, Clone, PartialEq)]
/// A piece of raw SQL. Deliberately exhaustive: a new part must break every
/// renderer's match.
pub enum RawPart {
    /// Static SQL text.
    Sql(&'static str),
    /// One name chosen at run time, unquoted: rendered as an identifier quoted
    /// for the dialect. An empty name, or one holding NUL, doesn't render.
    Ident(Cow<'static, str>),
    /// SQL text made at run time, rendered as it is. Never user input.
    Unchecked(Cow<'static, str>),
    /// A bound parameter: slot `n` of the values bound with the statement.
    Param(Slot),
    /// A bound parameter whose value the statement carries.
    Value(Value),
}

/// A parameter slot: the position of a value among those bound with a
/// statement ([`ExprNode::Param`], [`RawPart::Param`]).
///
/// A statement built once and run many times (a repository method's) holds
/// slots, and each call binds its own values to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot(pub u16);

impl Slot {
    /// The slot's position, as an index into the bound values.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Sort direction.
pub enum Direction {
    /// Ascending, `NULL`s last (as Postgres).
    Asc,
    /// Descending, `NULL`s first (as Postgres).
    Desc,
}

#[derive(Debug, Clone, PartialEq)]
/// A sort key.
pub struct OrderBy {
    /// The expression sorted by.
    pub expr: ExprNode,
    /// Its direction.
    pub direction: Direction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Unary operators.
pub enum UnOp {
    /// `NOT`.
    Not,
    /// `IS NULL`.
    IsNull,
    /// `IS NOT NULL`.
    IsNotNull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Binary operators.
pub enum BinOp {
    /// `=`.
    Eq,
    /// `<>`.
    Ne,
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `>`.
    Gt,
    /// `>=`.
    Ge,
    /// `AND`.
    And,
    /// `OR`.
    Or,
    /// `LIKE` (case-sensitive, `\` escapes).
    Like,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// A step of a JSON path.
pub enum PathSeg {
    /// An object key.
    Key(&'static str),
    /// An array index.
    Index(u32),
}

#[derive(Debug, Clone, PartialEq)]
/// An expression.
pub enum ExprNode {
    /// A column.
    Column(ColumnRef),
    /// A bound parameter: slot `n` of the values bound with the statement.
    Param(Slot),
    /// A bound parameter whose value the tree carries: what a query built
    /// at run time holds (`User::EMAIL.eq(email)`). A DSL lowering never
    /// sees one; [`DslCall::lower`] hands it over as a [`Param`](Self::Param).
    Value(Value),
    /// A constant of the statement, bound as a parameter (inlined only in
    /// DDL, which can't bind): a DSL function's constant argument, or a
    /// constant a lowering made ([`Expr::constant`](crate::Expr::constant)).
    /// A lowering may read it.
    Const(Value),
    /// A unary operator applied to an operand.
    Unary(UnOp, Box<ExprNode>),
    /// A binary operator applied to two operands.
    Binary(BinOp, Box<ExprNode>, Box<ExprNode>),
    /// `expr [NOT] IN (list..)`.
    In {
        /// The tested expression.
        expr: Box<ExprNode>,
        /// The candidates.
        list: Vec<ExprNode>,
        /// `NOT IN` when set.
        negated: bool,
    },
    /// A row-value comparison, `(a, b) > ($1, $2)`: lexicographic, `NULL`
    /// when a `NULL` decides it. Keyset pagination renders its position
    /// with it when every key sorts the same way and none is nullable.
    RowCompare {
        /// `<`, `<=`, `>`, `>=`, `=` or `<>`.
        op: BinOp,
        /// The left row.
        left: Vec<ExprNode>,
        /// The right row, as long as the left one.
        right: Vec<ExprNode>,
    },
    /// A row-value `IN`, `(a, b) IN ((1, 2), (3, 4))`: whether the row
    /// `left` equals one of `rows`, each as long as it; `FALSE` when there
    /// is none. SQLite writes the rows as a `VALUES` list. What loading a
    /// relation over a composite key filters its rows with.
    RowIn {
        /// The tested row.
        left: Vec<ExprNode>,
        /// The candidate rows.
        rows: Vec<Vec<ExprNode>>,
    },
    /// Path into a JSON column. `as_text` selects a text result (`->>`) over JSON (`->`).
    JsonPath {
        /// The JSON column.
        column: ColumnRef,
        /// The path into it.
        path: Vec<PathSeg>,
        /// Whether the result is text (`->>`) rather than JSON (`->`).
        as_text: bool,
    },
    /// A cast to a SQL type.
    Cast(Box<ExprNode>, SqlType),
    /// Text cast to text of at most `len` characters
    /// (`.cast::<VarChar<N>>()`). Longer text keeps its first `len`
    /// characters on every dialect, as PostgreSQL's cast does.
    VarCharCast(Box<ExprNode>, u32),
    /// A DSL function call, lowered at render time.
    Dsl(DslCall),
    /// Infix operator; produced by DSL lowering.
    RawOp(&'static str, Box<ExprNode>, Box<ExprNode>),
    /// Function call; produced by DSL lowering.
    Call(&'static str, Vec<ExprNode>),
    /// A column of the row an upsert proposed for insertion (`EXCLUDED.col`).
    /// Only valid in a [`ConflictAction::Update`] assignment.
    Excluded(&'static str),
    /// An aggregate call: in a grouped select's projection, `HAVING` and
    /// ordering only, or a window aggregate in a select's projection and
    /// ordering.
    Aggregate(Box<Aggregate>),
    /// A query used as an expression: `EXISTS`, `IN` or a scalar value.
    /// Its statement has sources of its own.
    Subquery(Box<Subquery>),
}
