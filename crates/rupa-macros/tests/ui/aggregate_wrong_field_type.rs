use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64, pages: Option<i32>, title: String }

#[derive(Aggregate)]
pub struct Wrong { #[group_by(Book::AUTHOR_ID)] author_id: i64, #[count(Book::ID)] books: i32 }

fn main() {}
