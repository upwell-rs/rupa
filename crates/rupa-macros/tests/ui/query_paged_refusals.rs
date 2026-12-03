use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64 }

#[derive(Aggregate)]
pub struct PerAuthor { #[group_by(Book::AUTHOR_ID)] author_id: i64, #[count(Book::ID)] books: i64 }

#[query(order_by = id)]
fn no_page() -> Paged<Book>;

#[query(order_by = id, after = $after, limit = 2)]
fn after_cursor(after: Option<&Cursor>) -> Paged<Book>;

#[query(entity = Book, aggregate, page = $page)]
fn aggregated(page: Page) -> Paged<PerAuthor>;

#[query(entity = Book, count)]
fn counted() -> Paged<Book>;

fn main() {}
