use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "authors")]
pub struct Author { #[id] id: i64, name: String }
#[derive(Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, author_id: i64 }
#[derive(Filter)]
#[filter(entity = Book)]
pub struct ByAuthor {
    #[filter(eq = Author::name)]
    author_name: Option<String>,
}
#[query(filter = $filter)]
fn search(filter: &ByAuthor) -> Vec<Book>;
fn main() {
    let filter = ByAuthor { author_name: None };
    let _ = select::<Book>().filter(&filter);
}
