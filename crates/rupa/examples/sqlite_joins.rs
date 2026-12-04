//! Declared relations, left joins, models over joins and SQL parameters.
//!
//! Run: `cargo run -p rupa --example sqlite_joins --features sqlite`

#[path = "support/sqlite.rs"]
mod sqlite;

use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "authors", insert)]
struct Author {
    #[id]
    id: i64,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "books", insert)]
struct Book {
    #[id]
    id: i64,
    #[column(references = Author)]
    author_id: i64,
    title: String,
}

/// A book's title and its author's name: a model over the join.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Book, inner_join = Author)]
struct BookWithAuthor {
    title: String,
    #[from(Author::name)]
    author: String,
}

#[rupa::query(filter = Author::name == $name)]
fn books_by(name: &str) -> Vec<BookWithAuthor>;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pool = sqlite::open("CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
    raw().sql("CREATE TABLE books (id INTEGER PRIMARY KEY, author_id INTEGER NOT NULL, title TEXT NOT NULL)").affected().execute(&pool)?;
    insert::<Author>()
        .values(&[
            Author {
                id: 1,
                name: "Ada".into(),
            },
            Author {
                id: 2,
                name: "Grace".into(),
            },
        ])
        .affected()
        .execute(&pool)?;
    insert::<Book>()
        .value(&Book {
            id: 10,
            author_id: 1,
            title: "Notes".into(),
        })
        .affected()
        .execute(&pool)?;

    let joined = select::<Author>()
        .join::<Book>()
        .left()
        .all()
        .execute(&pool)?;
    assert_eq!(joined.len(), 2);
    assert_eq!(
        joined[0].1.as_ref().map(|book| book.title.as_str()),
        Some("Notes")
    );
    assert!(joined[1].1.is_none());

    let reverse = select::<Book>()
        .join::<Author>()
        .inner_via(Book::author())
        .all()
        .execute(&pool)?;
    assert_eq!(reverse[0].1.name, "Ada");

    let by_ada = books_by("Ada").execute(&pool)?;
    assert_eq!(
        by_ada,
        [BookWithAuthor {
            title: "Notes".into(),
            author: "Ada".into()
        }]
    );

    let sql = rupa::sql::render_query(&books_by("Ada"), &rupa::Sqlite)?;
    assert!(sql.sql.contains("JOIN"));
    assert!(!sql.sql.contains("'Ada'"));
    assert_eq!(sql.params.len(), 1);

    println!("left join, declared query, merged row and bound SQL passed");
    Ok(())
}
