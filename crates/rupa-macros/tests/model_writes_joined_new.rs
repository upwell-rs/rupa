//! Joined rows without a key on an update: `#[inner_join(insert)]` and
//! `#[left_join(insert)]` store them, and have the model's row refer to them.

#[path = "support/joined_models.rs"]
mod joined_models;

use joined_models::{
    Above, AnyOrder, Category, CategoryEdit, City, CityEdit, Customer, CustomerEdit, Order,
    OrderEdit, customer, database, load, names, order, refused, row, stored,
};
use rupa::core::error::WriteError;
use rupa::prelude::*;

/// An order that is only updated, with a reviewer and nothing else to set.
#[derive(Clone, Model)]
#[model(entity = Order, update)]
struct Reviewed {
    #[id]
    id: i64,
    #[left_join(via = Order::reviewer, insert, update)]
    reviewer: Option<CustomerEdit>,
}

/// An order that is only updated, whose customer may be left out.
#[derive(Model)]
#[model(entity = Order, update)]
struct Resold {
    #[id]
    id: i64,
    #[left_join(via = Order::customer, insert)]
    customer: Option<CustomerEdit>,
}

/// An order that joins its customer twice.
#[derive(Model)]
#[model(entity = Order, update)]
struct Twice {
    #[id]
    id: i64,
    #[inner_join(via = Order::customer, update)]
    stored: CustomerEdit,
    #[inner_join(via = Order::customer, insert)]
    replaced: CustomerEdit,
}

/// A note, keyed by the order it is about.
#[derive(Entity)]
#[entity(table = "remarks", insert)]
struct Remark {
    #[id]
    #[column(references = Order)]
    order_id: i64,
    text: String,
}

/// A note about a new order.
#[derive(Model)]
#[model(entity = Remark, insert)]
struct NewRemark {
    text: String,
    #[inner_join(insert)]
    order: OrderEdit,
}

#[test]
fn a_new_joined_row_is_inserted_and_referred_to() {
    let (db, mut order) = stored();
    order.reviewer = Some(customer(None, "Grace"));

    update::<Order>()
        .values(&order)
        .execute(&db)
        .expect("saves");

    assert_eq!(names(&db), ["Ada", "Grace"]);
    assert_eq!((row(&db).customer_id, row(&db).reviewer_id), (1, Some(2)));
}

#[test]
fn new_rows_replace_stored_ones_which_stay_with_their_own_joins() {
    let (db, mut order) = stored();
    order.customer = CustomerEdit {
        city: Some(CityEdit {
            id: None,
            name: "Kiruna".into(),
        }),
        ..customer(None, "Eve")
    };
    order.reviewer = Some(customer(None, "Grace"));

    update::<Order>()
        .values(&order)
        .execute(&db)
        .expect("saves");

    let cities = select::<City>().count().execute(&db).expect("counts");
    let read = load(&db);

    assert_eq!(names(&db), ["Ada", "Eve", "Grace"]);
    assert_eq!(cities, 2);
    assert_eq!((row(&db).customer_id, row(&db).reviewer_id), (2, Some(3)));
    assert_eq!(read.customer.city.expect("a city").id, Some(2));
}

#[test]
fn a_stored_joined_row_gets_a_new_row_of_its_own() {
    let (db, mut order) = stored();
    order.customer.city.as_mut().expect("a city").id = None;

    update::<Order>()
        .values(&order)
        .execute(&db)
        .expect("saves");

    let read = load(&db);

    assert_eq!(read.customer.id, Some(1));
    assert_eq!(read.customer.city.expect("a city").id, Some(2));
}

#[test]
fn an_order_with_nothing_else_to_set_must_still_exist() {
    let (db, _) = stored();
    let reviewed = Reviewed {
        id: 1,
        reviewer: Some(customer(None, "Grace")),
    };
    let missing = Reviewed {
        id: 9,
        ..reviewed.clone()
    };

    assert_eq!(
        refused!(&db, Order, &missing),
        WriteError::NotFound {
            table: Order::TABLE
        }
    );
    assert_eq!(names(&db), ["Ada"]);

    update::<Order>()
        .values(&reviewed)
        .execute(&db)
        .expect("saves");

    assert_eq!(names(&db), ["Ada", "Grace"]);
    assert_eq!(row(&db).reviewer_id, Some(2));
}

#[test]
fn none_keeps_a_reference_that_can_not_be_null() {
    let (db, _) = stored();
    let kept = Resold {
        id: 1,
        customer: None,
    };
    let resold = Resold {
        id: 1,
        customer: Some(customer(None, "Eve")),
    };

    update::<Order>().values(&kept).execute(&db).expect("saves");

    assert_eq!(row(&db).customer_id, 1);

    update::<Order>()
        .values(&resold)
        .execute(&db)
        .expect("saves");

    assert_eq!(row(&db).customer_id, 2);
}

#[test]
fn a_stored_row_joined_beside_a_new_one_by_the_same_column_is_refused() {
    let (db, _) = stored();
    let twice = Twice {
        id: 1,
        stored: customer(Some(1), "Ada L"),
        replaced: customer(None, "Eve"),
    };

    assert_eq!(
        refused!(&db, Order, &twice),
        WriteError::NotLinked {
            table: Customer::TABLE
        }
    );
    assert_eq!(names(&db), ["Ada"]);
    assert_eq!(row(&db).customer_id, 1);
}

#[test]
fn a_key_that_refers_to_a_joined_row_is_inserted_with_it() {
    let mut db = database();
    let remark = NewRemark {
        text: "fragile".into(),
        order: order(),
    };

    db.register::<Remark>();

    let id = insert::<Remark>()
        .values(&remark)
        .execute(&db)
        .expect("inserts");

    assert_eq!(id, row(&db).id);
}

#[test]
fn a_new_row_of_the_same_table_is_inserted_above_a_stored_one() {
    let db = database();
    let mut saw = CategoryEdit {
        id: None,
        name: "saws".into(),
        parent: None,
    };
    let id = insert::<Category>()
        .values(&saw)
        .execute(&db)
        .expect("inserts");

    saw.id = Some(id);
    saw.parent = Some(Above {
        id: None,
        name: "tools".into(),
    });

    update::<Category>()
        .values(&saw)
        .execute(&db)
        .expect("saves");

    let rows: Vec<_> = select::<Category>()
        .order_by(Category::ID.asc())
        .all()
        .execute(&db)
        .expect("reads")
        .into_iter()
        .map(|category| (category.name, category.parent_id))
        .collect();

    assert_eq!(rows, [("saws".into(), Some(2)), ("tools".into(), None)]);
}

#[test]
fn a_new_row_of_any_type_is_inserted() {
    let (db, _) = stored();
    let order = AnyOrder {
        id: Some(1),
        note: "second".into(),
        customer: customer(None, "Eve"),
    };

    update::<Order>()
        .values(&order)
        .execute(&db)
        .expect("saves");

    assert_eq!(names(&db), ["Ada", "Eve"]);
    assert_eq!(row(&db).customer_id, 2);
}
