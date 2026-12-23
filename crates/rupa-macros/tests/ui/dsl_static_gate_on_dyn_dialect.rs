//! A gated DSL function is refused over a dialect chosen at run time.

use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::dsl::{self, Dialect, DslError, Expr};
#[allow(unused_imports)]
use rupa::DatabaseError;
/// The entity queried.
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String, #[column(json)] prefs: serde_json::Value }

#[repository]
pub trait Users: Send + Sync {
    #[query(filter = dsl::json_contains(prefs, $part))]
    async fn with_prefs(&self, part: serde_json::Value) -> Result<Vec<User>, DatabaseError>;
}
fn wire(exec: rupa::asynchronous::BoxExecutor) -> std::sync::Arc<dyn Users> {
    std::sync::Arc::new(UsersRepo::new(exec))
}
fn main() {}
