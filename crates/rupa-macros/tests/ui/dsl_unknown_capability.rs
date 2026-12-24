//! A DSL function cannot require a capability that does not exist.

use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::dsl::{self, Dialect, DslError, Expr};
#[allow(unused_imports)]
use rupa::DatabaseError;
/// The entity queried.
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String, #[column(json)] prefs: serde_json::Value }

#[dsl::function(requires = Telepathy)]
fn f(a: Expr<String>) -> Expr<bool> { Expr::raw_op("=", a.clone(), a) }
fn main() {}
