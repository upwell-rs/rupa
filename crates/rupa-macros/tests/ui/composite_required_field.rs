//! PostgreSQL cannot make a field of a composite `NOT NULL`, so every field
//! is an `Option`.

use rupa::Composite;

/// A point with a field that must not be `NULL`.
#[derive(Composite)]
#[composite(name = "point")]
struct Point {
    x: i32,
    y: Option<i32>,
}

fn main() {}
