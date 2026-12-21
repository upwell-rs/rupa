//! A JSON column takes documents of its own type only.

use rupa::prelude::*;

/// A document.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Prefs { theme: String }

/// A document of another type.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Limits { rows: u32 }

/// A table with JSON columns of two types.
#[derive(Entity)]
#[entity(table = "users", update_columns)]
struct User {
    #[id] id: i64,
    wrapped: Json<Prefs>,
    #[column(json)] marked: Prefs,
    #[column(json)] limits: Limits,
}

fn main() {
    let prefs = || Prefs { theme: "dark".into() };
    let _ = update::<User>().set_expr(User::MARKED, User::LIMITS);
    let _ = update::<User>().set_expr(User::MARKED, Some(prefs()));
    let _ = update::<User>().set_expr(User::WRAPPED, prefs());
    let _ = update::<User>().set_expr(User::ID, User::MARKED);
}
