//! Entities keyed by several `#[id]` fields, end to end on the memory
//! backend, through the facade and through `rupa-core` directly.

use rupa::core::schema::Table;
use rupa::core::{KeyError, ResultError, TooLong};
use rupa::prelude::*;
use rupa::{ExecError, VarChar};
use rupa_driver_memory::MemoryDb;

/// A setting, keyed by its stack and its own key.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "entries",
    unique_keys(),
    get,
    insert,
    update_columns,
    delete,
    update
)]
struct Entry {
    #[id]
    stack: VarChar<8>,
    #[id]
    key: String,
    value: String,
    hits: i64,
}

/// A keyed patch of an entry: both id fields, in the entity's order.
#[derive(Updatable)]
#[updatable(entity = Entry)]
struct EntryPatch {
    #[id]
    stack: VarChar<8>,
    #[id]
    key: String,
    value: Option<String>,
}

/// Direct use of `rupa-core`, with an id of three parts.
#[derive(Debug, Clone, PartialEq, Entity)]
#[rupa(crate = rupa::core)]
#[entity(table = "cells", get, insert, delete)]
struct Cell {
    #[id]
    sheet: i32,
    #[id]
    row: i64,
    #[id]
    column: String,
    body: Option<String>,
}

fn stack(name: &str) -> VarChar<8> {
    VarChar::new(name).expect("fits")
}

fn entry(stack_name: &str, key: &str, value: &str) -> Entry {
    Entry {
        stack: stack(stack_name),
        key: key.into(),
        value: value.into(),
        hits: 0,
    }
}

fn db() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Entry>().register::<Cell>();
    insert::<Entry>()
        .values(&[
            entry("main", "a.b", "one"),
            entry("main", "a.c", "two"),
            entry("dev", "a.b", "three"),
        ])
        .affected()
        .execute(&db)
        .expect("entries inserted");

    db
}

#[test]
fn several_ids_make_a_tuple_id_in_field_order() {
    let e = entry("main", "a.b", "one");

    let id: (&VarChar<8>, &String) = e.id();

    assert_eq!(Entry::ID_COLUMNS, ["stack", "key"]);
    assert_eq!(id, (&stack("main"), &"a.b".to_owned()));
    assert_eq!(
        Table::of::<Entry>().primary_key,
        ["stack", "key"],
        "the primary key lists every id column, in field order"
    );
    assert_eq!(Cell::ID_COLUMNS, ["sheet", "row", "column"]);
}

#[test]
fn get_takes_borrowed_and_owned_tuple_keys() {
    let db = db();
    let owned: <Entry as rupa::Entity>::Id = (stack("main"), "a.b".to_owned());
    let stored = entry("main", "a.b", "one");

    let borrowed = get::<Entry>(&("main", "a.b")).execute(&db).expect("get");
    let by_owned = get::<Entry>(&owned).execute(&db).expect("get");
    let by_id = get::<Entry>(&stored.id()).execute(&db).expect("get");
    let other_stack = get::<Entry>(&("dev", "a.b")).execute(&db).expect("get");
    let missing = get::<Entry>(&("main", "nope")).execute(&db).expect("get");

    assert_eq!(borrowed.as_ref(), Some(&stored));
    assert_eq!(by_owned, borrowed);
    assert_eq!(by_id, borrowed);
    assert_eq!(other_stack.map(|e| e.value), Some("three".into()));
    assert_eq!(missing, None, "both parts must match");
}

#[test]
fn a_part_its_id_cannot_hold_refuses_the_key() {
    let db = db();

    let refused = get::<Entry>(&("much-too-long", "a.b"))
        .execute(&db)
        .expect_err("refused");

    assert!(matches!(
        refused.result_error(),
        Some(&ResultError::Key(KeyError::Text(TooLong {
            max: 8,
            len: 13
        })))
    ));
}

#[test]
fn update_and_delete_by_a_composite_id() {
    let db = db();
    let mut changed = entry("main", "a.b", "uno");
    changed.hits = 7;
    let patch = EntryPatch {
        stack: stack("main"),
        key: "a.c".into(),
        value: Some("dos".into()),
    };

    let updated = update::<Entry>().values(&changed).affected().execute(&db);
    let patched = update::<Entry>().values(&patch).affected().execute(&db);
    let by_id = delete::<Entry>()
        .by_id(&("dev", "a.b"))
        .affected()
        .execute(&db);
    let one = delete::<Entry>().one(&changed).build::<bool>().execute(&db);
    let left = select::<Entry>().all().execute(&db).expect("select");

    assert_eq!(updated.expect("update by entity"), 1);
    assert_eq!(patched.expect("update by patch"), 1);
    assert_eq!(by_id.expect("delete by id"), 1);
    assert!(one.expect("delete one"));
    assert_eq!(
        left,
        [Entry {
            value: "dos".into(),
            ..entry("main", "a.c", "two")
        }],
        "each write touched exactly the row its key names"
    );
}

#[test]
fn the_composite_key_is_unique_and_its_parts_are_not() {
    let db = db();

    let duplicate = insert::<Entry>()
        .values(&entry("main", "a.b", "again"))
        .affected()
        .execute(&db);
    let same_key_other_stack = insert::<Entry>()
        .values(&entry("ops", "a.b", "four"))
        .affected()
        .execute(&db);

    assert!(duplicate.is_err(), "the whole key is taken");
    assert_eq!(same_key_other_stack.expect("a new key"), 1);
}

#[test]
fn an_upsert_targets_the_composite_key() {
    let db = db();
    let put = |value: &str| {
        insert::<Entry>()
            .values(&entry("main", "a.b", value))
            .on_conflict((Entry::STACK, Entry::KEY))
            .do_update(Entry::VALUE)
            .affected()
            .execute(&db)
    };

    put("updated").expect("upsert on the key");
    put("again").expect("upsert on the key");

    let found = get::<Entry>(&("main", "a.b")).execute(&db).expect("get");
    let count = select::<Entry>().all().execute(&db).expect("select").len();

    assert_eq!(found.map(|e| e.value), Some("again".into()));
    assert_eq!(count, 3, "the conflicting row is updated, not added");
}

#[test]
fn core_lookups_take_composite_keys_without_the_facade() {
    let db = db();
    let cell = Cell {
        sheet: 1,
        row: 2,
        column: "B".into(),
        body: Some("=A1".into()),
    };

    rupa::core::insert::<Cell>()
        .values(&cell)
        .affected()
        .execute(&db)
        .expect("cell inserted");

    let found = rupa::core::get::<Cell>(&(1, 2_i64, "B"))
        .execute(&db)
        .expect("get");
    let removed = rupa::core::delete::<Cell>()
        .one(&cell)
        .affected()
        .execute(&db)
        .expect("delete");

    assert_eq!(found, Some(cell));
    assert_eq!(removed, 1);
}
