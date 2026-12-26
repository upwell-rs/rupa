//! `insert()` and `update()` take their entity from the value or values they
//! are given, also where a finisher or `execute` follows at once.

use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

/// An order, whose key the database generates.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", insert, update)]
pub struct Order {
    #[id(generated)]
    pub id: i64,
    pub note: String,
}

/// A line of an order.
#[derive(Entity)]
#[entity(table = "lines", insert, delete, update_columns)]
pub struct Line {
    #[id(generated)]
    pub id: i64,
    #[column(references = Order)]
    pub order_id: i64,
    pub sku: String,
}

/// An order to be, borrowing what it writes.
#[derive(Insertable)]
#[insertable(entity = Order)]
pub struct NewOrder<'a> {
    note: &'a str,
}

/// A change to an order.
#[derive(Updatable)]
#[updatable(entity = Order)]
pub struct Renote<'a> {
    #[id]
    id: i64,
    note: Option<&'a str>,
}

/// A line, saved under its order.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Line, insert(parent = order_id), update)]
pub struct LineEdit {
    #[id]
    id: Option<i64>,
    sku: String,
}

/// An order with its lines.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
pub struct OrderEdit {
    #[id]
    id: Option<i64>,
    note: String,
    #[loaded(insert, update, delete)]
    lines: Vec<LineEdit>,
}

fn database() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Order>();
    db.register::<Line>();

    db
}

fn notes(db: &MemoryDb) -> Vec<String> {
    select::<Order>()
        .order_by(Order::ID.asc())
        .all()
        .execute(db)
        .expect("reads")
        .into_iter()
        .map(|order| order.note)
        .collect()
}

fn order(id: i64, note: &str) -> Order {
    Order {
        id,
        note: note.into(),
    }
}

fn edit(id: Option<i64>, note: &str) -> OrderEdit {
    OrderEdit {
        id,
        note: note.into(),
        lines: vec![LineEdit {
            id: None,
            sku: "bolt".into(),
        }],
    }
}

#[test]
fn an_insert_takes_the_entity_of_an_entity() {
    let db = database();
    let orders = vec![order(0, "a"), order(0, "b")];
    let id = insert().values(&orders[0]).returning_id().execute(&db);
    let ids = insert().values(&orders).returning_id().execute(&db);
    let model = insert().values(&orders[0]).returning_model().execute(&db);
    let models = insert().values(&orders).returning_model().execute(&db);
    let array = insert().values(&[order(0, "c")]).returning_id();
    let slice = insert().values(&orders[1..]).returning_id();
    let iterator = insert().values(orders.iter().rev()).returning_model();

    assert_eq!(id.expect("inserts"), 1);
    assert_eq!(ids.expect("inserts"), [2, 3]);
    assert_eq!(model.expect("inserts"), order(4, "a"));
    assert_eq!(models.expect("inserts"), [order(5, "a"), order(6, "b")]);
    assert_eq!(array.execute(&db).expect("inserts"), [7]);
    assert_eq!(slice.execute(&db).expect("inserts"), [8]);
    assert_eq!(
        iterator.execute(&db).expect("inserts"),
        [order(9, "b"), order(10, "a")]
    );
}

#[test]
fn an_insert_takes_the_entity_of_an_input_struct() {
    let db = database();
    let new = vec![NewOrder { note: "a" }, NewOrder { note: "b" }];
    let id = insert().values(&new[0]).returning_id().execute(&db);
    let ids = insert().values(&new).returning_id().execute(&db);
    let array = insert().values(&[NewOrder { note: "c" }]).returning_id();
    let slice = insert().values(&new[1..]).affected().execute(&db);
    let iterator = insert().values(new.iter()).returning_all().execute(&db);

    assert_eq!(id.expect("inserts"), 1);
    assert_eq!(ids.expect("inserts"), [2, 3]);
    assert_eq!(slice.expect("inserts"), 1);
    assert_eq!(iterator.expect("inserts").len(), 2);
    assert_eq!(array.execute(&db).expect("inserts"), [7]);
}

#[test]
fn an_insert_takes_the_entity_of_a_model_with_nested_rows() {
    let db = database();
    let orders = vec![edit(None, "a"), edit(None, "b")];
    let id = insert().values(&orders[0]).execute(&db);
    let ids = insert().values(&orders).execute(&db);
    let named = insert().values(&orders[0]).returning_id().execute(&db);
    let model = insert().values(&orders[1]).returning_model().execute(&db);
    let models = insert().values(&orders).returning_model().execute(&db);
    let array = insert().values(&[edit(None, "c")]).execute(&db);
    let slice = insert().values(&orders[1..]).returning_id().execute(&db);
    let iterator = insert().values(orders.iter()).affected().execute(&db);

    assert_eq!(id.expect("inserts"), 1);
    assert_eq!(ids.expect("inserts"), [2, 3]);
    assert_eq!(named.expect("inserts"), 4);
    assert_eq!(model.expect("inserts").id, Some(5));
    assert_eq!(models.expect("inserts")[1].lines[0].id, Some(7));
    assert_eq!(array.expect("inserts"), [8]);
    assert_eq!(slice.expect("inserts"), [9]);
    assert_eq!(iterator.expect("inserts"), 2);
}

#[test]
fn an_update_takes_the_entity_of_its_shapes() {
    let db = database();
    let changed = vec![order(1, "x"), order(2, "y")];

    insert()
        .values(&[order(0, "a"), order(0, "b")])
        .affected()
        .execute(&db)
        .expect("inserts");

    let one = update().values(&changed[0]).affected().execute(&db);
    let several = update().values(&changed).execute(&db);
    let slice = update().values(&changed[1..]).execute(&db);

    assert_eq!(one.expect("updates"), 1);
    assert_eq!(several.expect("updates"), 2);
    assert_eq!(slice.expect("updates"), 1);
    assert_eq!(notes(&db), ["x", "y"]);

    let patches = [
        Renote {
            id: 2,
            note: Some("z"),
        },
        Renote { id: 1, note: None },
    ];
    let one = update().values(&patches[0]).affected().execute(&db);
    let several = update().values(&patches).execute(&db);
    let iterator = update().values(patches.iter()).execute(&db);

    assert_eq!(one.expect("updates"), 1);
    assert_eq!(several.expect("updates"), 2);
    assert_eq!(iterator.expect("updates"), 2);
    assert_eq!(notes(&db), ["x", "z"]);
}

#[test]
fn an_update_takes_the_entity_of_models_with_nested_rows() {
    let db = database();
    let mut orders = insert()
        .values(&[edit(None, "a"), edit(None, "b")])
        .returning_model()
        .execute(&db)
        .expect("inserts");

    orders[0].note = "x".into();
    orders[1].lines.clear();

    update().values(&orders[0]).execute(&db).expect("updates");
    update().values(&orders).execute(&db).expect("updates");
    update().values(&orders[1..]).execute(&db).expect("updates");

    let saved = update().values(orders.iter()).returning_model();

    assert_eq!(saved.execute(&db).expect("updates"), orders);
    assert_eq!(notes(&db), ["x", "b"]);
}
