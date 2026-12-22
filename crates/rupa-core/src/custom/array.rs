//! Array columns: a `Vec<T>` of an [`ArrayElement`], stored as PostgreSQL's
//! `T[]`.

use std::marker::PhantomData;

use bytes::Bytes;

use super::CustomType;
use crate::column::JsonColumn;
use crate::error::{DecodeError, DecodeReason};
use crate::expr::collection::{ARRAY_CONTAINS_ALL, ARRAY_OVERLAPS, ArrayColumn, Collection};
use crate::ir::DslFnDef;
use crate::value::{Comparable, Json, ScalarColumn, SqlType, Value};

/// A type that can be an element of an array column: every scalar column
/// type, an `Option` of one for an array whose elements may be `NULL`, and
/// what `#[derive(EnumValue)]` and `#[derive(Composite)]` make.
///
/// A `Vec<T>` of one is the column `T[]`, which only PostgreSQL has: plans
/// refuse it on the other engines, where `#[column(json)]` stores the
/// `Vec` as a JSON document instead. `Vec<u8>` stays bytes, and a
/// `Vec<Vec<u8>>` is an array of them; no other array holds arrays.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be an element of an array column",
    label = "not an array element",
    note = "an array column is a `Vec` of a scalar column type, an `Option` of one, an `EnumValue` or a `Composite`; arrays of arrays are not supported",
    note = "to store the `Vec` as a JSON document, mark the field `#[column(json)]`"
)]
pub trait ArrayElement: ScalarColumn {}

macro_rules! elements {
    ($($(#[$m:meta])* $t:ty),* $(,)?) => {$(
        $(#[$m])*
        impl ArrayElement for $t {}
    )*};
}

elements! {
    bool,
    i16,
    i32,
    i64,
    f32,
    f64,
    String,
    Vec<u8>,
    Bytes,
    #[cfg(feature = "uuid")] uuid::Uuid,
    #[cfg(feature = "chrono")] chrono::NaiveDate,
    #[cfg(feature = "chrono")] chrono::NaiveTime,
    #[cfg(feature = "chrono")] chrono::NaiveDateTime,
    #[cfg(feature = "chrono")] chrono::DateTime<chrono::Utc>,
}

impl<const N: usize> ArrayElement for crate::varchar::VarChar<N> {}

impl<const N: usize> ArrayElement for crate::binary::VarBinary<N> {}

impl<const N: usize> ArrayElement for [u8; N] {}

#[cfg(feature = "decimal")]
impl<const P: u8, const S: u8> ArrayElement for crate::decimal::Decimal<P, S> where
    crate::decimal::Digits<P, S>: crate::decimal::Supported
{
}

impl<T: JsonColumn> ArrayElement for Json<T> {}

impl<T: ArrayElement> ArrayElement for Option<T> {}

/// The array type of elements of `T`, as one constant per `T`.
struct ArrayOf<T>(PhantomData<fn() -> T>);

impl<T: ScalarColumn> ArrayOf<T> {
    const TYPE: &'static CustomType = &CustomType::array(T::SQL_TYPE, T::COLUMN_TYPE);
}

/// A value of an array column: one [`Value`] per element, `NULL` included.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrayValue {
    ty: &'static CustomType,
    elements: Vec<Value>,
}

impl ArrayValue {
    /// The array of `ty` holding `elements`.
    ///
    /// # Panics
    ///
    /// If `ty` is no array type.
    pub fn new(ty: &'static CustomType, elements: Vec<Value>) -> Self {
        assert!(ty.is_array(), "an array value is of an array type");

        Self { ty, elements }
    }

    /// The array type.
    pub fn ty(&self) -> &'static CustomType {
        self.ty
    }

    /// The elements, in order.
    pub fn elements(&self) -> &[Value] {
        &self.elements
    }

    /// The elements, by value.
    pub fn into_elements(self) -> Vec<Value> {
        self.elements
    }
}

/// `T[]`, PostgreSQL's only. An element that is `NULL` reads into a
/// `Vec<Option<T>>`; into a `Vec<T>`, it is
/// [`DecodeReason::NullElement`].
impl<T: ArrayElement> ScalarColumn for Vec<T> {
    type Base = Self;
    const SQL_TYPE: SqlType = SqlType::Custom(ArrayOf::<T>::TYPE);

    fn to_value(&self) -> Value {
        Value::Array(ArrayValue::new(
            ArrayOf::<T>::TYPE,
            self.iter().map(ScalarColumn::to_value).collect(),
        ))
    }

    fn from_value(value: Value) -> Result<Self, DecodeError> {
        let Value::Array(array) = value else {
            return Err(DecodeError::type_mismatch(Self::SQL_TYPE, &value));
        };

        array
            .into_elements()
            .into_iter()
            .enumerate()
            .map(|(index, element)| match element {
                Value::Null(_) if !T::NULLABLE => {
                    Err(DecodeError::from(DecodeReason::NullElement { index }))
                }
                element => T::from_value(element),
            })
            .collect()
    }

    fn into_value(self) -> Value {
        Value::Array(ArrayValue::new(
            ArrayOf::<T>::TYPE,
            self.into_iter().map(ScalarColumn::into_value).collect(),
        ))
    }
}

/// Arrays compare element by element, as PostgreSQL compares them.
impl<T: ArrayElement> Comparable for Vec<T> where T::Base: Comparable {}

impl<T: ArrayElement> Collection for Vec<T> {
    const CONTAINS_ALL: &'static DslFnDef = &ARRAY_CONTAINS_ALL;
    const OVERLAPS: &'static DslFnDef = &ARRAY_OVERLAPS;

    fn empty() -> Self {
        Vec::new()
    }
}

impl<T: ArrayElement> ArrayColumn for Vec<T> {
    type Element = T::Base;
}
