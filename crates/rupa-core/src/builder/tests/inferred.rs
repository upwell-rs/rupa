//! The entity of a write is inferred from its value or values, also where a
//! finisher or `execute` follows at once.

use super::super::{insert, update};
use super::fixtures::{Gift, Refused};
use super::support::conn;
use crate::dialect::DialectId;
use crate::exec::Execute;
use crate::exec::graph::tests::{lines, order};

#[test]
fn an_insert_infers_its_entity() {
    let conn = conn(DialectId::Sqlite);
    let gifts = vec![Gift, Gift];
    let one = insert().values(&Gift).returning_id().execute(&conn);
    let listed = insert().values(&gifts).returning_id().execute(&conn);
    let array = insert().values(&[Gift, Gift]).returning_id().execute(&conn);
    let slice = insert().values(&gifts[..1]).returning_id().execute(&conn);
    let iterator = insert().values(gifts.iter().skip(1));

    assert_eq!(one.expect("inserts"), 7);
    assert_eq!(listed.expect("inserts"), [7, 7]);
    assert_eq!(array.expect("inserts"), [7, 7]);
    assert_eq!(slice.expect("inserts"), [7]);
    assert_eq!(iterator.affected().execute(&conn).expect("inserts"), 1);
}

#[test]
fn an_insert_of_nested_models_infers_its_entity() {
    let conn = conn(DialectId::Sqlite);
    let orders = vec![order(None, lines(1)), order(None, lines(0))];
    let one = insert().values(&orders[0]).execute(&conn);
    let several = insert().values(&orders).execute(&conn);
    let iterator = insert().values(orders.iter()).returning_id().execute(&conn);
    let counted = insert().values(&orders[..]).affected().execute(&conn);

    assert_eq!(one.expect("inserts"), 7);
    assert_eq!(several.expect("inserts"), [7, 7]);
    assert_eq!(iterator.expect("inserts"), [7, 7]);
    assert_eq!(counted.expect("inserts"), 2);
}

#[test]
fn an_update_infers_its_entity() {
    let conn = conn(DialectId::Sqlite);
    let orders = vec![order(Some(7), lines(0)), order(Some(8), lines(0))];

    update().values(&orders[0]).execute(&conn).expect("updates");
    update().values(&orders).execute(&conn).expect("updates");

    let refused = update().values(&Refused).affected().execute(&conn);
    let several = update().values(&[Refused, Refused]).execute(&conn);

    assert!(refused.is_err());
    assert!(several.is_err());
    assert_eq!(conn.sent().len(), 5, "a refused key sends nothing");
}
