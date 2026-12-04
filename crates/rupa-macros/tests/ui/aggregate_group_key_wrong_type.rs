use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64, pages: Option<i32>, title: String }

#[derive(Aggregate)]
pub struct Key { #[group_by(Book::TITLE)] title: i64, #[count] books: i64 }

fn main() {}
