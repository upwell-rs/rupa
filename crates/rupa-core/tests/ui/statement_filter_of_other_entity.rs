#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::ColumnMeta;
use rupa_core::ir::TableRef;
use rupa_core::prelude::*;

struct Post;

impl Post {
    const ID: Column<Post, i64, Scalar> = Column::scalar_in(TableRef::new("posts"), "id");
    const TITLE: Column<Post, String, Scalar> = Column::scalar_in(TableRef::new("posts"), "title");
}

impl Relation for Post {
    const TABLE: TableRef = TableRef::new("posts");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

fn main() {
    let _ = select::<User>().filter(Post::ID.eq(5));
    let _ = update::<User>().set(User::ACTIVE, &false).filter(Post::ID.eq(5));
    let _ = update::<User>().set_expr(User::EMAIL, Post::TITLE);
    let _ = delete::<User>().filter(Post::ID.eq(5));
}
