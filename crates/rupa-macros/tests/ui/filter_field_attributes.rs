use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "books")]
struct Book { #[id] id: i64, title: String }
#[derive(Filter)]
struct NoEntity {
    #[filter(eq = Book::title)]
    title: Option<String>,
}
#[derive(Filter)]
#[filter(entity = Book)]
struct NoOperator {
    title: Option<String>,
}
#[derive(Filter)]
#[filter(entity = Book)]
struct NotOptional {
    #[filter(eq = title)]
    title: String,
}
fn main() {}
