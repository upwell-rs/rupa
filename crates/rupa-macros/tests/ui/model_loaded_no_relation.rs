use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "posts")]
pub struct Post { #[id] id: i64, #[column(references = User)] user_id: i64, title: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "tags")]
pub struct Tag { #[id] id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Author { id: i64, #[loaded] tags: Vec<Tag> }

fn main() {}
