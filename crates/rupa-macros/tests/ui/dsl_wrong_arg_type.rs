//! A DSL function refuses a parameter of the wrong type.

use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::dsl::{self, Dialect, DslError, Expr};
#[allow(unused_imports)]
use rupa::DatabaseError;
/// The entity queried.
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String, #[column(json)] prefs: serde_json::Value }

#[query(filter = dsl::ilike(email, $n))]
fn f(n: i64) -> Vec<User>;
fn main() {}
