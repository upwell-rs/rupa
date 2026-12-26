//! Models that write the rows they join and `#[loaded]` lists together, on the
//! memory backend.

#[path = "support/joined_models.rs"]
mod joined_models;

use joined_models::{
    CustomerEdit, Line, LineEdit, Order, StepEdit, Whole, customer, database, names,
};
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

fn line(id: Option<i64>, sku: &str) -> LineEdit {
    LineEdit {
        id,
        sku: sku.into(),
    }
}

fn step(code: &str, owner: CustomerEdit) -> StepEdit {
    StepEdit {
        code: code.into(),
        title: "by hand".into(),
        owner,
    }
}

fn load(db: &MemoryDb) -> Whole {
    select::<Whole>().one().execute(db).expect("the one order")
}

fn skus(db: &MemoryDb) -> Vec<String> {
    select::<Line>()
        .order_by(Line::ID.asc())
        .all()
        .execute(db)
        .expect("reads")
        .into_iter()
        .map(|line| line.sku)
        .collect()
}

/// A database with an order of two lines and a step, and the order as it is
/// stored.
fn stored() -> (MemoryDb, Whole) {
    let db = database();
    let new = Whole {
        id: None,
        note: "first".into(),
        main_id: None,
        customer: customer(None, "Ada"),
        main: None,
        lines: vec![line(None, "bolt"), line(None, "nut")],
        steps: vec![step("pack", customer(None, "Grace"))],
    };

    insert::<Order>()
        .values(&new)
        .execute(&db)
        .expect("inserts");

    let stored = load(&db);

    (db, stored)
}

#[test]
fn joined_rows_and_lists_are_inserted_together() {
    let (db, whole) = stored();

    assert_eq!(whole.customer.id, Some(1));
    assert_eq!(whole.steps[0].owner.id, Some(2));
    assert_eq!(skus(&db), ["bolt", "nut"]);
}

#[test]
fn a_save_keeps_a_joined_row_that_its_list_lacks() {
    let (db, mut whole) = stored();
    whole.main_id = Some(1);
    whole.main = Some(line(Some(1), "screw"));
    whole.lines = vec![line(Some(2), "washer")];

    update::<Order>()
        .values(&whole)
        .execute(&db)
        .expect("saves");

    assert_eq!(skus(&db), ["screw", "washer"]);
}

#[test]
fn listed_rows_write_the_rows_they_join() {
    let (db, mut whole) = stored();
    whole.steps[0].owner.name = "Grace H".into();
    whole.steps.push(step("ship", customer(None, "Edsger")));

    update::<Order>()
        .values(&whole)
        .execute(&db)
        .expect("saves");

    assert_eq!(names(&db), ["Ada", "Grace H", "Edsger"]);
    assert_eq!(load(&db).steps[1].owner.id, Some(3));
}

#[test]
fn a_row_held_by_a_join_and_a_list_is_saved_as_the_list_has_it() {
    let (db, mut whole) = stored();
    whole.main_id = Some(1);
    whole.main = Some(line(Some(1), "joined"));
    whole.lines[0].sku = "listed".into();

    update::<Order>()
        .values(&whole)
        .execute(&db)
        .expect("saves");

    assert_eq!(skus(&db), ["listed", "nut"]);
}
