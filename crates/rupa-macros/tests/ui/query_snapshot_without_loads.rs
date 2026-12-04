use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "books")]
pub struct Book { #[id] id: i64, title: String }

#[query(sql = "SELECT id, title FROM books", snapshot = false)]
fn books() -> Vec<Book>;

#[query(get, snapshot = false)]
fn book(id: i64) -> Option<Book>;

fn main() {}
