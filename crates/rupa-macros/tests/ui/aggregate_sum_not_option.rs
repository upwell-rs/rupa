use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64, pages: Option<i32>, title: String }

#[derive(Aggregate)]
pub struct Sum { #[group_by(Book::AUTHOR_ID)] author_id: i64, #[sum(Book::PAGES)] pages: i64 }

fn main() {}
