//! Index definitions: a kind, typed columns, operator classes and
//! uniqueness.
//!
//! Kinds and classes are designed around PostgreSQL. A dialect that cannot
//! build a kind or class refuses it when the plan is rendered, before any
//! target is acquired; which columns a kind or class accepts is checked by
//! the compiler ([`IndexableBy`], [`IndexableWith`]). This module holds the
//! mechanism only: dialect-specific classes, such as PostgreSQL's trigram
//! classes, live with that dialect (`rupa_migrate::postgres`).

mod class;
mod kinds;
mod part;

use std::marker::PhantomData;

use super::DdlExpr;
use crate::column::{Column, Dynamic, JsonKind, Scalar};
use crate::dialect::DialectId;
use crate::entity::Relation;
use crate::expr::IntoCondition;
use crate::ir::TableRef;
use crate::scope::Within;

pub use class::{
    ClassSupport, IndexableColumnWith, IndexableWith, JsonOpClass, OpClass, OperatorClass,
};
pub use kinds::{BTree, Gin, Gist, Hash};
pub use part::{ExprResult, IndexColumn, IndexExpr, IndexPart, IndexableExpr};

/// How a dialect writes an index kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IndexSupport {
    /// The dialect's default index method: nothing is written.
    Default,
    /// An explicit `USING <method>` clause.
    Using(&'static str),
    /// The dialect cannot build the kind, for the given reason.
    Unsupported(&'static str),
}

/// The data behind an index kind: its name and, per dialect, how it is
/// written and what it allows. Plain data, so an [`Index`] can be compared
/// and checksummed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IndexMethod {
    /// The kind's stable name.
    pub name: &'static str,
    /// Support on PostgreSQL.
    pub postgres: IndexSupport,
    /// Support on MySQL.
    pub mysql: IndexSupport,
    /// Support on SQLite.
    pub sqlite: IndexSupport,
    /// Whether the kind can enforce uniqueness.
    pub unique: bool,
    /// Whether the kind can cover several columns.
    pub multi_column: bool,
}

impl IndexMethod {
    /// A kind no dialect supports yet, covering several columns but not
    /// enforcing uniqueness.
    pub const fn new(name: &'static str) -> Self {
        const NONE: IndexSupport = IndexSupport::Unsupported("no dialect support is declared");

        Self {
            name,
            postgres: NONE,
            mysql: NONE,
            sqlite: NONE,
            unique: false,
            multi_column: true,
        }
    }

    /// Sets how PostgreSQL writes the kind.
    pub const fn postgres(mut self, support: IndexSupport) -> Self {
        self.postgres = support;

        self
    }

    /// Sets how MySQL writes the kind.
    pub const fn mysql(mut self, support: IndexSupport) -> Self {
        self.mysql = support;

        self
    }

    /// Sets how SQLite writes the kind.
    pub const fn sqlite(mut self, support: IndexSupport) -> Self {
        self.sqlite = support;

        self
    }

    /// The kind can enforce uniqueness.
    pub const fn supports_unique(mut self) -> Self {
        self.unique = true;

        self
    }

    /// The kind covers exactly one column.
    pub const fn single_column(mut self) -> Self {
        self.multi_column = false;

        self
    }

    /// How `dialect` writes the kind. A dialect without index DDL refuses it.
    pub const fn support(&self, dialect: DialectId) -> IndexSupport {
        match dialect {
            DialectId::Postgres => self.postgres,
            DialectId::MySql => self.mysql,
            DialectId::Sqlite => self.sqlite,
            _ => IndexSupport::Unsupported("the dialect has no index DDL"),
        }
    }
}

/// An index kind: a type that names an access method (`BTree`, `Gin`, or
/// your own) and, through [`IndexableBy`], the column types it accepts.
///
/// ```
/// use rupa_core::schema::{IndexKind, IndexMethod, IndexSupport, IndexableBy};
///
/// struct Brin;
///
/// impl IndexKind for Brin {
///     const METHOD: IndexMethod =
///         IndexMethod::new("brin").postgres(IndexSupport::Using("brin"));
/// }
///
/// impl IndexableBy<Brin> for i64 {}
/// ```
pub trait IndexKind: Sized + 'static {
    /// The kind's data.
    const METHOD: IndexMethod;

    /// An index of this kind over one column of entity `E`, which must hold
    /// a type the kind accepts.
    fn on<E: Relation, T, C: IndexableColumn<Self, T>>(
        name: &'static str,
        column: Column<E, T, C>,
    ) -> IndexBuilder<Self, E> {
        IndexBuilder {
            index: Index::new(name, E::TABLE, [IndexColumn::of_relation(column)])
                .method(Self::METHOD),
            _p: PhantomData,
        }
    }

    /// An index of this kind over one column of entity `E`, compared through
    /// operator class `O`, which must belong to the kind and accept the
    /// column's type. The class comes first, so a column it does not accept
    /// is reported as such: `Gin::on_with("posts_title", TrgmOps, Post::TITLE)`.
    fn on_with<O: OpClass<Self>, E: Relation, T, C: IndexableColumnWith<O, T>>(
        name: &'static str,
        _class: O,
        column: Column<E, T, C>,
    ) -> IndexBuilder<Self, E> {
        IndexBuilder {
            index: Index::new(
                name,
                E::TABLE,
                [IndexColumn::of_relation(column).class(O::CLASS)],
            )
            .method(Self::METHOD),
            _p: PhantomData,
        }
    }

    /// An index of this kind over one column of a table named only by the
    /// handle ([`Column::dynamic`]), compared through operator class `O`.
    fn on_dynamic_with<O: OpClass<Self>, T, C: IndexableColumnWith<O, T>>(
        name: &'static str,
        _class: O,
        column: Column<Dynamic, T, C>,
    ) -> IndexBuilder<Self, Dynamic> {
        IndexBuilder {
            index: Index::new(
                name,
                column.declared_table(),
                [IndexColumn::of(column).class(O::CLASS)],
            )
            .method(Self::METHOD),
            _p: PhantomData,
        }
    }

    /// An index of this kind over one column of a table named only by the
    /// handle ([`Column::dynamic`]), which must hold a type the kind accepts.
    fn on_dynamic<T, C: IndexableColumn<Self, T>>(
        name: &'static str,
        column: Column<Dynamic, T, C>,
    ) -> IndexBuilder<Self, Dynamic> {
        IndexBuilder {
            index: Index::new(name, column.declared_table(), [IndexColumn::of(column)])
                .method(Self::METHOD),
            _p: PhantomData,
        }
    }

    /// An index of this kind over one expression of entity `E`, which must
    /// evaluate to a type the kind accepts. The expression names its entity
    /// through its columns: `BTree::on_expr("users_email", lower(User::EMAIL))`.
    /// One over another entity's columns fails to compile.
    fn on_expr<E: Relation>(
        name: &'static str,
        expr: impl IndexableExpr<Self, Scope: Within<E>>,
    ) -> IndexBuilder<Self, E> {
        IndexBuilder {
            index: Index {
                parts: vec![expr.into_part::<E>().into()],
                ..Index::new(name, E::TABLE, [])
            }
            .method(Self::METHOD),
            _p: PhantomData,
        }
    }
}

/// Marks a column type `Self` as indexable by kind `K`: `GIN` over an
/// integer, for one, does not compile.
#[diagnostic::on_unimplemented(
    message = "`{Self}` values (a column or an expression result) cannot be indexed by `{K}`",
    label = "not accepted by this index kind",
    note = "implement `IndexableBy<{K}>` for the type if the kind can index it"
)]
pub trait IndexableBy<K: IndexKind> {}

/// Marks an index kind that indexes JSON documents of any type: `BTree`
/// (whole-document equality and order on PostgreSQL `jsonb` and SQLite text;
/// MySQL refuses it at preflight), `Hash` (whole-document equality, PostgreSQL
/// only) and `Gin`. JSON columns, [`Json<T>`](crate::Json) and
/// `#[column(json)]` alike, are accepted by exactly the kinds that implement
/// this.
pub trait JsonIndexKind: IndexKind {}

/// Whether a column handle of kind `Self` ([`Scalar`] or [`JsonKind`]) holding
/// `T` can be indexed by `K`: scalar columns through [`IndexableBy`], JSON
/// columns through [`JsonIndexKind`].
#[diagnostic::on_unimplemented(
    message = "a `{T}` column of kind `{Self}` cannot be indexed by `{K}`",
    label = "not accepted by this index kind",
    note = "scalar types need `IndexableBy<{K}>`; JSON columns need `{K}: JsonIndexKind`"
)]
pub trait IndexableColumn<K: IndexKind, T> {}

impl<K: IndexKind, T: IndexableBy<K>> IndexableColumn<K, T> for Scalar {}

impl<K: JsonIndexKind, T> IndexableColumn<K, T> for JsonKind {}

/// `CREATE [UNIQUE] INDEX`. Parts carry their types: MySQL refuses unbounded
/// `Text`, `Bytes` and `Json` in an index, which only rendering can tell.
#[derive(Debug, Clone, PartialEq)]
pub struct Index {
    /// The index name.
    pub name: &'static str,
    /// The indexed table.
    pub table: TableRef,
    /// The index kind.
    pub kind: IndexMethod,
    /// The indexed columns and expressions, in order.
    pub parts: Vec<IndexPart>,
    /// Whether indexed values must be unique.
    pub unique: bool,
    /// The conditions rows must meet to be indexed (a partial index),
    /// ANDed in order. Each keeps its own scope, so an unchecked condition
    /// stays unchecked and a checked one is checked against its own entity.
    pub predicates: Vec<DdlExpr>,
}

impl Index {
    /// A B-tree index named `name` over `columns` of `table`, for tables
    /// written as literals. Typed handles check more: see [`IndexKind::on`].
    pub fn new(
        name: &'static str,
        table: TableRef,
        columns: impl IntoIterator<Item = IndexColumn>,
    ) -> Self {
        Self {
            name,
            table,
            kind: BTree::METHOD,
            parts: columns.into_iter().map(IndexPart::from).collect(),
            unique: false,
            predicates: Vec::new(),
        }
    }

    /// The indexed columns, skipping expressions.
    pub fn columns(&self) -> impl Iterator<Item = &IndexColumn> {
        self.parts.iter().filter_map(|part| match part {
            IndexPart::Column(column) => Some(column),
            IndexPart::Expr(_) => None,
        })
    }

    /// A B-tree index named `name` over one entity column.
    pub fn on<E: Relation, T, C: IndexableColumn<BTree, T>>(
        name: &'static str,
        column: Column<E, T, C>,
    ) -> Self {
        BTree::on(name, column).into()
    }

    /// A B-tree index named `name` over one column of a table named only by
    /// the handle ([`Column::dynamic`]).
    pub fn on_dynamic<T, C: IndexableColumn<BTree, T>>(
        name: &'static str,
        column: Column<Dynamic, T, C>,
    ) -> Self {
        BTree::on_dynamic(name, column).into()
    }

    /// A B-tree index named `name` over one expression of entity `E`.
    pub fn on_expr<E: Relation>(
        name: &'static str,
        expr: impl IndexableExpr<BTree, Scope: Within<E>>,
    ) -> Self {
        BTree::on_expr::<E>(name, expr).into()
    }

    /// Sets the index kind, unchecked: prefer [`IndexKind::on`].
    pub fn method(mut self, kind: IndexMethod) -> Self {
        self.kind = kind;

        self
    }

    /// Makes indexed values unique.
    pub fn unique(mut self) -> Self {
        self.unique = true;

        self
    }

    /// Indexes only the rows meeting `predicate`, unchecked: prefer
    /// [`IndexBuilder::filter`]. Repeated calls are ANDed, as in queries,
    /// and each condition is checked against its own scope.
    pub fn filter(mut self, predicate: DdlExpr) -> Self {
        self.predicates.push(predicate);

        self
    }
}

/// An index of kind `K` over columns of entity `E`, each checked against the
/// kind. Becomes an [`Index`] where one is expected.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexBuilder<K, E> {
    index: Index,
    _p: PhantomData<fn() -> (K, E)>,
}

impl<K: IndexKind, E: Relation> IndexBuilder<K, E> {
    /// Adds a column the kind accepts.
    pub fn and<T, C: IndexableColumn<K, T>>(mut self, column: Column<E, T, C>) -> Self {
        self.index
            .parts
            .push(IndexColumn::of_relation(column).into());

        self
    }

    /// Adds a column compared through operator class `O`, which must belong
    /// to the kind and accept the column's type.
    pub fn and_with<O: OpClass<K>, T, C: IndexableColumnWith<O, T>>(
        mut self,
        _class: O,
        column: Column<E, T, C>,
    ) -> Self {
        self.index
            .parts
            .push(IndexColumn::of_relation(column).class(O::CLASS).into());

        self
    }

    /// Adds an expression over the entity's columns that the kind accepts.
    /// One over another entity's columns fails to compile.
    pub fn and_expr(mut self, expr: impl IndexableExpr<K, Scope: Within<E>>) -> Self {
        self.index.parts.push(expr.into_part::<E>().into());

        self
    }

    /// Indexes only the rows meeting `condition`, which may name the
    /// entity's columns only: one over another entity's columns fails to
    /// compile. Repeated calls are ANDed, as in queries. Dialects without
    /// partial indexes (MySQL) refuse the index when it is rendered.
    pub fn filter(mut self, condition: impl IntoCondition<Scope: Within<E>>) -> Self {
        self.index = self
            .index
            .filter(DdlExpr::of::<E, bool>(condition.into_condition()));

        self
    }
}

impl<K: IndexKind> IndexBuilder<K, Dynamic> {
    /// Adds a column the kind accepts. One of another table is refused when
    /// the index is rendered.
    pub fn and<T, C: IndexableColumn<K, T>>(mut self, column: Column<Dynamic, T, C>) -> Self {
        self.index.parts.push(IndexColumn::of(column).into());

        self
    }

    /// Adds a column compared through operator class `O`. One of another
    /// table is refused when the index is rendered.
    pub fn and_with<O: OpClass<K>, T, C: IndexableColumnWith<O, T>>(
        mut self,
        _class: O,
        column: Column<Dynamic, T, C>,
    ) -> Self {
        self.index
            .parts
            .push(IndexColumn::of(column).class(O::CLASS).into());

        self
    }

    /// Indexes only the rows meeting `condition`. Columns the condition names
    /// are checked against the index's table when the index is rendered.
    pub fn filter(mut self, condition: impl IntoCondition) -> Self {
        self.index = self
            .index
            .filter(DdlExpr::new(condition.into_condition().into_node()));

        self
    }
}

impl<K, E> IndexBuilder<K, E> {
    /// Makes indexed values unique.
    pub fn unique(mut self) -> Self {
        self.index.unique = true;

        self
    }

    /// The finished index.
    pub fn build(self) -> Index {
        self.index
    }
}

impl<K, E> From<IndexBuilder<K, E>> for Index {
    fn from(builder: IndexBuilder<K, E>) -> Self {
        builder.index
    }
}

#[cfg(test)]
mod tests;
