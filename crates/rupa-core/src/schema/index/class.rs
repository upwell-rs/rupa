//! Operator classes: how an index kind compares the values of one column.
//!
//! PostgreSQL GIN and GiST have no default class for text, and GiST none for
//! scalars without `btree_gist`. A class names itself, the kind it belongs
//! to, the extension it needs and how each dialect writes it. Like kinds,
//! classes are plain const data, so an index holding one can be compared and
//! checksummed. Extensions are never installed implicitly: a plan creates
//! them with an explicit [`SchemaOp::CreateExtension`](crate::schema::SchemaOp::CreateExtension).

use super::{Gin, Gist, IndexKind, IndexMethod};
use crate::column::{Json, JsonColumn, Scalar};
use crate::dialect::DialectId;
use crate::value::Json as JsonValue;
use crate::varchar::VarChar;

/// A database extension a schema object depends on, such as PostgreSQL's
/// `pg_trgm`. Created only by an explicit plan step
/// ([`SchemaOp::CreateExtension`](crate::schema::SchemaOp::CreateExtension)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Extension {
    /// The extension's name, written as a quoted identifier.
    pub name: &'static str,
}

impl Extension {
    /// PostgreSQL's trigram matching (`gin_trgm_ops`, `gist_trgm_ops`).
    pub const PG_TRGM: Self = Self::new("pg_trgm");

    /// PostgreSQL's B-tree-equivalent GiST classes for scalar types.
    pub const BTREE_GIST: Self = Self::new("btree_gist");

    /// The extension named `name`.
    pub const fn new(name: &'static str) -> Self {
        Self { name }
    }
}

/// How a dialect writes an operator class after its column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClassSupport {
    /// The column type's default class for the kind: nothing is written.
    /// `btree_gist` works this way, by installing default classes.
    Default,
    /// The class `name`, written as a quoted identifier after the column.
    Named(&'static str),
    /// The dialect has no such class, for the given reason.
    Unsupported(&'static str),
}

/// The data behind an operator class: its stable name, the index kind it
/// belongs to, the extension it needs and, per dialect, how it is written.
/// Plain data, so an [`Index`](super::Index) holding it can be compared and
/// checksummed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OperatorClass {
    /// The class's stable name.
    pub name: &'static str,
    /// The name of the index kind ([`IndexMethod::name`]) the class belongs
    /// to. Rendering refuses the class in an index of another kind.
    pub kind: &'static str,
    /// The extension that provides the class, if any.
    pub extension: Option<Extension>,
    /// Support on PostgreSQL.
    pub postgres: ClassSupport,
    /// Support on MySQL.
    pub mysql: ClassSupport,
    /// Support on SQLite.
    pub sqlite: ClassSupport,
}

impl OperatorClass {
    /// A class of index kind `kind` that no dialect supports yet and that
    /// needs no extension.
    pub const fn new(name: &'static str, kind: IndexMethod) -> Self {
        const NONE: ClassSupport = ClassSupport::Unsupported("no dialect support is declared");

        Self {
            name,
            kind: kind.name,
            extension: None,
            postgres: NONE,
            mysql: NONE,
            sqlite: NONE,
        }
    }

    /// The class is provided by `extension`.
    pub const fn extension(mut self, extension: Extension) -> Self {
        self.extension = Some(extension);

        self
    }

    /// Sets how PostgreSQL writes the class.
    pub const fn postgres(mut self, support: ClassSupport) -> Self {
        self.postgres = support;

        self
    }

    /// Sets how MySQL writes the class.
    pub const fn mysql(mut self, support: ClassSupport) -> Self {
        self.mysql = support;

        self
    }

    /// Sets how SQLite writes the class.
    pub const fn sqlite(mut self, support: ClassSupport) -> Self {
        self.sqlite = support;

        self
    }

    /// How `dialect` writes the class. A dialect without index DDL refuses
    /// it.
    pub const fn support(&self, dialect: DialectId) -> ClassSupport {
        match dialect {
            DialectId::Postgres => self.postgres,
            DialectId::MySql => self.mysql,
            DialectId::Sqlite => self.sqlite,
            _ => ClassSupport::Unsupported("the dialect has no index DDL"),
        }
    }
}

/// An operator class of index kind `K`: a type that names how the kind
/// compares one column's values and, through [`IndexableWith`], the column
/// types it accepts. One class type can serve several kinds, as [`TrgmOps`]
/// serves `Gin` and `Gist`.
///
/// ```
/// use rupa_core::schema::{
///     BTree, ClassSupport, IndexKind, IndexableWith, OpClass, OperatorClass,
/// };
///
/// /// `text_pattern_ops`: `LIKE 'prefix%'` under any collation.
/// struct TextPatternOps;
///
/// impl OpClass<BTree> for TextPatternOps {
///     const CLASS: OperatorClass = OperatorClass::new("text_pattern_ops", BTree::METHOD)
///         .postgres(ClassSupport::Named("text_pattern_ops"))
///         .mysql(ClassSupport::Unsupported("MySQL has no operator classes"))
///         .sqlite(ClassSupport::Unsupported("SQLite has no operator classes"));
/// }
///
/// impl IndexableWith<TextPatternOps> for String {}
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an operator class of `{K}` indexes",
    label = "not a class of this index kind",
    note = "implement `OpClass<{K}>` for the class if the kind supports it"
)]
pub trait OpClass<K: IndexKind>: Sized + 'static {
    /// The class's data.
    const CLASS: OperatorClass;
}

/// Marks a column type `Self` as indexable through operator class `O`:
/// trigrams over an integer, for one, do not compile.
#[diagnostic::on_unimplemented(
    message = "`{Self}` columns cannot be indexed with the operator class `{O}`",
    label = "not accepted by this operator class",
    note = "implement `IndexableWith<{O}>` for the type if the class can index it"
)]
pub trait IndexableWith<O> {}

/// Marks an operator class that indexes JSON documents of any type, as
/// [`JsonbPathOps`] does: JSON columns are accepted by exactly the classes
/// that implement this.
pub trait JsonOpClass {}

/// Whether a column handle of kind `Self` ([`Scalar`] or [`Json`]) holding
/// `T` can be indexed through class `O`: scalar columns through
/// [`IndexableWith`], JSON columns through [`JsonOpClass`].
#[diagnostic::on_unimplemented(
    message = "a `{T}` column of kind `{Self}` cannot be indexed with the operator class `{O}`",
    label = "not accepted by this operator class",
    note = "scalar types need `IndexableWith<{O}>`; JSON columns need `{O}: JsonOpClass`"
)]
pub trait IndexableColumnWith<O, T> {}

impl<O, T: IndexableWith<O>> IndexableColumnWith<O, T> for Scalar {}

impl<O: JsonOpClass, T> IndexableColumnWith<O, T> for Json {}

/// Trigram matching from PostgreSQL's `pg_trgm` extension:
/// `gin_trgm_ops` for `Gin` and `gist_trgm_ops` for `Gist`, over text. The
/// index serves `LIKE`, `ILIKE` and regular expressions, including patterns
/// with a leading wildcard, and the extension's similarity operators.
#[derive(Debug, Clone, Copy)]
pub struct TrgmOps;

/// PostgreSQL's `jsonb_path_ops` GIN class over JSON documents: smaller and
/// faster than the default `jsonb_ops`, but it serves containment (`@>`) and
/// JSON path matches only, not key existence.
#[derive(Debug, Clone, Copy)]
pub struct JsonbPathOps;

/// The GiST classes of PostgreSQL's `btree_gist` extension, which give
/// scalar types B-tree behaviour in a GiST index: for one, equality next to
/// a range in an exclusion constraint. The extension installs them as the
/// types' default GiST classes, so no class name is written.
#[derive(Debug, Clone, Copy)]
pub struct BtreeGist;

const MYSQL_NONE: ClassSupport = ClassSupport::Unsupported("MySQL has no operator classes");
const SQLITE_NONE: ClassSupport = ClassSupport::Unsupported("SQLite has no operator classes");

impl OpClass<Gin> for TrgmOps {
    const CLASS: OperatorClass = OperatorClass::new("gin_trgm_ops", Gin::METHOD)
        .extension(Extension::PG_TRGM)
        .postgres(ClassSupport::Named("gin_trgm_ops"))
        .mysql(MYSQL_NONE)
        .sqlite(SQLITE_NONE);
}

impl OpClass<Gist> for TrgmOps {
    const CLASS: OperatorClass = OperatorClass::new("gist_trgm_ops", Gist::METHOD)
        .extension(Extension::PG_TRGM)
        .postgres(ClassSupport::Named("gist_trgm_ops"))
        .mysql(MYSQL_NONE)
        .sqlite(SQLITE_NONE);
}

impl OpClass<Gin> for JsonbPathOps {
    const CLASS: OperatorClass = OperatorClass::new("jsonb_path_ops", Gin::METHOD)
        .postgres(ClassSupport::Named("jsonb_path_ops"))
        .mysql(MYSQL_NONE)
        .sqlite(SQLITE_NONE);
}

impl OpClass<Gist> for BtreeGist {
    const CLASS: OperatorClass = OperatorClass::new("btree_gist", Gist::METHOD)
        .extension(Extension::BTREE_GIST)
        .postgres(ClassSupport::Default)
        .mysql(MYSQL_NONE)
        .sqlite(SQLITE_NONE);
}

impl JsonOpClass for JsonbPathOps {}

impl<T: JsonColumn> IndexableWith<JsonbPathOps> for JsonValue<T> {}

impl<T: JsonColumn> IndexableWith<JsonbPathOps> for Option<JsonValue<T>> {}

impl IndexableWith<TrgmOps> for String {}

impl IndexableWith<TrgmOps> for Option<String> {}

impl<const N: usize> IndexableWith<TrgmOps> for VarChar<N> {}

impl<const N: usize> IndexableWith<TrgmOps> for Option<VarChar<N>> {}

macro_rules! btree_gist {
    ($($(#[$m:meta])* $t:ty),* $(,)?) => {$(
        $(#[$m])*
        impl IndexableWith<BtreeGist> for $t {}

        $(#[$m])*
        impl IndexableWith<BtreeGist> for Option<$t> {}
    )*};
}

btree_gist! {
    i16,
    i32,
    i64,
    f32,
    f64,
    String,
    Vec<u8>,
    #[cfg(feature = "uuid")] uuid::Uuid,
    #[cfg(feature = "chrono")] chrono::NaiveDate,
    #[cfg(feature = "chrono")] chrono::NaiveTime,
    #[cfg(feature = "chrono")] chrono::NaiveDateTime,
    #[cfg(feature = "chrono")] chrono::DateTime<chrono::Utc>,
}

impl<const N: usize> IndexableWith<BtreeGist> for VarChar<N> {}

impl<const N: usize> IndexableWith<BtreeGist> for Option<VarChar<N>> {}
