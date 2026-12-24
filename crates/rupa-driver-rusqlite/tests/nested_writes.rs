//! A model with nested rows written on a sync SQLite connection in memory;
//! the conformance suite covers the same writes on async executors.

#[path = "common/database.rs"]
mod database;

use database::database;
use rupa::prelude::*;
use rupa::{ConstraintKind, ErrorKind, ExecError};
use rupa_conformance::nested_fixture::{Consignment, ConsignmentItem, PackedConsignment};
use rupa_driver_rusqlite::SqliteExecutor;

fn count<E: Entity>(exec: &SqliteExecutor) -> usize {
    select::<E>().all().execute(exec).expect("reads").len()
}

#[test]
fn a_nested_insert_returns_its_row_with_generated_values() {
    let exec = database();
    let expected = Consignment {
        id: 1,
        label: "a".into(),
        revision: 7,
    };

    let row = insert::<Consignment>()
        .value(&PackedConsignment::new("a", &["pen", "ink"]))
        .returning_one()
        .execute(&exec)
        .expect("inserts");

    assert_eq!(row, expected);
    assert_eq!(
        get::<Consignment>(&1).execute(&exec).expect("reads"),
        Some(row)
    );
    assert_eq!(count::<ConsignmentItem>(&exec), 2);
}

#[test]
fn a_zero_id_is_stored_and_given_back() {
    let exec = database();
    let zero = PackedConsignment {
        id: Some(0),
        ..PackedConsignment::new("a", &["pen"])
    };

    let id = insert::<Consignment>()
        .value(&zero)
        .execute(&exec)
        .expect("inserts");

    let items = select::<ConsignmentItem>()
        .all()
        .execute(&exec)
        .expect("reads");

    assert_eq!(id, 0);
    assert_eq!(items[0].consignment_id, 0);
    assert_eq!(count::<Consignment>(&exec), 1);
}

#[test]
fn nested_models_give_their_ids_and_an_update_writes_nested_rows() {
    let exec = database();
    let edited = PackedConsignment {
        id: Some(2),
        ..PackedConsignment::new("c", &["cup"])
    };

    let ids = insert::<Consignment>()
        .values(&[
            PackedConsignment::new("a", &["pen"]),
            PackedConsignment::new("b", &[]),
        ])
        .execute(&exec)
        .expect("inserts");

    update::<Consignment>()
        .one(&edited)
        .execute(&exec)
        .expect("updates");

    let label = get::<Consignment>(&2).execute(&exec).expect("reads");

    assert_eq!(ids, [1, 2]);
    assert_eq!(label.expect("stored").label, "c");
    assert_eq!(count::<ConsignmentItem>(&exec), 2);
}

#[test]
fn a_nested_row_that_fails_keeps_nothing() {
    let exec = database();
    let edited = PackedConsignment {
        id: Some(1),
        ..PackedConsignment::new("b", &["ink"])
    };

    insert::<Consignment>()
        .value(&PackedConsignment::new("a", &["pen"]))
        .execute(&exec)
        .expect("inserts");

    let failed = update::<Consignment>().one(&edited).execute(&exec);
    let consignment = get::<Consignment>(&1).execute(&exec).expect("reads");

    assert_eq!(
        failed.expect_err("a duplicate item").kind(),
        ErrorKind::Constraint(ConstraintKind::Unique)
    );
    assert_eq!(consignment.expect("stored").label, "a");
    assert_eq!(count::<ConsignmentItem>(&exec), 1);
}
