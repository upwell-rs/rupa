//! A DSL function takes expressions only.

use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::dsl::{self, Dialect, DslError, Expr};
#[allow(unused_imports)]
use rupa::DatabaseError;
/// The entity queried.
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String, #[column(json)] prefs: serde_json::Value }

#[dsl::function]
fn f(a: std::path::PathBuf) -> Expr<bool> { todo!() }
fn main() {}
