use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users", insert, update, delete)]
pub struct User { #[id(generated)] id: i64, name: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "posts", insert, update, delete)]
pub struct Post { #[id(generated)] id: i64, #[column(references = User)] user_id: i64, title: String }

#[derive(Model)]
#[model(entity = Post)]
pub struct ReadPost { #[id] id: i64, title: String }

#[derive(Model)]
#[model(entity = User, insert, update)]
pub struct UserEdit {
    #[id]
    id: Option<i64>,
    name: String,
    #[loaded(insert)]
    added: Vec<ReadPost>,
    #[loaded(update)]
    changed: Vec<ReadPost>,
}

fn main() {}
