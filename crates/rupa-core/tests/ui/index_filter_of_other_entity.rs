#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::ColumnMeta;
use rupa_core::ir::TableRef;
use rupa_core::prelude::*;
use rupa_core::schema::{BTree, Check, IndexKind};

struct Post;

impl Post {
    const ID: Column<Post, i64, Scalar> = Column::scalar_in(TableRef::new("posts"), "id");
}

impl Relation for Post {
    const TABLE: TableRef = TableRef::new("posts");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

fn main() {
    let _ = BTree::on("users_active", User::ACTIVE).filter(Post::ID.eq(5));
    let _ = BTree::on("users_active", User::ACTIVE).and_expr(Expr::<i64, Post>::call("abs", [Expr::from_node(Post::ID.into_expr_node())]));
    let _ = Check::on::<User>("users_post", Post::ID.gt(0));
}
