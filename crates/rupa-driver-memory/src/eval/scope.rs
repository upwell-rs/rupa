//! [`Scope`], what an expression is evaluated against.

use rupa_core::ir::{Aggregate, ColumnRef, Statement};
use rupa_core::{ConflictError, Value};

use crate::MemoryError;

/// Resolves column references against the row being evaluated.
pub(crate) trait Scope {
    fn column(&self, col: ColumnRef) -> Result<Value, MemoryError>;

    /// The value an upsert proposed for `column`; only an upsert's update
    /// has one.
    fn excluded(&self, column: &'static str) -> Result<Value, MemoryError> {
        Err(ConflictError::ExcludedOutsideUpsert { column }.into())
    }

    /// The value of `aggregate`; only a select's row or group has one
    /// ([`UnitScope`](crate::group::UnitScope)), and the source check
    /// refuses an aggregate anywhere else.
    fn aggregate(&self, aggregate: &Aggregate) -> Result<Value, MemoryError> {
        Err(MemoryError::Unsupported(format!(
            "`{}` outside a select's projection, HAVING or ordering",
            aggregate.function.name()
        )))
    }

    /// The rows `query`, a subquery's statement, yields against the store;
    /// only the scope of a statement's rows has a store.
    fn subquery(&self, query: &Statement) -> Result<Vec<Vec<Value>>, MemoryError> {
        let _ = query;

        Err(MemoryError::Unsupported(
            "a subquery outside a statement's rows (a limit, an offset or inserted values)".into(),
        ))
    }
}
