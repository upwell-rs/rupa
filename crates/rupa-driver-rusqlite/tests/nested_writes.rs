//! A model with nested rows written on a sync SQLite connection in memory;
//! the conformance suite covers the same writes on async executors.

use rupa::prelude::*;
use rupa::{ConstraintKind, ErrorKind, ExecError};
use rupa_conformance::nested_fixture::{Consignment, ConsignmentItem, PackedConsignment};
use rupa_conformance::{SQLITE_ATTACH, SQLITE_DDL};
use rupa_driver_rusqlite::SqliteExecutor;

fn database() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    exec.connection()
        .execute_batch(SQLITE_ATTACH)
        .expect("attach");
    exec.connection().execute_batch(SQLITE_DDL).expect("schema");

    exec
}

fn packed(label: &'static str, items: &[&'static str]) -> PackedConsignment {
    PackedConsignment {
        id: None,
        label,
        items: items.to_vec(),
    }
}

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
        .value(&packed("a", &["pen", "ink"]))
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
fn nested_models_give_their_ids_and_an_update_writes_nested_rows() {
    let exec = database();
    let edited = PackedConsignment {
        id: Some(2),
        ..packed("c", &["cup"])
    };

    let ids = insert::<Consignment>()
        .values(&[packed("a", &["pen"]), packed("b", &[])])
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
        ..packed("b", &["ink"])
    };

    insert::<Consignment>()
        .value(&packed("a", &["pen"]))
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
