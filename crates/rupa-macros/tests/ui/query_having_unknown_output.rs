use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64, pages: Option<i32>, title: String }

#[derive(Aggregate)]
pub struct PerAuthor { #[group_by(Book::AUTHOR_ID)] author_id: i64, #[count] books: i64 }

#[query(entity = Book, having = pages > 1)]
fn many() -> Vec<PerAuthor>;

fn main() {}
