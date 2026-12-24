//! [`EnumValue`]: a Rust enum stored as an enum column.

use super::name::str_eq;
use super::ty::same_labels;
use super::{CustomType, EnumLabel};
use crate::error::DecodeError;
use crate::value::{SqlType, Value};

/// A Rust enum without data, stored as one of a fixed list of labels: the
/// enum type it names on PostgreSQL (text when it names none), `ENUM(..)` on
/// MySQL and `VARCHAR(256)` on SQLite.
///
/// `#[derive(EnumValue)]` implements it together with
/// [`ScalarColumn`](crate::ScalarColumn) and
/// [`Comparable`](crate::Comparable), which make it a column type, and
/// `FromRow`, which makes it a selected column. By hand, the first three:
///
/// ```
/// use rupa_core::custom::{CustomType, EnumLabel, EnumValue};
/// use rupa_core::{Comparable, DecodeError, ScalarColumn, SqlType, Value};
///
/// #[derive(Debug, PartialEq)]
/// enum Light {
///     Red,
///     Green,
/// }
///
/// impl EnumValue for Light {
///     const NAME: &'static str = "Light";
///     const TYPE: &'static CustomType = &CustomType::enumeration(&["red", "green"]);
///
///     fn enum_label(&self) -> EnumLabel {
///         match self {
///             Self::Red => const { EnumLabel::new(Self::TYPE, 0) },
///             Self::Green => const { EnumLabel::new(Self::TYPE, 1) },
///         }
///     }
///
///     fn from_enum_label(label: EnumLabel) -> Option<Self> {
///         match label.position() {
///             0 => Some(Self::Red),
///             1 => Some(Self::Green),
///             _ => None,
///         }
///     }
/// }
///
/// impl Comparable for Light {}
///
/// impl ScalarColumn for Light {
///     type Base = Self;
///     const SQL_TYPE: SqlType = SqlType::Custom(Self::TYPE);
///
///     fn to_value(&self) -> Value {
///         Value::Enum(self.enum_label())
///     }
///
///     fn from_value(value: Value) -> Result<Self, DecodeError> {
///         Self::decode(value)
///     }
/// }
///
/// assert_eq!(Light::Green.label(), "green");
/// assert_eq!(Light::from_label("red"), Some(Light::Red));
/// assert_eq!(Light::from_value(Light::Green.to_value()).expect("a label"), Light::Green);
/// ```
///
/// # Order
///
/// An enum is ordered by its engine: by declaration on PostgreSQL and MySQL,
/// and by the label's text on SQLite and for an unnamed enum on PostgreSQL.
/// So a cursor refuses one as a sort key, and `min` and `max` do not take
/// one.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an enum column",
    note = "derive it on an enum without data: `#[derive(EnumValue)]`"
)]
pub trait EnumValue: Sized + 'static {
    /// The Rust enum's name, which errors give.
    const NAME: &'static str;
    /// The type of a column that stores it.
    const TYPE: &'static CustomType;

    /// The label of this value.
    fn enum_label(&self) -> EnumLabel;

    /// The value of `label`, a label of [`TYPE`](Self::TYPE).
    fn from_enum_label(label: EnumLabel) -> Option<Self>;

    /// The text the database stores for this value.
    fn label(&self) -> &'static str {
        self.enum_label().as_str()
    }

    /// The value stored as `label`, matched exactly.
    fn from_label(label: &str) -> Option<Self> {
        EnumLabel::find(Self::TYPE, label).and_then(Self::from_enum_label)
    }

    /// Decodes a column value: what
    /// [`ScalarColumn::from_value`](crate::ScalarColumn::from_value) of an
    /// enum does. Text, and a label of another enum over the same column, is
    /// taken as a label. One the enum lacks is refused with [`UnknownLabel`].
    fn decode(value: Value) -> Result<Self, DecodeError> {
        let unknown = |label: String| DecodeError::from(UnknownLabel::new(label, Self::NAME));

        match value {
            Value::Enum(label) if label.ty().is(Self::TYPE) => {
                Self::from_enum_label(label).ok_or_else(|| unknown(label.as_str().to_owned()))
            }
            Value::Enum(label) => {
                Self::from_label(label.as_str()).ok_or_else(|| unknown(label.as_str().to_owned()))
            }
            Value::Text(text) => Self::from_label(&text).ok_or_else(|| unknown(text)),
            other => Err(DecodeError::type_mismatch(
                SqlType::Custom(Self::TYPE),
                &other,
            )),
        }
    }
}

/// Whether the labels of `E` are `labels`, in any order: the check
/// `rupa-build` generates for an application's enum that stands for an
/// enum column. Not public API.
#[doc(hidden)]
pub const fn has_labels<E: EnumValue>(labels: &[&str]) -> bool {
    let own = E::TYPE.labels();
    let mut i = 0;

    if own.len() != labels.len() {
        return false;
    }

    while i < labels.len() {
        if !contains(own, labels[i]) {
            return false;
        }

        i += 1;
    }

    true
}

/// Whether the labels of `E` are `labels`, in this order: the check
/// `rupa-build` generates for an application's enum that a set column
/// uses. Not public API.
#[doc(hidden)]
pub const fn has_labels_in_order<E: EnumValue>(labels: &[&str]) -> bool {
    same_labels(E::TYPE.labels(), labels)
}

/// Whether `labels` holds `label`, usable in constants.
const fn contains(labels: &[&str], label: &str) -> bool {
    let mut i = 0;

    while i < labels.len() {
        if str_eq(labels[i], label) {
            return true;
        }

        i += 1;
    }

    false
}

/// The database held a label the Rust enum does not have, such as one a
/// later version of the application added.
#[non_exhaustive]
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{label}` is not a label of `{name}`")]
pub struct UnknownLabel {
    /// The label, as read.
    pub label: String,
    /// The Rust enum's name.
    pub name: &'static str,
}

impl UnknownLabel {
    /// `label` is no label of the enum `name`.
    pub fn new(label: String, name: &'static str) -> Self {
        Self { label, name }
    }
}
