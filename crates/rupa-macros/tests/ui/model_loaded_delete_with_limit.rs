use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users", insert, update, delete)]
pub struct User { #[id(generated)] id: i64, name: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "posts", insert, update, delete)]
pub struct Post { #[id(generated)] id: i64, #[column(references = User)] user_id: i64, title: String }

#[derive(Model)]
#[model(entity = Post, insert(parent = user_id), update)]
pub struct PostEdit { #[id] id: Option<i64>, title: String }

#[derive(Model)]
#[model(entity = User, update)]
pub struct UserEdit { #[id] id: i64, name: String, #[loaded(delete, limit = 5)] posts: Vec<PostEdit> }

fn main() {}
