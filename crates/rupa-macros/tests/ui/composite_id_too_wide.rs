use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "t")]
struct T { #[id] a: i64, #[id] b: i64, #[id] c: i64, #[id] d: i64, #[id] e: i64 }
fn main() {}
