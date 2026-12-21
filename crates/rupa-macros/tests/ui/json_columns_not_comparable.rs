//! JSON columns take no comparison and no ordering.

use rupa::prelude::*;

/// A document.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Prefs { theme: String }

/// A table with a JSON column in each form.
#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id] id: i64,
    wrapped: Json<Prefs>,
    wrapped_nullable: Option<Json<Prefs>>,
    #[column(json)] marked: Prefs,
    #[column(json)] marked_nullable: Option<Prefs>,
}

fn main() {
    let prefs = || Json(Prefs { theme: "dark".into() });
    let _ = User::WRAPPED.eq(prefs());
    let _ = User::WRAPPED_NULLABLE.eq(prefs());
    let _ = ExprOps::eq(User::MARKED, prefs());
    let _ = ExprOps::eq(User::MARKED_NULLABLE, prefs());
    let _ = User::WRAPPED.asc();
}
