//! [`Composite`]: a Rust struct stored as a PostgreSQL composite column.

use std::fmt;

use super::{CustomType, TypeName};
use crate::error::{DecodeError, DecodeReason};
use crate::value::{ScalarColumn, SqlType, Value};

/// A Rust struct stored as a value of a PostgreSQL composite type, field by
/// field. Only PostgreSQL has composite types: plans refuse such a column on
/// the other engines.
///
/// `#[derive(Composite)]` implements it together with
/// [`ScalarColumn`], [`Comparable`](crate::Comparable) and `FromRow`. Every
/// field is an `Option`, since PostgreSQL cannot make a field of a composite
/// `NOT NULL`. By hand:
///
/// ```
/// use rupa_core::custom::{Composite, CompositeField, CompositeValue, CustomType, TypeName};
/// use rupa_core::{Comparable, DecodeError, ScalarColumn, SqlType, Value};
///
/// #[derive(Debug, PartialEq)]
/// struct Point {
///     x: Option<i32>,
///     y: Option<i32>,
/// }
///
/// impl Composite for Point {
///     const NAME: &'static str = "Point";
///     const TYPE: &'static CustomType = &CustomType::composite(
///         TypeName::new(None, "point2", r#""point2""#),
///         &[
///             CompositeField::new("x", <Option<i32>>::SQL_TYPE, <Option<i32>>::COLUMN_TYPE),
///             CompositeField::new("y", <Option<i32>>::SQL_TYPE, <Option<i32>>::COLUMN_TYPE),
///         ],
///     );
///
///     fn to_composite(&self) -> CompositeValue {
///         CompositeValue::new(Self::TYPE, vec![self.x.to_value(), self.y.to_value()])
///     }
///
///     fn from_composite(value: CompositeValue) -> Result<Self, DecodeError> {
///         let mut fields = value.into_fields();
///
///         Ok(Self {
///             x: fields.next_field()?,
///             y: fields.next_field()?,
///         })
///     }
/// }
///
/// impl Comparable for Point {}
///
/// impl ScalarColumn for Point {
///     type Base = Self;
///     const SQL_TYPE: SqlType = SqlType::Custom(Self::TYPE);
///
///     fn to_value(&self) -> Value {
///         Value::Composite(self.to_composite())
///     }
///
///     fn from_value(value: Value) -> Result<Self, DecodeError> {
///         Self::decode(value)
///     }
/// }
///
/// let point = Point { x: Some(1), y: None };
///
/// assert_eq!(Point::from_value(point.to_value()).expect("a point"), point);
/// ```
///
/// # Comparisons
///
/// A composite is compared as a whole, with `eq`, `ne`, `in_`, `not_in`
/// and as an id. Two `NULL` fields are equal there, as PostgreSQL compares
/// composite values. It is not [`Ordered`](crate::Ordered): only PostgreSQL
/// orders composites, field by field with `NULL` after every value, and a
/// range filter over one would rarely mean what it says.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a composite column",
    note = "derive it on a struct whose fields are all `Option`s: `#[derive(Composite)]`"
)]
pub trait Composite: Sized + 'static {
    /// The Rust struct's name, which errors give.
    const NAME: &'static str;
    /// The type of a column that stores it: a
    /// [`CustomKind::Composite`](super::CustomKind::Composite).
    const TYPE: &'static CustomType;

    /// The value's fields, in the type's order.
    fn to_composite(&self) -> CompositeValue;

    /// The struct of `value`'s fields, which are in the type's order.
    fn from_composite(value: CompositeValue) -> Result<Self, DecodeError>;

    /// Decodes a column value: what
    /// [`ScalarColumn::from_value`] of a composite does. A composite of
    /// another type is refused.
    fn decode(value: Value) -> Result<Self, DecodeError> {
        match value {
            Value::Composite(composite) if composite.ty().is(Self::TYPE) => {
                Self::from_composite(composite)
            }
            other => Err(DecodeError::type_mismatch(
                SqlType::Custom(Self::TYPE),
                &other,
            )),
        }
    }
}

/// A value of a composite type: one [`Value`] per field, in the type's
/// order.
#[derive(Debug, Clone)]
pub struct CompositeValue {
    ty: &'static CustomType,
    fields: Box<[Value]>,
}

impl CompositeValue {
    /// The value of `ty` with `fields`, in the type's order.
    ///
    /// # Panics
    ///
    /// If `ty` has another number of fields, or is no composite.
    pub fn new(ty: &'static CustomType, fields: Vec<Value>) -> Self {
        assert!(
            ty.is_composite() && ty.fields().len() == fields.len(),
            "a composite value has one value per field of its composite type"
        );

        Self {
            ty,
            fields: fields.into_boxed_slice(),
        }
    }

    /// The composite type.
    pub fn ty(&self) -> &'static CustomType {
        self.ty
    }

    /// The fields' values, in the type's order.
    pub fn fields(&self) -> &[Value] {
        &self.fields
    }

    /// The fields' values, to be decoded one after another.
    pub fn into_fields(self) -> CompositeFields {
        CompositeFields {
            ty: self.ty,
            fields: self.fields.into_vec().into_iter(),
        }
    }
}

/// Values of one type are equal when their fields are. Two `NULL`s are
/// equal, as PostgreSQL compares composite values.
impl PartialEq for CompositeValue {
    fn eq(&self, other: &Self) -> bool {
        self.ty.is(other.ty) && self.fields == other.fields
    }
}

/// The fields of a [`CompositeValue`], decoded in their order.
#[derive(Debug)]
pub struct CompositeFields {
    ty: &'static CustomType,
    fields: std::vec::IntoIter<Value>,
}

impl CompositeFields {
    /// Decodes the next field as `T`.
    pub fn next_field<T: ScalarColumn>(&mut self) -> Result<T, DecodeError> {
        match self.fields.next() {
            Some(value) => T::from_value(value),
            None => Err(DecodeError::from(DecodeReason::MissingField {
                ty: self.ty.composite_name(),
            })),
        }
    }
}

/// The fields a database has for a composite type are not those its Rust
/// type declares, in number or in order, so a value would land in the wrong
/// field.
#[non_exhaustive]
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the composite type {} has the fields ({}) in the database, but its Rust type declares ({})",
    ty.quoted(),
    Names(database),
    Names(declared)
)]
pub struct FieldMismatch {
    /// The PostgreSQL type.
    pub ty: TypeName,
    /// The type's fields in the database, in their order.
    pub database: Vec<String>,
    /// The fields the Rust type declares, in their order.
    pub declared: Vec<&'static str>,
}

impl FieldMismatch {
    /// Checks that `database`, the fields of the composite `ty` in the
    /// database, are those `ty` declares, in their order.
    pub fn check<'a, I>(ty: &'static CustomType, database: I) -> Result<(), Self>
    where
        I: IntoIterator<Item = &'a str>,
        I::IntoIter: Clone,
    {
        let database = database.into_iter();
        let declared = ty.fields().iter().map(|field| field.name);

        if database.clone().eq(declared.clone()) {
            return Ok(());
        }

        Err(Self {
            ty: ty.composite_name(),
            database: database.map(str::to_owned).collect(),
            declared: declared.collect(),
        })
    }
}

/// Field names, separated by commas.
struct Names<'a, T>(&'a [T]);

impl<T: fmt::Display> fmt::Display for Names<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, name) in self.0.iter().enumerate() {
            if n > 0 {
                f.write_str(", ")?;
            }

            fmt::Display::fmt(name, f)?;
        }

        Ok(())
    }
}
