use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "books")]
struct Book { #[id] id: i64, title: String, year: i32 }
#[derive(Filter)]
#[filter(entity = Book)]
struct BookFilter {
    #[filter(eq = Book::year)]
    year: Option<String>,
    #[filter(is_in = title)]
    titles: Option<Vec<i64>>,
}
fn main() {}
