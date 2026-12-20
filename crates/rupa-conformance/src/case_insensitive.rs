//! The `ci_eq` DSL function, defined with `#[rupa::dsl::function]` like a
//! user's own and used by the DSL cases.

use rupa::Dialect;
use rupa::core::{DialectId, DslError, Value};
use rupa::prelude::Expr;

#[cfg(test)]
mod tests;

/// `upper(a) = upper(b)`: lowered for every SQL dialect (standard SQL),
/// evaluated by the memory backend through `eval`.
#[rupa::dsl::function(eval = eval_ci_eq)]
pub fn ci_eq(
    dialect: &dyn Dialect,
    a: Expr<String>,
    b: Expr<String>,
) -> Result<Expr<bool>, DslError> {
    match dialect.id() {
        DialectId::Postgres | DialectId::MySql | DialectId::Sqlite => {
            let (a, b) = (
                Expr::<String>::call("upper", [a]),
                Expr::<String>::call("upper", [b]),
            );
            Ok(Expr::raw_op("=", a, b))
        }
        other => Err(DslError::unsupported("ci_eq", other)),
    }
}

fn eval_ci_eq(args: &[Value]) -> Result<Value, DslError> {
    match args {
        [Value::Text(a), Value::Text(b)] => Ok(Value::Bool(a.to_uppercase() == b.to_uppercase())),
        [Value::Null(_), _] | [_, Value::Null(_)] => Ok(Value::Null(rupa::SqlType::Bool)),
        [Value::Text(_), other] => Err(DslError::argument("ci_eq", 1, rupa::SqlType::Text, other)),
        [other, _] => Err(DslError::argument("ci_eq", 0, rupa::SqlType::Text, other)),
        other => Err(DslError::Arity {
            function: "ci_eq",
            expected: 2,
            got: other.len(),
        }),
    }
}
