//! A JSON field needs a type serde can write and read.

use rupa::prelude::*;

/// A type without serde.
struct Opaque;

/// A table with that type in each form of a JSON column.
#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id] id: i64,
    #[column(json)] marked: Opaque,
    #[column(json)] nullable: Option<Opaque>,
    wrapped: rupa::Json<Opaque>,
}

fn main() {}
