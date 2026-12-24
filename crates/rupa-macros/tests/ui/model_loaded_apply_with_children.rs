//! `.apply(..)` takes a shape one statement writes whole, which a model that
//! writes its lists is not.
use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "users", insert)]
pub struct User { #[id(generated)] id: i64, name: String }

#[derive(Entity)]
#[entity(table = "posts", insert)]
pub struct Post { #[id(generated)] id: i64, #[column(references = User)] user_id: i64, title: String }

#[derive(Model)]
#[model(entity = Post, insert(parent = user_id), update)]
pub struct PostEdit { #[id] id: Option<i64>, title: String }

#[derive(Model)]
#[model(entity = User, insert, update)]
pub struct UserEdit { #[id] id: Option<i64>, name: String, #[loaded(insert, update)] posts: Vec<PostEdit> }

fn main() {
    let user = UserEdit { id: None, name: String::new(), posts: vec![] };
    let _ = update::<User>().apply(&user);
}
