//! The error of a DSL function call: its lowering or its evaluation.

use std::error::Error as StdError;
use std::sync::Arc;

use crate::dialect::DialectId;
use crate::value::{SqlType, Value};

use super::{DecodeError, Shared};

/// Errors raised by a DSL function's lowering or evaluation.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum DslError {
    /// The function has no lowering for the dialect.
    #[error("`{function}` is not supported on dialect {dialect:?}")]
    Unsupported {
        /// The function's name.
        function: &'static str,
        /// The dialect it was rendered for.
        dialect: DialectId,
    },
    /// The function was called with the wrong number of arguments.
    #[error("`{function}` takes {expected} arguments, got {got}")]
    Arity {
        /// The function's name.
        function: &'static str,
        /// The number of arguments it takes.
        expected: usize,
        /// The number it was given.
        got: usize,
    },
    /// A constant argument's node is not a constant
    /// ([`ExprNode::Const`](crate::ir::ExprNode::Const)): the call was built
    /// by hand with something else in its place.
    #[error("`{function}` takes a constant argument where the call has an expression")]
    NotConstant {
        /// The function's name.
        function: &'static str,
    },
    /// A constant argument holds a value of another type than the
    /// function's parameter.
    #[error("`{function}` was given a constant of the wrong type")]
    Constant {
        /// The function's name.
        function: &'static str,
        /// Why the value isn't the parameter's type.
        #[source]
        source: DecodeError,
    },
    /// An argument has another type than the function takes. The message
    /// names the types, never the value.
    #[error("`{function}` expects {expected:?} as argument {}, got {got:?}", .index + 1)]
    Argument {
        /// The function's name.
        function: &'static str,
        /// The argument's position, counted from 0.
        index: usize,
        /// The type the function takes.
        expected: SqlType,
        /// The type it was given.
        got: SqlType,
    },
    /// The function's evaluation failed.
    #[error("`{function}` failed")]
    Eval {
        /// The function's name.
        function: &'static str,
        /// What went wrong, shared so that the error stays `Clone`; `source()` is
        /// the error itself, so callers downcast to it.
        #[source]
        source: Shared<dyn StdError + Send + Sync>,
    },
}

impl DslError {
    /// `function` has no lowering for `dialect`.
    pub fn unsupported(function: &'static str, dialect: DialectId) -> Self {
        DslError::Unsupported { function, dialect }
    }

    /// `function` takes `expected` arguments and was given `got`. Not public
    /// API.
    #[doc(hidden)]
    pub fn arity(function: &'static str, expected: usize, got: usize) -> Self {
        DslError::Arity {
            function,
            expected,
            got,
        }
    }

    /// Argument `index` (from 0) of `function` is a `value` of another type
    /// than `expected`.
    pub fn argument(
        function: &'static str,
        index: usize,
        expected: SqlType,
        value: &Value,
    ) -> Self {
        DslError::Argument {
            function,
            index,
            expected,
            got: value.sql_type(),
        }
    }

    /// `function`'s evaluation failed with `source`.
    pub fn eval(
        function: &'static str,
        source: impl Into<Box<dyn StdError + Send + Sync>>,
    ) -> Self {
        DslError::Eval {
            function,
            source: Shared::from(Arc::from(source.into())),
        }
    }
}
