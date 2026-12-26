//! A model with nested rows written on a sync SQLite connection in memory;
//! the conformance suite covers the same writes on async executors.

#[path = "common/database.rs"]
mod database;

use database::database;
use rupa::prelude::*;
use rupa::{ConstraintKind, ErrorKind, ExecError};
use rupa_conformance::nested_fixture::{
    Consignment, ConsignmentItem, NewConsignment, PackedConsignment,
};
use rupa_driver_rusqlite::{SqliteError, SqliteExecutor};
use rupa_sql::RenderError;

fn count<E: Entity>(exec: &SqliteExecutor) -> usize {
    select::<E>().all().execute(exec).expect("reads").len()
}

/// The consignment `a` as the first insert into an empty database stores it.
fn first_consignment() -> Consignment {
    Consignment {
        id: 1,
        label: "a".into(),
        revision: 7,
    }
}

#[test]
fn a_nested_insert_returns_its_row_with_generated_values() {
    let exec = database();
    let expected = first_consignment();

    let row = insert::<Consignment>()
        .values(&PackedConsignment::new("a", &["pen", "ink"]))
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
fn an_insert_returns_its_one_row_as_an_option() {
    let new = NewConsignment { label: "a".into() };

    let flat = insert::<Consignment>()
        .values(&new)
        .returning::<Option<Consignment>>()
        .execute(&database())
        .expect("inserts");

    let nested = insert::<Consignment>()
        .values(&PackedConsignment::new("a", &["pen"]))
        .returning::<Option<Consignment>>()
        .execute(&database())
        .expect("inserts");

    assert_eq!(flat, Some(first_consignment()));
    assert_eq!(nested, Some(first_consignment()));
}

/// A statement needs a row, while a write of no model is one that did nothing.
#[test]
fn an_insert_of_no_row_is_refused_as_a_statement_and_gives_none_as_a_write() {
    let exec = database();
    let no_shapes: [NewConsignment; 0] = [];
    let no_models: [PackedConsignment; 0] = [];

    let flat = insert::<Consignment>()
        .values(&no_shapes)
        .returning::<Option<Consignment>>()
        .execute(&exec);

    let nested = insert::<Consignment>()
        .values(&no_models)
        .returning::<Option<Consignment>>()
        .execute(&exec)
        .expect("writes nothing");

    assert!(
        matches!(flat, Err(SqliteError::Render(RenderError::EmptyInsert))),
        "{flat:?}"
    );
    assert_eq!(nested, None);
    assert_eq!(count::<Consignment>(&exec), 0);
}

#[test]
fn a_zero_id_is_stored_and_given_back() {
    let exec = database();
    let zero = PackedConsignment {
        id: Some(0),
        ..PackedConsignment::new("a", &["pen"])
    };

    let id = insert::<Consignment>()
        .values(&zero)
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
        .values(&edited)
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
        .values(&PackedConsignment::new("a", &["pen"]))
        .execute(&exec)
        .expect("inserts");

    let failed = update::<Consignment>().values(&edited).execute(&exec);
    let consignment = get::<Consignment>(&1).execute(&exec).expect("reads");

    assert_eq!(
        failed.expect_err("a duplicate item").kind(),
        ErrorKind::Constraint(ConstraintKind::Unique)
    );
    assert_eq!(consignment.expect("stored").label, "a");
    assert_eq!(count::<ConsignmentItem>(&exec), 1);
}
