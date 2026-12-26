//! Orders that refer to customers, and the models that write both.

#![allow(dead_code, reason = "each test binary uses a part of it")]

use rupa::core::model::Part;
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

/// A city, two joins away from an order.
#[derive(Entity)]
#[entity(table = "cities", insert)]
pub struct City {
    #[id(generated)]
    pub id: i64,
    pub name: String,
}

/// A customer, whose key the database generates.
#[derive(Entity)]
#[entity(table = "customers", insert)]
pub struct Customer {
    #[id(generated)]
    pub id: i64,
    pub name: String,
    #[column(references = City)]
    pub city_id: Option<i64>,
}

/// An order: it always has a customer, and may have a reviewer.
#[derive(Debug, PartialEq, Entity)]
#[entity(table = "orders", insert)]
pub struct Order {
    #[id(generated)]
    pub id: i64,
    pub note: String,
    #[column(references = Customer)]
    pub customer_id: i64,
    #[column(name = "reviewed_by", references = Customer)]
    pub reviewer_id: Option<i64>,
    #[column(references = Line, relation = main)]
    pub main_id: Option<i64>,
}

/// A line of an order.
#[derive(Debug, PartialEq, Entity)]
#[entity(table = "lines", insert, delete)]
pub struct Line {
    #[id(generated)]
    pub id: i64,
    #[column(references = Order)]
    pub order_id: i64,
    pub sku: String,
}

/// A step of an order, keyed by what the application supplies.
#[derive(Entity)]
#[entity(table = "steps", insert, delete)]
pub struct Step {
    #[id]
    pub code: String,
    pub title: String,
    #[column(references = Order)]
    pub order_id: i64,
    #[column(references = Customer, relation = owner)]
    pub owner_id: i64,
}

/// A setting, keyed by its stack and its own key.
#[derive(Entity)]
#[entity(table = "settings", insert)]
pub struct Setting {
    #[id]
    pub stack: String,
    #[id]
    pub key: String,
    pub value: String,
}

/// A row that may refer to a setting, by both parts of its key.
#[derive(Debug, PartialEq, Entity)]
#[entity(
    table = "links",
    insert,
    foreign_key(fields = (stack, key), references = Setting, relation = setting)
)]
pub struct Pointer {
    #[id(generated)]
    pub id: i64,
    pub stack: Option<String>,
    pub key: Option<String>,
}

/// A category under another one.
#[derive(Debug, PartialEq, Entity)]
#[entity(table = "categories", insert)]
pub struct Category {
    #[id(generated)]
    pub id: i64,
    pub name: String,
    #[column(references = Category, relation = parent)]
    pub parent_id: Option<i64>,
}

/// A city that is written.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = City, insert, update)]
pub struct CityEdit {
    #[id]
    pub id: Option<i64>,
    pub name: String,
}

/// A customer that is written with its city.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Customer, insert, update)]
pub struct CustomerEdit {
    #[id]
    pub id: Option<i64>,
    pub name: String,
    #[left_join(insert, update)]
    pub city: Option<CityEdit>,
}

/// An order written with both rows it joins.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
pub struct OrderEdit {
    #[id]
    pub id: Option<i64>,
    pub note: String,
    #[inner_join(via = Order::customer, insert, update)]
    pub customer: CustomerEdit,
    #[left_join(insert, update, via = Order::reviewer)]
    pub reviewer: Option<CustomerEdit>,
}

/// An order that holds which customer and reviewer it refers to, and changes
/// them.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
pub struct Reassigned {
    #[id]
    pub id: Option<i64>,
    pub note: String,
    pub customer_id: i64,
    pub reviewer_id: Option<i64>,
    #[inner_join(via = Order::customer, update)]
    pub customer: CustomerEdit,
    #[left_join(via = Order::reviewer, update)]
    pub reviewer: Option<CustomerEdit>,
}

/// An order whose customer is written with a new order only.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
pub struct Placed {
    #[id]
    pub id: Option<i64>,
    pub note: String,
    #[inner_join(via = Order::customer, insert)]
    pub customer: CustomerEdit,
}

/// A line, saved under its order or joined to it.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Line, insert(parent = order_id), update)]
pub struct LineEdit {
    #[id]
    pub id: Option<i64>,
    pub sku: String,
}

/// A step with its owner, saved under its order.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Step, insert(parent = order_id), update)]
pub struct StepEdit {
    #[id]
    pub code: String,
    pub title: String,
    #[inner_join(insert, update)]
    pub owner: CustomerEdit,
}

/// An order with a joined customer, a joined line and lists.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
pub struct Whole {
    #[id]
    pub id: Option<i64>,
    pub note: String,
    pub main_id: Option<i64>,
    #[inner_join(via = Order::customer, insert, update)]
    pub customer: CustomerEdit,
    #[left_join(via = Order::main, update)]
    pub main: Option<LineEdit>,
    #[loaded(via = Line::order, insert, update, delete)]
    pub lines: Vec<LineEdit>,
    #[loaded(insert, update, delete)]
    pub steps: Vec<StepEdit>,
}

/// A setting that is written.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Setting, insert, update)]
pub struct SettingEdit {
    #[id]
    pub stack: String,
    #[id]
    pub key: String,
    pub value: String,
}

/// A new pointer with its setting.
#[derive(Model)]
#[model(entity = Pointer, insert)]
pub struct NewPointer {
    #[left_join(insert)]
    pub setting: Option<SettingEdit>,
}

/// A pointer that moves between settings and changes the one it refers to.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Pointer, update)]
pub struct PointerEdit {
    #[id]
    pub id: i64,
    pub stack: Option<String>,
    pub key: Option<String>,
    #[left_join(update)]
    pub setting: Option<SettingEdit>,
}

/// A category that others are under.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Category, insert, update)]
pub struct Above {
    #[id]
    pub id: Option<i64>,
    pub name: String,
}

/// A category with the one above it.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Category, insert, update)]
pub struct CategoryEdit {
    #[id]
    pub id: Option<i64>,
    pub name: String,
    #[left_join(via = Category::parent, insert, update)]
    pub parent: Option<Above>,
}

/// An order whose customer is a type of the caller's choice.
#[derive(Debug, Clone, Model)]
#[model(entity = Order, insert, update)]
pub struct AnyOrder<C: Part<Base = Customer>> {
    #[id]
    pub id: Option<i64>,
    pub note: String,
    #[inner_join(via = Order::customer, insert, update)]
    pub customer: C,
}

pub fn database() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<City>();
    db.register::<Customer>();
    db.register::<Order>();
    db.register::<Line>();
    db.register::<Step>();
    db.register::<Setting>();
    db.register::<Pointer>();
    db.register::<Category>();

    db
}

/// The names of the stored customers, oldest first.
pub fn names(db: &MemoryDb) -> Vec<String> {
    select::<Customer>()
        .order_by(Customer::ID.asc())
        .all()
        .execute(db)
        .expect("reads")
        .into_iter()
        .map(|customer| customer.name)
        .collect()
}

pub fn customer(id: Option<i64>, name: &str) -> CustomerEdit {
    CustomerEdit {
        id,
        name: name.into(),
        city: None,
    }
}

/// An order of a customer in a city, without a reviewer.
pub fn order() -> OrderEdit {
    OrderEdit {
        id: None,
        note: "first".into(),
        customer: CustomerEdit {
            city: Some(CityEdit {
                id: None,
                name: "Lund".into(),
            }),
            ..customer(None, "Ada")
        },
        reviewer: None,
    }
}

/// A database holding [`order`], and the order as it is stored.
pub fn stored() -> (MemoryDb, OrderEdit) {
    let db = database();

    insert::<Order>()
        .values(&order())
        .execute(&db)
        .expect("inserts");

    let stored = load(&db);

    (db, stored)
}

/// The one stored order, with the rows it joins.
pub fn load(db: &MemoryDb) -> OrderEdit {
    select::<OrderEdit>()
        .one()
        .execute(db)
        .expect("the one order")
}

/// The one stored order.
pub fn row(db: &MemoryDb) -> Order {
    select::<Order>().one().execute(db).expect("the one order")
}

/// Why saving `$model`, a row of `$entity`, is refused.
#[allow(unused_macros, reason = "each test binary uses a part of it")]
macro_rules! refused {
    ($db:expr, $entity:ty, $model:expr) => {
        match rupa::prelude::update::<$entity>()
            .values($model)
            .execute($db)
        {
            Err(rupa_driver_memory::MemoryError::Result(
                rupa::core::error::ResultError::Write(error),
            )) => error,
            result => panic!("expected a write error, got {result:?}"),
        }
    };
}

#[allow(unused_imports, reason = "each test binary uses a part of it")]
pub(crate) use refused;
