use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Borrowed<'a> { id: i64, name: &'a str }

#[derive(Model)]
#[model(entity = User)]
pub struct Counted<N> {
    name: String,
    #[count]
    users: N,
}

fn main() {}
