use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64, pages: Option<i32>, title: String }

#[derive(Model)]
#[model(entity = Book)]
pub struct PerAuthor { #[group_by(author_id)] author_id: i64, #[count] books: i64 }

#[derive(Model)]
#[model(entity = Book)]
pub struct Totals { #[count] copies: i64 }

/// `books` is a field of `PerAuthor`, not of the rows `Totals`.
#[query(having = books > 1)]
fn crowded() -> Vec<Totals>;

fn main() {
    let _ = select::<Book>().order_by(PerAuthor::BOOKS.desc());
    let _ = select::<Totals>().having(|_| PerAuthor::BOOKS.gt(1));
}
