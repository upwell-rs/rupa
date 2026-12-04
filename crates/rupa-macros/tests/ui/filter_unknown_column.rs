use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "books")]
struct Book { #[id] id: i64, title: String }
#[derive(Filter)]
#[filter(entity = Book)]
struct BookFilter {
    #[filter(eq = Book::authr)]
    author: Option<String>,
    #[filter(like = titel)]
    title: Option<String>,
}
fn main() {}
