use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64 }

#[query(order_by = id, after = $after, limit = 2)]
fn after_cursor(after: Option<&Cursor>) -> Paged<Book>;

#[query(entity = Book, count)]
fn counted() -> Paged<Book>;

fn main() {}
