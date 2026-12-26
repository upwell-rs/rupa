//! What updates give for shapes and for models with nested rows.

use super::super::update;
use super::fixtures::{Notes, Refused};
use super::support::{execute, refused};
use crate::dialect::DialectId;
use crate::entity::Relation;
use crate::error::{ResultError, WriteError};
use crate::exec::graph::tests::{Orders, lines, order};

#[test]
fn an_updated_nested_model_updates_its_row() {
    let ((), sent) = execute(DialectId::Sqlite, || {
        update::<Orders>().values(&order(Some(7), lines(0)))
    });

    assert_eq!(sent, ["UPDATE orders"]);
}

#[test]
fn a_nested_model_without_a_key_is_refused() {
    let write = update::<Orders>().values(&order(None, lines(0)));

    assert!(matches!(
        refused(write),
        ResultError::Write(WriteError::NoKey { table }) if table == Orders::TABLE
    ));
}

#[test]
fn several_nested_models_update_their_rows_in_one_transaction() {
    let orders = [order(Some(7), lines(0)), order(Some(8), lines(0))];

    let ((), sent) = execute(DialectId::Sqlite, || update::<Orders>().values(&orders));

    assert_eq!(sent, ["BEGIN", "UPDATE orders", "UPDATE orders", "COMMIT"]);
}

#[test]
fn several_shapes_update_their_rows_in_one_transaction_and_count_them() {
    let (matched, sent) = execute(DialectId::MySql, || {
        update::<Orders>().values(&[Notes(1), Notes(1)])
    });

    assert_eq!(matched, 2);
    assert_eq!(sent, ["BEGIN", "UPDATE orders", "UPDATE orders", "COMMIT"]);

    let (matched, sent) = execute(DialectId::MySql, || {
        update::<Orders>().values(&[] as &[Notes])
    });

    assert_eq!((matched, sent), (0, Vec::new()));
}

#[test]
fn a_refused_key_among_several_sends_nothing() {
    let shapes = update::<Orders>().values([&Refused, &Refused]);
    let orders = [order(Some(7), lines(0)), order(None, lines(0))];
    let models = update::<Orders>().values(&orders);

    for refusal in [refused(shapes), refused(models)] {
        assert!(matches!(
            refusal,
            ResultError::Write(WriteError::NoKey { table }) if table == Orders::TABLE
        ));
    }
}
