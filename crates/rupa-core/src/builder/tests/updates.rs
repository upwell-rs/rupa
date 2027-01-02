//! What updates give for a model with nested rows.

use super::super::update;
use super::fixtures::Refused;
use super::support::{execute, refused};
use crate::dialect::DialectId;
use crate::entity::Relation;
use crate::error::{ResultError, WriteError};
use crate::exec::graph::tests::{Orders, lines, order};
use crate::key::KeyError;

#[test]
fn an_updated_nested_model_updates_its_row() {
    let ((), sent) = execute(DialectId::Sqlite, || {
        update::<Orders>().one(&order(Some(7), lines(0)))
    });

    assert_eq!(sent, ["UPDATE orders"]);
}

#[test]
fn a_nested_model_without_a_key_is_refused() {
    let write = update::<Orders>().one(&order(None, lines(0)));

    assert!(matches!(
        refused(write),
        ResultError::Write(WriteError::NoKey { table }) if table == Orders::TABLE
    ));
}

#[test]
fn a_nested_model_after_assignments_or_a_filter_is_refused() {
    let edit = order(Some(7), lines(0));
    let writes = [
        update::<Orders>().filter(false).one(&edit),
        update::<Orders>().apply(&Refused).one(&edit),
    ];

    for write in writes {
        assert!(matches!(
            refused(write),
            ResultError::Write(WriteError::Combined { table }) if table == Orders::TABLE
        ));
    }
}

#[test]
fn a_refused_key_keeps_its_error() {
    let write = update::<Orders>()
        .one(&Refused)
        .one(&order(Some(7), lines(0)));

    assert!(matches!(
        refused(write),
        ResultError::Key(KeyError::Missing)
    ));
}
