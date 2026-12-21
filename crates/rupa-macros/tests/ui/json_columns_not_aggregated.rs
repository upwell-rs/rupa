//! Aggregates that compare values take no JSON column.

use rupa::prelude::*;
use rupa::{count_distinct, max, min};

/// A document.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Prefs { theme: String }

/// A table with a JSON column in each form.
#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id] id: i64,
    wrapped: Json<Prefs>,
    #[column(json)] marked: Prefs,
}

fn main() {
    let _ = count_distinct(User::WRAPPED);
    let _ = count_distinct(User::MARKED);
    let _ = min(User::WRAPPED);
    let _ = max(User::MARKED);
}
