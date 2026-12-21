//! PostgreSQL's operator classes for GIN and GiST.

use rupa_core::Json;
use rupa_core::column::JsonColumn;
use rupa_core::schema::{
    ClassSupport, Gin, Gist, IndexKind, IndexableWith, JsonOpClass, OpClass, OperatorClass,
};
use rupa_core::varchar::VarChar;

use super::Extension;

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
/// types' default GiST classes, so no class name is written. `bool` is not
/// accepted: its class needs `btree_gist` 1.7 (PostgreSQL 15).
#[derive(Debug, Clone, Copy)]
pub struct BtreeGist;

const MYSQL_NONE: ClassSupport = ClassSupport::Unsupported("MySQL has no operator classes");
const SQLITE_NONE: ClassSupport = ClassSupport::Unsupported("SQLite has no operator classes");

impl OpClass<Gin> for TrgmOps {
    const CLASS: OperatorClass = OperatorClass::new("gin_trgm_ops", Gin::METHOD)
        .extension(Extension::PG_TRGM.name())
        .postgres(ClassSupport::Named("gin_trgm_ops"))
        .mysql(MYSQL_NONE)
        .sqlite(SQLITE_NONE);
}

impl OpClass<Gist> for TrgmOps {
    const CLASS: OperatorClass = OperatorClass::new("gist_trgm_ops", Gist::METHOD)
        .extension(Extension::PG_TRGM.name())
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
        .extension(Extension::BTREE_GIST.name())
        .postgres(ClassSupport::Default)
        .mysql(MYSQL_NONE)
        .sqlite(SQLITE_NONE);
}

impl JsonOpClass for JsonbPathOps {}

impl<T: JsonColumn> IndexableWith<JsonbPathOps> for Json<T> {}

impl<T: JsonColumn> IndexableWith<JsonbPathOps> for Option<Json<T>> {}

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
    rupa_core::__deps::bytes::Bytes,
    #[cfg(feature = "uuid")] rupa_core::__deps::uuid::Uuid,
    #[cfg(feature = "chrono")] rupa_core::__deps::chrono::NaiveDate,
    #[cfg(feature = "chrono")] rupa_core::__deps::chrono::NaiveTime,
    #[cfg(feature = "chrono")] rupa_core::__deps::chrono::NaiveDateTime,
    #[cfg(feature = "chrono")] rupa_core::__deps::chrono::DateTime<rupa_core::__deps::chrono::Utc>,
}

impl<const N: usize> IndexableWith<BtreeGist> for VarChar<N> {}

impl<const N: usize> IndexableWith<BtreeGist> for Option<VarChar<N>> {}
