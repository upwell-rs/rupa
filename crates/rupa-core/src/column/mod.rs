//! Column kinds, codecs and typed column handles.
//!
//! A column's kind (scalar or JSON) is part of its handle's type:
//! `Column<User, Prefs, JsonKind>`. JSON-only operations bound on `K: IsJson`, so
//! using them on a scalar column fails to compile.
//!
//! Hand-written entities construct handles with [`Column::scalar`] /
//! [`Column::json`] / [`Column::nullable_json`], which check that the field type
//! can be stored that way. `#[derive(Entity)]` emits one handle constant per
//! field (`User::EMAIL`). The field's type says its kind
//! ([`ScalarColumn::KIND`]): JSON for [`Json<T>`](crate::Json) and an
//! `Option` of it, scalar for every other column type. A field marked
//! `#[column(json)]` is a JSON column of any type serde can round-trip.

use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::DecodeError;
use crate::ir::TableRef;
use crate::schema::ColumnType;
use crate::value::{Json, ScalarColumn, SqlType, Value, ValueRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// How a column is stored.
pub enum StorageKind {
    /// A plain SQL value (`ScalarColumn`).
    Scalar,
    /// A JSON document (any `Serialize + DeserializeOwned` type).
    Json,
}

/// How the database supplies a column's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Generated {
    /// An integer identity (auto-increment) key: `#[id(generated)]`.
    Identity,
    /// A database default, trigger or computed value: `#[column(generated)]`.
    Database,
}

/// The column a foreign key points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reference {
    /// The referenced table.
    pub table: TableRef,
    /// The referenced columns: the target entity's id columns.
    pub columns: &'static [&'static str],
}

/// Static description of one entity column: everything a schema needs to
/// know about it, available as a constant (`Relation::COLUMNS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnMeta {
    /// The Rust field name.
    pub field: &'static str,
    /// The column name in the database.
    pub name: &'static str,
    /// Scalar or JSON.
    pub kind: StorageKind,
    /// The SQL type values are bound and decoded as.
    pub sql_type: SqlType,
    /// The column type a schema declares: [`sql_type`](Self::sql_type) with
    /// its length where the field type has one (`VarChar<N>`).
    pub column_type: ColumnType,
    /// Whether the column admits `NULL` (an `Option` field).
    pub nullable: bool,
    /// Part of the primary key (`#[id]`).
    pub primary_key: bool,
    /// The database supplies this column's value. Skipped by entity-level
    /// inserts and updates.
    pub generated: Option<Generated>,
    /// The foreign key this column holds (`#[column(references = Entity)]`).
    pub references: Option<Reference>,
}

impl ColumnMeta {
    /// A plain column: not a key, not generated, referencing nothing.
    pub const fn new(
        field: &'static str,
        name: &'static str,
        kind: StorageKind,
        sql_type: SqlType,
        nullable: bool,
    ) -> Self {
        Self {
            field,
            name,
            kind,
            sql_type,
            column_type: ColumnType::from_sql(sql_type),
            nullable,
            primary_key: false,
            generated: None,
            references: None,
        }
    }

    /// Sets the declared column type.
    pub const fn column_type(mut self, column_type: ColumnType) -> Self {
        self.column_type = column_type;

        self
    }

    /// Marks the column as part of the primary key.
    pub const fn primary_key(mut self) -> Self {
        self.primary_key = true;

        self
    }

    /// Marks the column as supplied by the database.
    pub const fn generated(mut self, generated: Generated) -> Self {
        self.generated = Some(generated);

        self
    }

    /// Marks the column as a foreign key to `reference`.
    pub const fn references(mut self, reference: Reference) -> Self {
        self.references = Some(reference);

        self
    }
}

#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be stored in a JSON column",
    note = "a JSON column's type must implement `Serialize + DeserializeOwned`"
)]
/// Types that can be stored as a JSON column: anything serde can
/// round-trip.
pub trait JsonColumn: Serialize + DeserializeOwned + 'static {}
impl<T: Serialize + DeserializeOwned + 'static> JsonColumn for T {}

/// Type-level kind of scalar columns.
#[derive(Debug, Clone, Copy)]
pub struct Scalar;

/// Type-level kind of JSON columns.
#[derive(Debug, Clone, Copy)]
pub struct JsonKind;

/// Selects a type-level kind from a constant, so `#[derive(Entity)]` can name
/// the kind of a field's type ([`ScalarColumn::KIND`]):
/// `<Stored<false> as Kinded>::Kind` is [`Scalar`],
/// `<Stored<true> as Kinded>::Kind` is [`JsonKind`].
#[derive(Debug, Clone, Copy)]
pub struct Stored<const JSON: bool>;

/// Maps [`Stored`] to its type-level kind.
pub trait Kinded {
    /// [`Scalar`] or [`JsonKind`].
    type Kind: KindMarker;
}

impl Kinded for Stored<false> {
    type Kind = Scalar;
}

impl Kinded for Stored<true> {
    type Kind = JsonKind;
}

/// Maps a type-level kind ([`Scalar`], [`JsonKind`]) to its [`StorageKind`].
pub trait KindMarker: 'static {
    /// The runtime kind.
    const KIND: StorageKind;
}

impl KindMarker for Scalar {
    const KIND: StorageKind = StorageKind::Scalar;
}

impl KindMarker for JsonKind {
    const KIND: StorageKind = StorageKind::Json;
}

#[diagnostic::on_unimplemented(
    message = "JSON path access requires a JSON column, but this column's kind is `{Self}`",
    label = "not a JSON column"
)]
/// Implemented by kinds that support JSON operations (path access,
/// containment).
pub trait IsJson {}
impl IsJson for JsonKind {}

/// Implemented by the column kinds that hold a `T` as the SQL value `T`
/// itself, so an expression of type `T` can be written to such a column and
/// read from it: [`Scalar`] for every scalar type, [`JsonKind`] for
/// [`Json<T>`](Json) and an `Option` of it.
#[diagnostic::on_unimplemented(
    message = "a `{T}` column of kind `{Self}` has no expressions of its own type",
    label = "not a column of an expression type",
    note = "a JSON column takes and gives expressions when its field's type is `Json<{T}>`"
)]
pub trait Holds<T> {}

impl<T: ScalarColumn> Holds<T> for Scalar {}

impl<T: JsonColumn> Holds<Json<T>> for JsonKind {}

impl<T: JsonColumn> Holds<Option<Json<T>>> for JsonKind {}

/// Converts a field's Rust value to and from a [`Value`].
pub trait Codec<T> {
    /// The column kind this codec stores.
    type Kind: KindMarker;
    /// The SQL type values are bound and decoded as.
    const SQL_TYPE: SqlType;
    /// Whether `NULL` is a valid value.
    const NULLABLE: bool;
    /// The column type a schema declares for the field.
    const COLUMN_TYPE: ColumnType = ColumnType::from_sql(Self::SQL_TYPE);
    /// Encodes a field value.
    fn encode(v: &T) -> Value;
    /// Encodes a field value borrowed from it where the encoding allows:
    /// text and bytes are lent as they are, so a write built once binds
    /// them without copying. The default lends [`encode`](Self::encode)'s
    /// owned value.
    fn encode_ref(v: &T) -> ValueRef<'_> {
        ValueRef::Owned(Self::encode(v))
    }
    /// Decodes a field value.
    fn decode(v: Value) -> Result<T, DecodeError>;
}

/// Codec for [`ScalarColumn`] types.
pub struct ScalarCodec<T>(PhantomData<fn() -> T>);
/// Codec for JSON columns: the value is (de)serialized with serde.
pub struct JsonCodec<T>(PhantomData<fn() -> T>);
/// JSON codec for `Option<T>`: `None` is SQL `NULL`, not JSON `null`.
pub struct NullableJsonCodec<T>(PhantomData<fn() -> T>);

macro_rules! zst_new {
    ($($t:ident),*) => {$(
        impl<T> $t<T> {
            /// The codec (a zero-sized value).
            pub const fn new() -> Self {
                Self(PhantomData)
            }
        }
        impl<T> Default for $t<T> {
            fn default() -> Self {
                Self::new()
            }
        }
    )*};
}
zst_new!(ScalarCodec, JsonCodec, NullableJsonCodec);

impl<T: ScalarColumn> Codec<T> for ScalarCodec<T> {
    type Kind = Scalar;
    const SQL_TYPE: SqlType = T::SQL_TYPE;
    const NULLABLE: bool = T::NULLABLE;
    const COLUMN_TYPE: ColumnType = T::COLUMN_TYPE;
    fn encode(v: &T) -> Value {
        v.to_value()
    }
    fn encode_ref(v: &T) -> ValueRef<'_> {
        v.to_value_ref()
    }
    fn decode(v: Value) -> Result<T, DecodeError> {
        T::from_value(v)
    }
}

impl<T: JsonColumn> Codec<T> for JsonCodec<T> {
    type Kind = JsonKind;
    const SQL_TYPE: SqlType = SqlType::Json;
    const NULLABLE: bool = false;
    fn encode(v: &T) -> Value {
        // Serialization into `serde_json::Value` fails only for maps with
        // non-string keys or a failing custom `Serialize` impl: a programming error.
        Value::Json(serde_json::to_value(v).expect("JSON column value failed to serialize"))
    }
    fn decode(v: Value) -> Result<T, DecodeError> {
        match v {
            Value::Json(j) => serde_json::from_value(j).map_err(DecodeError::from),
            other => Err(DecodeError::type_mismatch(SqlType::Json, &other)),
        }
    }
}

impl<T: JsonColumn> Codec<Option<T>> for NullableJsonCodec<T> {
    type Kind = JsonKind;
    const SQL_TYPE: SqlType = SqlType::Json;
    const NULLABLE: bool = true;
    fn encode(v: &Option<T>) -> Value {
        match v {
            Some(v) => JsonCodec::<T>::encode(v),
            None => Value::Null(SqlType::Json),
        }
    }
    fn decode(v: Value) -> Result<Option<T>, DecodeError> {
        match v {
            Value::Null(_) => Ok(None),
            v => JsonCodec::<T>::decode(v).map(Some),
        }
    }
}

/// Builds the [`ColumnMeta`] for a field stored through codec `C`.
pub const fn column_meta<T, C: Codec<T>>(field: &'static str, name: &'static str) -> ColumnMeta {
    ColumnMeta::new(
        field,
        name,
        <C::Kind as KindMarker>::KIND,
        C::SQL_TYPE,
        C::NULLABLE,
    )
    .column_type(C::COLUMN_TYPE)
}

/// How values of `T` are stored, as a constant: a codec, with its kind.
pub struct Encoding<T> {
    kind: StorageKind,
    sql_type: SqlType,
    column_type: ColumnType,
    nullable: bool,
    encode: fn(&T) -> Value,
    encode_ref: fn(&T) -> ValueRef<'_>,
    decode: fn(Value) -> Result<T, DecodeError>,
}

impl<T> Clone for Encoding<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Encoding<T> {}

impl<T> Encoding<T> {
    /// The encoding of codec `C`.
    pub const fn of<C: Codec<T>>() -> Self {
        Self {
            kind: <C::Kind as KindMarker>::KIND,
            sql_type: C::SQL_TYPE,
            column_type: C::COLUMN_TYPE,
            nullable: C::NULLABLE,
            encode: C::encode,
            encode_ref: C::encode_ref,
            decode: C::decode,
        }
    }

    /// Whether values are stored as JSON documents.
    pub const fn is_json(&self) -> bool {
        matches!(self.kind, StorageKind::Json)
    }
}

mod dynamic;
mod handle;
mod set;

#[doc(hidden)]
pub mod __private;

pub use dynamic::Dynamic;
pub use handle::{Column, ReadAs};
pub use set::SetValue;
