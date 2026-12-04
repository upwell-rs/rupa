use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[query(having = id > 1)]
fn crowded() -> Vec<User>;

fn main() {}
