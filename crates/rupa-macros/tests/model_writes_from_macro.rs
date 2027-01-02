//! A model that writes, declared by a `macro_rules!` macro that is given its
//! types and the write options of its list or joined row: what the derive generates does
//! not take its hygiene from them.

use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

/// An order, whose key the database generates.
#[derive(Entity)]
#[entity(table = "orders", insert)]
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

/// A line, saved under its order.
#[derive(Model)]
#[model(entity = Line, insert(parent = order_id), update)]
pub struct LineEdit {
    #[id]
    pub id: Option<i64>,
    pub sku: String,
}

macro_rules! order_edit {
    ($name:ident, $key:tt, $($option:ident),+) => {
        /// An order that writes its lines with the options given to the macro.
        #[derive(Model)]
        #[model(entity = Order, insert, update)]
        pub struct $name {
            #[id]
            pub id: Option<$key>,
            pub note: String,
            #[loaded($($option),+)]
            pub lines: Vec<LineEdit>,
        }
    };
}

macro_rules! line_by_key {
    ($name:ident, $key:tt) => {
        /// A line whose key type is given to the macro.
        #[derive(Model)]
        #[model(entity = Line, update)]
        pub struct $name {
            #[id]
            pub id: $key,
            pub sku: String,
        }
    };
}

macro_rules! line_with_order {
    ($name:ident, $join:ident, $order:ty, $($option:ident),+) => {
        /// A line that writes its order with the options given to the macro.
        #[derive(Model)]
        #[model(entity = Line, insert, update)]
        pub struct $name {
            #[id]
            pub id: Option<i64>,
            pub sku: String,
            #[$join($($option),+)]
            pub order: $order,
        }
    };
}

/// An order of its own.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct OrderNote {
    #[id]
    pub id: Option<i64>,
    pub note: String,
}

line_with_order!(Joining, inner_join, OrderNote, insert, update);
line_with_order!(Placing, inner_join, OrderNote, insert);
line_by_key!(Renaming, i64);
order_edit!(Saving, i64, insert, update, delete);
order_edit!(Adding, i64, insert);
order_edit!(Editing, i64, update);

fn database() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Order>();
    db.register::<Line>();

    db
}

fn lines(db: &MemoryDb) -> Vec<String> {
    select::<Line>()
        .order_by(Line::ID.asc())
        .all()
        .execute(db)
        .expect("reads")
        .into_iter()
        .map(|line| line.sku)
        .collect()
}

fn line(id: Option<i64>, sku: &str) -> LineEdit {
    LineEdit {
        id,
        sku: sku.into(),
    }
}

#[test]
fn write_options_given_to_a_macro_write_the_rows() {
    let db = database();
    let new = Saving {
        id: None,
        note: "first".into(),
        lines: vec![line(None, "bolt")],
    };
    let id = insert::<Order>()
        .values(&new)
        .execute(&db)
        .expect("inserts");

    let adding = Adding {
        id: Some(id),
        note: "second".into(),
        lines: vec![line(None, "nut")],
    };

    update::<Order>()
        .values(&adding)
        .execute(&db)
        .expect("adds");

    let editing = Editing {
        id: Some(id),
        note: "third".into(),
        lines: vec![line(Some(1), "screw")],
    };

    update::<Order>()
        .values(&editing)
        .execute(&db)
        .expect("edits");

    assert_eq!(lines(&db), ["screw", "nut"]);

    let saving = Saving {
        id: Some(id),
        lines: vec![line(Some(2), "washer")],
        ..new
    };

    update::<Order>()
        .values(&saving)
        .execute(&db)
        .expect("saves");

    assert_eq!(lines(&db), ["washer"]);

    let renaming = Renaming {
        id: 2,
        sku: "nail".into(),
    };

    update::<Line>()
        .values(&renaming)
        .affected()
        .execute(&db)
        .expect("renames");

    assert_eq!(lines(&db), ["nail"]);
}

#[test]
fn write_options_given_to_a_macro_write_the_joined_row() {
    let db = database();
    let order = |id, note: &str| OrderNote {
        id,
        note: note.into(),
    };
    let placing = Placing {
        id: None,
        sku: "bolt".into(),
        order: order(None, "first"),
    };

    insert::<Line>()
        .values(&placing)
        .execute(&db)
        .expect("inserts");

    let joining = Joining {
        id: Some(1),
        sku: "nut".into(),
        order: order(Some(1), "second"),
    };

    update::<Line>()
        .values(&joining)
        .execute(&db)
        .expect("saves");

    let stored = select::<Order>().one().execute(&db).expect("one order");

    assert_eq!(stored.note, "second");
    assert_eq!(lines(&db), ["nut"]);
}
