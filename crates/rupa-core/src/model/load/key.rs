//! A link key as a hash map key: equal when the database finds the values
//! equal, whatever integer width each side decoded as.

use std::hash::{Hash, Hasher};
use std::mem;

use crate::ir::{ColumnRef, ExprNode};
use crate::value::Value;

/// The values of one link key, owned.
#[derive(Debug, Default)]
pub(crate) struct Key(pub(crate) Vec<Value>);

impl Key {
    /// Whether any value is `NULL`, which matches no row.
    pub(super) fn has_null(values: &[Value]) -> bool {
        values.iter().any(Value::is_null)
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| same_key(a, b))
    }
}

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for value in &self.0 {
            hash_value(value, state);
        }
    }
}

/// Whether `columns` of a statement's first table hold one of `keys`, whose
/// values it binds: an `IN`, of row values for several columns.
pub(crate) fn one_of(columns: &[&'static str], keys: impl Iterator<Item = Key>) -> ExprNode {
    let column = |name: &&'static str| ExprNode::Column(ColumnRef::new(name));
    let values = |Key(values): Key| values.into_iter().map(ExprNode::Value);

    match columns {
        [single] => ExprNode::In {
            expr: Box::new(column(single)),
            list: keys.flat_map(values).collect(),
            negated: false,
        },
        _ => ExprNode::RowIn {
            left: columns.iter().map(column).collect(),
            rows: keys.map(|key| values(key).collect()).collect(),
        },
    }
}

/// An integer of any width, widened.
fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::I16(n) => Some(i64::from(*n)),
        Value::I32(n) => Some(i64::from(*n)),
        Value::I64(n) => Some(*n),
        _ => None,
    }
}

/// Whether `a` and `b` are the same key value.
pub(crate) fn same_key(a: &Value, b: &Value) -> bool {
    match (integer(a), integer(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

/// Hashes `value` consistently with [`same_key`].
fn hash_value<H: Hasher>(value: &Value, state: &mut H) {
    if let Some(n) = integer(value) {
        0u8.hash(state);
        n.hash(state);

        return;
    }

    mem::discriminant(value).hash(state);

    match value {
        Value::Bool(b) => b.hash(state),
        Value::F32(f) => f.to_bits().hash(state),
        Value::F64(f) => f.to_bits().hash(state),
        Value::Text(text) => text.hash(state),
        Value::Bytes(bytes) => bytes.hash(state),
        #[cfg(feature = "uuid")]
        Value::Uuid(uuid) => uuid.hash(state),
        #[cfg(feature = "chrono")]
        Value::Date(date) => date.hash(state),
        #[cfg(feature = "chrono")]
        Value::Time(time) => time.hash(state),
        #[cfg(feature = "chrono")]
        Value::Timestamp(at) => at.hash(state),
        #[cfg(feature = "chrono")]
        Value::TimestampTz(at) => at.hash(state),
        #[cfg(feature = "decimal")]
        Value::Decimal(decimal) => decimal.normalize().hash(state),
        Value::Enum(label) => label.hash(state),
        Value::Composite(composite) => {
            for field in composite.fields() {
                hash_value(field, state);
            }
        }
        Value::Set(set) => set.bits().hash(state),
        Value::Array(array) => {
            for element in array.elements() {
                hash_value(element, state);
            }
        }
        Value::Null(_) | Value::I16(_) | Value::I32(_) | Value::I64(_) | Value::Json(_) => {}
    }
}
