//! `#[inner_join(insert, update)]` and `#[left_join(..)]`: what saving a model
//! does to the rows it joins, on the memory backend.

#[path = "support/joined_models.rs"]
mod joined_models;

use joined_models::{
    Above, AnyOrder, Category, CategoryEdit, CityEdit, Customer, CustomerEdit, NewPointer, Order,
    OrderEdit, Placed, Pointer, PointerEdit, Reassigned, Setting, SettingEdit, customer, database,
    names, order,
};
use rupa::core::error::{ResultError, WriteError};
use rupa::core::ir::TableRef;
use rupa::prelude::*;
use rupa_driver_memory::{MemoryDb, MemoryError};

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

fn row(db: &MemoryDb) -> Order {
    select::<Order>().one().execute(db).expect("the one order")
}

/// Why saving `$model`, a row of `$entity`, is refused.
macro_rules! refused {
    ($db:expr, $entity:ty, $model:expr) => {
        match update::<$entity>().one($model).execute($db) {
            Err(MemoryError::Result(ResultError::Write(error))) => error,
            result => panic!("expected a write error, got {result:?}"),
        }
    };
}

fn not_linked(table: TableRef) -> WriteError {
    WriteError::NotLinked { table }
}

fn no_key(table: TableRef) -> WriteError {
    WriteError::NoKey { table }
}

#[test]
fn an_insert_writes_the_joined_rows_first() {
    let (db, stored) = stored();

    let expected = OrderEdit {
        id: Some(1),
        customer: CustomerEdit {
            id: Some(1),
            city: Some(CityEdit {
                id: Some(1),
                name: "Lund".into(),
            }),
            ..customer(None, "Ada")
        },
        ..order()
    };

    assert_eq!(stored, expected);
    assert_eq!(row(&db).reviewer_id, None);
}

#[test]
fn every_inserted_model_gets_joined_rows_of_its_own() {
    let db = database();
    let new = OrderEdit {
        reviewer: Some(customer(Some(1), "Grace")),
        ..order()
    };

    let ids = insert::<Order>()
        .values(&[new.clone(), new])
        .execute(&db)
        .expect("inserts");

    let rows = select::<Order>()
        .order_by(Order::ID.asc())
        .all()
        .execute(&db)
        .expect("reads");
    let links: Vec<_> = rows
        .iter()
        .map(|o| (o.customer_id, o.reviewer_id))
        .collect();

    assert_eq!(ids, [1, 2]);
    assert_eq!(links, [(1, Some(2)), (3, Some(4))]);
    assert_eq!(names(&db), ["Ada", "Grace", "Ada", "Grace"]);
}

#[test]
fn a_save_updates_the_joined_rows() {
    let (db, mut order) = stored();
    order.note = "second".into();
    order.customer.name = "Ada L".into();
    order.customer.city.as_mut().expect("a city").name = "Malmö".into();

    update::<Order>().one(&order).execute(&db).expect("saves");

    assert_eq!(load(&db), order);
}

#[test]
fn a_joined_row_that_is_none_changes_nothing() {
    let (db, before) = stored();
    let mut order = before.clone();
    order.customer.city = None;

    update::<Order>().one(&order).execute(&db).expect("saves");

    assert_eq!(load(&db), before);
}

#[test]
fn a_joined_row_must_be_the_one_the_order_refers_to() {
    let (db, before) = stored();
    let foreign = OrderEdit {
        note: "lost".into(),
        customer: customer(Some(9), "Eve"),
        ..before.clone()
    };
    let unreferred = OrderEdit {
        reviewer: Some(customer(Some(1), "Eve")),
        ..before.clone()
    };
    let new = OrderEdit {
        customer: customer(None, "Eve"),
        ..before.clone()
    };

    assert_eq!(refused!(&db, Order, &foreign), not_linked(Customer::TABLE));
    assert_eq!(
        refused!(&db, Order, &unreferred),
        not_linked(Customer::TABLE)
    );
    assert_eq!(refused!(&db, Order, &new), no_key(Customer::TABLE));
    assert_eq!(load(&db), before);
}

#[test]
fn a_plain_field_moves_the_order_to_the_joined_row() {
    let (db, before) = stored();

    insert::<Customer>()
        .value(&customer(None, "Grace"))
        .execute(&db)
        .expect("inserts");

    let moved = Reassigned {
        id: before.id,
        note: "moved".into(),
        customer_id: 2,
        reviewer_id: Some(1),
        customer: customer(Some(2), "Grace H"),
        reviewer: Some(customer(Some(1), "Ada L")),
    };

    update::<Order>().one(&moved).execute(&db).expect("saves");

    assert_eq!((row(&db).customer_id, row(&db).reviewer_id), (2, Some(1)));
    assert_eq!(names(&db), ["Ada L", "Grace H"]);

    let left = Reassigned {
        reviewer_id: None,
        ..moved
    };

    assert_eq!(refused!(&db, Order, &left), not_linked(Customer::TABLE));
}

#[test]
fn update_alone_inserts_the_order_with_the_columns_it_holds() {
    let (db, _) = stored();
    let new = Reassigned {
        id: None,
        note: "second".into(),
        customer_id: 1,
        reviewer_id: Some(1),
        customer: customer(Some(1), "ignored"),
        reviewer: None,
    };

    let order = insert::<Order>()
        .value(&new)
        .returning_one()
        .execute(&db)
        .expect("inserts");

    assert_eq!((order.customer_id, order.reviewer_id), (1, Some(1)));
    assert_eq!(names(&db), ["Ada"]);
}

#[test]
fn insert_alone_leaves_a_stored_joined_row_and_refuses_another() {
    let (db, _) = stored();
    let placed = Placed {
        id: Some(1),
        note: "second".into(),
        customer: customer(Some(1), "ignored"),
    };

    update::<Order>().one(&placed).execute(&db).expect("saves");

    let other = Placed {
        customer: customer(Some(2), "Eve"),
        ..placed.clone()
    };
    let new = Placed {
        customer: customer(None, "Eve"),
        ..placed
    };

    assert_eq!(row(&db).note, "second");
    assert_eq!(names(&db), ["Ada"]);
    assert_eq!(refused!(&db, Order, &other), not_linked(Customer::TABLE));
    assert_eq!(refused!(&db, Order, &new), no_key(Customer::TABLE));
}

#[test]
fn a_composite_key_links_the_joined_row() {
    let db = database();
    let setting = |value: &str| SettingEdit {
        stack: "web".into(),
        key: "port".into(),
        value: value.into(),
    };
    let new = |setting| NewPointer { setting };

    let ids = insert::<Pointer>()
        .values(&[new(Some(setting("80"))), new(None)])
        .execute(&db)
        .expect("inserts");
    let read = |id: i64| {
        select::<PointerEdit>()
            .filter(|p| p.id.eq(id))
            .one()
            .execute(&db)
            .expect("reads")
    };
    let mut pointer = read(ids[0]);

    assert_eq!(pointer.setting, Some(setting("80")));
    assert_eq!(read(ids[1]).setting, None);

    pointer.setting = Some(setting("443"));
    update::<Pointer>()
        .one(&pointer)
        .execute(&db)
        .expect("saves");

    assert_eq!(read(ids[0]), pointer);

    let taken = insert::<Pointer>()
        .value(&new(pointer.setting.clone()))
        .execute(&db);

    assert!(matches!(taken, Err(MemoryError::DuplicateKey(table)) if table == Setting::TABLE));

    pointer.key = Some("host".into());

    assert_eq!(refused!(&db, Pointer, &pointer), not_linked(Setting::TABLE));
}

#[test]
fn a_table_joined_to_itself_is_written_twice() {
    let db = database();
    let above = |id, name: &str| Above {
        id,
        name: name.into(),
    };
    let new = CategoryEdit {
        id: None,
        name: "tools".into(),
        parent: Some(above(None, "all")),
    };

    let row = insert::<Category>()
        .value(&new)
        .returning_one()
        .execute(&db)
        .expect("inserts");

    let expected = Category {
        id: 2,
        name: "tools".into(),
        parent_id: Some(1),
    };

    assert_eq!(row, expected);

    let edited = CategoryEdit {
        id: Some(2),
        name: "saws".into(),
        parent: Some(above(Some(1), "everything")),
    };

    update::<Category>()
        .one(&edited)
        .execute(&db)
        .expect("saves");

    let read = select::<CategoryEdit>()
        .filter(|c| c.id.eq(2))
        .one()
        .execute(&db)
        .expect("reads");

    assert_eq!(read, edited);
}

#[test]
fn a_joined_row_of_any_type_is_written() {
    let db = database();
    let mut order = AnyOrder {
        id: None,
        note: "first".into(),
        customer: customer(None, "Ada"),
    };

    let id = insert::<Order>()
        .value(&order)
        .execute(&db)
        .expect("inserts");

    order.id = Some(id);
    order.customer = customer(Some(1), "Ada L");
    update::<Order>().one(&order).execute(&db).expect("saves");

    assert_eq!(names(&db), ["Ada L"]);
}
