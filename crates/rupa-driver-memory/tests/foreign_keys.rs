//! `MemoryDb::foreign_keys`: declared references enforced, opt-in, per
//! statement.

use rupa::prelude::*;
use rupa::{ConstraintKind, ErrorKind};
use rupa_core::exec::ExecError;
use rupa_driver_memory::{MemoryDb, MemoryError};

/// A shelf, keyed by its stack and its own key.
#[derive(Debug, Clone, PartialEq, Entity, Insertable, Updatable)]
#[entity(table = "shelves", insert, delete)]
struct Shelf {
    #[id]
    stack: String,
    #[id]
    key: String,
}

/// A book on a shelf, which it may not be on yet, and by an author it may
/// not have.
#[derive(Debug, Clone, PartialEq, Entity, Insertable, Updatable)]
#[entity(
    table = "books",
    foreign_key(fields = (shelf_stack, shelf_key), references = Shelf, relation = shelf),
    insert,
    delete
)]
struct Book {
    #[id]
    id: i64,
    shelf_stack: Option<String>,
    shelf_key: Option<String>,
    #[column(references = Author)]
    author_id: Option<i64>,
}

/// An author.
#[derive(Debug, Clone, PartialEq, Entity, Insertable, Updatable)]
#[entity(table = "authors", insert, update_columns, delete)]
struct Author {
    #[id]
    id: i64,
    name: String,
}

fn shelf(stack: &str, key: &str) -> Shelf {
    Shelf {
        stack: stack.into(),
        key: key.into(),
    }
}

fn book(id: i64, shelf: Option<(&str, &str)>, author_id: Option<i64>) -> Book {
    Book {
        id,
        shelf_stack: shelf.map(|(stack, _)| stack.into()),
        shelf_key: shelf.map(|(_, key)| key.into()),
        author_id,
    }
}

/// A library with one author and one shelf; `enforced` turns the books'
/// foreign keys on.
fn library(enforced: bool) -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Shelf>()
        .register::<Author>()
        .register::<Book>();

    if enforced {
        db.foreign_keys::<Book>();
    }

    insert::<Shelf>()
        .value(&shelf("a", "1"))
        .affected()
        .execute(&db)
        .expect("a shelf");
    insert::<Author>()
        .value(&Author {
            id: 1,
            name: "Ada".into(),
        })
        .affected()
        .execute(&db)
        .expect("an author");

    db
}

fn books(db: &MemoryDb) -> Vec<Book> {
    select::<Book>()
        .order_by(Book::ID.asc())
        .all()
        .execute(db)
        .expect("books")
}

fn assert_violation(r: Result<u64, MemoryError>) {
    let e = r.expect_err("a foreign key violation");

    assert!(
        matches!(e, MemoryError::ForeignKeyViolation(_)),
        "a foreign key violation, got {e:?}"
    );
    assert_eq!(e.kind(), ErrorKind::Constraint(ConstraintKind::ForeignKey));
}

#[test]
fn references_are_not_enforced_unless_asked_for() {
    let db = library(false);

    let n = insert::<Book>()
        .value(&book(1, Some(("b", "9")), Some(9)))
        .affected()
        .execute(&db)
        .expect("an orphan is accepted");

    assert_eq!(n, 1);
}

#[test]
fn a_reference_with_a_null_references_nothing() {
    let db = library(true);
    let half_shelved = Book {
        shelf_key: None,
        ..book(2, Some(("b", "9")), None)
    };
    let unshelved = [book(1, None, None), half_shelved];

    for b in &unshelved {
        insert::<Book>()
            .value(b)
            .affected()
            .execute(&db)
            .expect("a null in the key matches no row");
    }

    assert_violation(
        insert::<Book>()
            .value(&book(3, Some(("a", "9")), None))
            .affected()
            .execute(&db),
    );
    assert_eq!(books(&db), unshelved);
}

#[test]
fn every_column_of_a_composite_key_must_match() {
    let db = library(true);
    let shelved = book(1, Some(("a", "1")), Some(1));

    insert::<Book>()
        .value(&shelved)
        .affected()
        .execute(&db)
        .expect("both parts match the shelf");

    assert_violation(
        insert::<Book>()
            .value(&book(2, Some(("a", "2")), Some(1)))
            .affected()
            .execute(&db),
    );
    assert_violation(
        insert::<Book>()
            .value(&book(3, Some(("b", "1")), Some(1)))
            .affected()
            .execute(&db),
    );
    assert_eq!(books(&db), [shelved]);
}

#[test]
fn a_referenced_row_keeps_its_key_until_unreferenced() {
    let db = library(true);

    insert::<Book>()
        .values(&[book(1, Some(("a", "1")), Some(1)), book(2, None, Some(1))])
        .affected()
        .execute(&db)
        .expect("two books by the author");

    assert_violation(
        update::<Author>()
            .set(Author::ID, &2)
            .filter(Author::ID.eq(1))
            .affected()
            .execute(&db),
    );
    assert_violation(
        delete::<Shelf>()
            .filter(Shelf::STACK.eq("a"))
            .affected()
            .execute(&db),
    );

    let renamed = update::<Author>()
        .set(Author::NAME, &"Lovelace".to_owned())
        .filter(Author::ID.eq(1))
        .affected()
        .execute(&db)
        .expect("a column outside the key changes freely");
    let unshelved = delete::<Book>()
        .filter(Book::ID.eq(1))
        .affected()
        .execute(&db)
        .expect("the shelved book goes");
    let emptied = delete::<Shelf>()
        .filter(Shelf::STACK.eq("a"))
        .affected()
        .execute(&db)
        .expect("an unreferenced shelf goes");

    assert_eq!((renamed, unshelved, emptied), (1, 1, 1));
}
