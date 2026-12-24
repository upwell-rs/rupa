use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users", insert, update)]
pub struct User { #[id(generated)] id: i64, name: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "posts", insert, update)]
pub struct Post { #[id(generated)] id: i64, #[column(references = User)] user_id: i64, title: String }

#[derive(Model)]
#[model(entity = Post, insert(parent = user_id), update)]
pub struct PostEdit { #[id] id: Option<i64>, title: String }

#[derive(Model)]
#[model(entity = User, insert)]
pub struct UserEdit { #[id] id: Option<i64>, name: String, #[loaded(update)] posts: Vec<PostEdit> }

fn main() {}
