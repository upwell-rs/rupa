//! Helpers the integration tests share.

use rupa::FromRow;
use rupa::core::{ResultError, Row, SqlType, Value};

/// The one integer column of a row.
#[derive(Debug, PartialEq)]
pub struct Count(pub i64);

impl FromRow for Count {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        match row.get(0, SqlType::I64)? {
            Value::I64(n) => Ok(Count(n)),
            _ => Err(ResultError::ShapeMismatch),
        }
    }
}
