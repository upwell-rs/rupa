use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "a", get = true)]
struct A { #[id] id: i64 }
#[derive(Entity)]
#[entity(table = "b", delete, delete)]
struct B { #[id] id: i64 }
#[derive(Entity)]
#[entity(table = "c", insert_rows)]
struct C { #[id] id: i64 }
fn main() {}
