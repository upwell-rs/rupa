//! `#[loaded(insert, update, delete)]`: what saving a model does to the rows
//! of its lists, on the memory backend.

#[path = "support/loaded_models.rs"]
mod loaded_models;
#[path = "support/write_models.rs"]
#[expect(
    dead_code,
    reason = "only `Otherwise` of the shared models is used here"
)]
mod write_models;

use std::marker::PhantomData;

use loaded_models::{
    Adding, AnyOrder, Editing, InvoiceEdit, Item, ItemEdit, Line, LineKey, MarkEdit, Order,
    OrderEdit, Pruning, database, item, line, order,
};
use rupa::prelude::*;
use rupa::{Insertable, Updatable};
use rupa_driver_memory::MemoryDb;
use write_models::Otherwise;

/// Whether `T` is a write shape of `E`: the inherent constants when it is,
/// and otherwise those of [`Otherwise`].
struct Shape<T, E>(PhantomData<(T, E)>);

struct Patch<T, E>(PhantomData<(T, E)>);

impl<T, E> Otherwise for Shape<T, E> {}

impl<T, E> Otherwise for Patch<T, E> {}

impl<E: Relation, T: Insertable<E>> Shape<T, E> {
    const ANSWER: bool = true;
}

impl<E: Relation, T: Updatable<E>> Patch<T, E> {
    const ANSWER: bool = true;
}

/// A database holding [`order`], and the order as it is stored.
fn stored() -> (MemoryDb, OrderEdit) {
    let db = database();

    insert::<Order>()
        .value(&order())
        .execute(&db)
        .expect("inserts");

    let stored = load(&db);

    (db, stored)
}

fn load(db: &MemoryDb) -> OrderEdit {
    select::<OrderEdit>()
        .one()
        .execute(db)
        .expect("the one order")
}

/// Each line of the database, as its order and its stock unit.
fn lines(db: &MemoryDb) -> Vec<(i64, String)> {
    select::<Line>()
        .order_by(Line::ID.asc())
        .all()
        .execute(db)
        .expect("reads")
        .into_iter()
        .map(|l| (l.order_id, l.sku))
        .collect()
}

fn skus(order: &OrderEdit) -> Vec<&str> {
    order.lines.iter().map(|l| l.sku.as_str()).collect()
}

fn save(db: &MemoryDb, order: &OrderEdit) {
    update::<Order>().one(order).execute(db).expect("saves");
}

#[test]
fn an_insert_writes_every_level_under_the_new_keys() {
    let (_, stored) = stored();

    let expected = OrderEdit {
        id: Some(1),
        lines: vec![
            line(Some(1), "bolt", &[(Some(1), "urgent")]),
            line(Some(2), "nut", &[]),
        ],
        invoice: Some(InvoiceEdit {
            id: Some(1),
            total: 10,
        }),
        items: vec![item(1, 1, "gift")],
        ..order()
    };
    assert_eq!(stored, expected);
}

#[test]
fn an_insert_gives_back_what_is_asked_of_the_models_own_rows() {
    let db = database();
    let new = || insert::<Order>().value(&order());
    let two = [order(), order()];

    let id = new().returning_id().execute(&db).expect("inserts");
    let row = new().returning_one().execute(&db).expect("inserts");
    let ids = insert::<Order>()
        .values(&two)
        .execute(&db)
        .expect("inserts");
    let count = insert::<Order>()
        .values(&two)
        .affected()
        .execute(&db)
        .expect("inserts");

    assert_eq!((id, row.id, row.note.as_str()), (1, 2, "first"));
    assert_eq!((ids, count), (vec![3, 4], 2));
    assert_eq!(lines(&db).len(), 12);
}

#[test]
fn a_save_updates_inserts_and_deletes_at_every_level() {
    let (db, mut order) = stored();
    order.lines.remove(1);
    order.lines[0].sku = "screw".into();
    order.lines[0].marks = vec![MarkEdit {
        id: None,
        text: "late".into(),
    }];
    order.lines.push(line(None, "washer", &[(None, "new")]));
    order.invoice = Some(InvoiceEdit {
        id: None,
        total: 20,
    });
    order.items = vec![item(9, 1, "card"), item(9, 2, "bag")];

    save(&db, &order);

    let expected = OrderEdit {
        lines: vec![
            line(Some(1), "screw", &[(Some(2), "late")]),
            line(Some(3), "washer", &[(Some(3), "new")]),
        ],
        invoice: Some(InvoiceEdit {
            id: Some(2),
            total: 20,
        }),
        items: vec![item(1, 1, "card"), item(1, 2, "bag")],
        ..order
    };
    assert_eq!(load(&db), expected);
}

#[test]
fn a_save_of_empty_lists_deletes_their_rows() {
    let (db, mut order) = stored();
    order.lines.clear();
    order.invoice = None;
    order.items.clear();

    save(&db, &order);

    assert_eq!(load(&db), order);
}

#[test]
fn insert_alone_adds_the_new_rows_and_leaves_the_rest() {
    let (db, _) = stored();
    let adding = Adding {
        id: Some(1),
        note: "second".into(),
        lines: vec![line(Some(1), "ignored", &[]), line(None, "washer", &[])],
        items: vec![item(1, 1, "ignored"), item(1, 2, "bag")],
    };

    update::<Order>().one(&adding).execute(&db).expect("saves");

    let after = load(&db);
    let names: Vec<_> = after.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(skus(&after), ["bolt", "nut", "washer"]);
    assert_eq!(names, ["gift"]);
}

#[test]
fn update_alone_changes_the_listed_rows_and_keeps_the_others() {
    let (db, _) = stored();
    let editing = Editing {
        id: 1,
        note: "second".into(),
        lines: vec![line(Some(2), "washer", &[])],
    };

    update::<Order>().one(&editing).execute(&db).expect("saves");

    assert_eq!(skus(&load(&db)), ["bolt", "washer"]);
}

#[test]
fn delete_alone_keeps_exactly_the_listed_rows() {
    let (db, before) = stored();
    let pruning = Pruning {
        id: 1,
        note: "second".into(),
        invoice: None,
        lines: vec![LineKey { id: 2 }],
    };

    update::<Order>().one(&pruning).execute(&db).expect("saves");

    let after = load(&db);
    assert_eq!(skus(&after), ["nut"]);
    assert_eq!(after.invoice, before.invoice);
}

#[test]
fn a_model_of_any_child_writes_its_list() {
    let db = database();
    let order = AnyOrder {
        id: None,
        note: "first".into(),
        lines: vec![line(None, "bolt", &[])],
    };

    let id = insert::<Order>()
        .value(&order)
        .execute(&db)
        .expect("inserts");
    let order = AnyOrder {
        id: Some(id),
        lines: vec![line(None, "nut", &[])],
        ..order
    };
    update::<Order>().one(&order).execute(&db).expect("saves");

    assert_eq!(lines(&db), [(id, String::from("nut"))]);
}

#[test]
fn a_model_that_writes_lists_is_no_write_shape() {
    const { assert!(!Shape::<OrderEdit, Order>::ANSWER) };
    const { assert!(!Patch::<OrderEdit, Order>::ANSWER) };
    const { assert!(!Shape::<Adding, Order>::ANSWER) };
    const { assert!(!Patch::<Pruning, Order>::ANSWER) };
    const { assert!(Shape::<ItemEdit, Item>::ANSWER) };
    const { assert!(Patch::<ItemEdit, Item>::ANSWER) };
}
