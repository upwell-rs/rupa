use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64 }

#[derive(Aggregate)]
pub struct PerAuthor { #[group_by(Book::AUTHOR_ID)] author_id: i64, #[count(Book::ID)] books: i64 }

fn main() {
    let _ = select::<Book>().aggregate::<PerAuthor>().page(Page::first(2)).paged();
}
