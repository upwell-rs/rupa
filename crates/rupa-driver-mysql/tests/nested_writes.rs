//! The id of a row inserted with a zero in its `AUTO_INCREMENT` key, on a
//! real MySQL 8 (Docker): MySQL generates one for it, or stores the zero
//! where the `sql_mode` says so. The conformance suite covers other writes.

mod common;

use common::Server;
use rupa::prelude::*;
use rupa_conformance::MYSQL_DDL;
use rupa_conformance::nested_fixture::{Consignment, ConsignmentItem, PackedConsignment};
use rupa_driver_mysql::MySqlExecutor;

/// Insert input for a consignment with its id.
#[derive(Insertable)]
#[insertable(entity = Consignment)]
struct NumberedConsignment {
    id: i64,
    label: String,
}

/// Inserts a consignment without an id, whose id is what `LAST_INSERT_ID()`
/// gives after it.
fn insert_earlier(exec: &MySqlExecutor) {
    let id = insert::<Consignment>()
        .value(&PackedConsignment::new("earlier", &[]))
        .execute(exec)
        .expect("inserts");

    assert_eq!(id, 1);
}

/// Inserts a consignment without items and the id zero; the id given back.
fn insert_flat_zero(exec: &MySqlExecutor) -> i64 {
    let zero = NumberedConsignment {
        id: 0,
        label: "flat".into(),
    };

    insert::<Consignment>()
        .value(&zero)
        .returning_id()
        .execute(exec)
        .expect("inserts")
}

/// Inserts a consignment with an item and the id zero; the row given back.
fn insert_nested_zero(exec: &MySqlExecutor) -> Consignment {
    let zero = PackedConsignment {
        id: Some(0),
        ..PackedConsignment::new("nested", &["pen"])
    };

    insert::<Consignment>()
        .value(&zero)
        .returning_one()
        .execute(exec)
        .expect("inserts")
}

/// The id and label of every consignment.
fn consignments(exec: &MySqlExecutor) -> Vec<(i64, String)> {
    let rows = select::<Consignment>()
        .order_by(Consignment::ID.asc())
        .all()
        .execute(exec)
        .expect("reads");

    rows.into_iter().map(|row| (row.id, row.label)).collect()
}

/// The consignment of every item.
fn item_parents(exec: &MySqlExecutor) -> Vec<i64> {
    let items = select::<ConsignmentItem>()
        .all()
        .execute(exec)
        .expect("reads");

    items.into_iter().map(|item| item.consignment_id).collect()
}

fn a_zero_key_gives_the_generated_id(exec: &MySqlExecutor) {
    exec.script(MYSQL_DDL).expect("reset schema");
    insert_earlier(exec);

    let flat = insert_flat_zero(exec);
    let nested = insert_nested_zero(exec);

    assert_eq!(flat, 2);
    assert_eq!((nested.id, nested.label.as_str()), (3, "nested"));
    assert_eq!(item_parents(exec), [3]);
    assert_eq!(
        consignments(exec),
        [
            (1, "earlier".into()),
            (2, "flat".into()),
            (3, "nested".into())
        ]
    );
}

fn a_stored_zero_key_is_never_taken_for_an_earlier_row(exec: &MySqlExecutor) {
    exec.script("SET SESSION sql_mode = CONCAT(@@sql_mode, ',NO_AUTO_VALUE_ON_ZERO')")
        .expect("zeros are stored");
    exec.script(MYSQL_DDL).expect("reset schema");
    insert_earlier(exec);

    assert_eq!(insert_flat_zero(exec), 0);
    assert_eq!(
        consignments(exec),
        [(0, "flat".into()), (1, "earlier".into())]
    );

    exec.script(MYSQL_DDL).expect("reset schema");
    insert_earlier(exec);

    let nested = insert_nested_zero(exec);

    assert_eq!((nested.id, nested.label.as_str()), (0, "nested"));
    assert_eq!(item_parents(exec), [0]);
}

#[test]
fn a_zero_key_gives_the_id_of_the_stored_row() {
    let server = Server::start();
    let exec = server.connect();

    a_zero_key_gives_the_generated_id(&exec);
    a_stored_zero_key_is_never_taken_for_an_earlier_row(&exec);
}
