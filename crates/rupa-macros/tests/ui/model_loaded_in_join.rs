use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "posts")]
pub struct Post { #[id] id: i64, #[column(references = User)] user_id: i64, title: String }

#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User)]
pub struct Author { id: i64, #[loaded] posts: Vec<Post> }

#[derive(Model)]
#[model(entity = Post)]
pub struct PostBy { id: i64, #[inner_join] author: Author }

fn main() {}
