//! A composite column compares for equality only: only PostgreSQL orders
//! composites, so range comparisons and `min`/`max` don't compile.

use rupa::prelude::*;

/// A point.
#[derive(Composite, Clone, Copy)]
#[composite(name = "point")]
struct Point {
    x: Option<i32>,
    y: Option<i32>,
}

/// A place with a composite column.
#[derive(Entity)]
#[entity(table = "places")]
struct Place {
    #[id]
    id: i64,
    at: Point,
}

fn main() {
    let origin = Point { x: Some(0), y: Some(0) };
    let _ = Place::AT.eq(origin);
    let _ = Place::AT.in_([origin]);
    let _ = Place::AT.lt(origin);
    let _ = rupa::max(Place::AT);
}
