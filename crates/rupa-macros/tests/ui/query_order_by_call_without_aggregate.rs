use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64, pages: Option<i32>, title: String }

#[query(entity = Book, order_by = count() desc)]
fn books() -> Vec<Book>;

fn main() {}
