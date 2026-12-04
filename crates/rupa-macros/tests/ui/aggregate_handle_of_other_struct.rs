use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64, pages: Option<i32>, title: String }

#[derive(Aggregate)]
pub struct PerAuthor { #[group_by(Book::AUTHOR_ID)] author_id: i64, #[count] books: i64 }

#[derive(Aggregate)]
pub struct Totals { #[count] books: i64 }

fn main() {
    let _ = select::<Book>().order_by(PerAuthor::BOOKS.desc());
    let _ = select::<Book>().aggregate::<Totals>().having(PerAuthor::BOOKS.gt(1));
}
