use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "authors")]
pub struct Author { #[id] id: i64, name: String }

#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64, title: String }

#[query(entity = Book, having = count() > 1)]
fn crowded() -> Vec<Book>;

#[query(inner_join = Author on Author::id == Book::author_id, order_by = count() desc)]
fn by_count() -> Vec<(Book, Author)>;

#[query(inner_join = Author on Author::id == Book::author_id, having = count() > 1)]
fn crowded_pairs() -> Vec<(Book, Author)>;

fn main() {}
