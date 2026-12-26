//! What inserts give for a shape and for a model with nested rows.

use super::super::{InsertRows, InsertValue, IntoInsertable, insert};
use super::fixtures::{Gift, NewOrder, Notes};
use super::support::{execute, refused_on};
use crate::arity::Many;
use crate::capability::{CanInsert, Insertable};
use crate::dialect::DialectId;
use crate::entity::{Entity, Relation};
use crate::error::{ResultError, WriteError};
use crate::exec::graph::tests::{Events, Order, Orders, Tokens, lines, order};
use crate::exec::{InsertOf, Write};

#[test]
fn a_shape_gives_a_statement_to_go_on_with() {
    let rows: InsertRows<Orders, Gift, Many> = insert::<Orders>().values(&Gift).values(&Gift);
    let more = insert::<Orders>()
        .values(&[Gift, Gift])
        .values(&Gift)
        .values([&Gift]);

    assert_eq!(rows.insert.rows.len(), 2);
    assert_eq!(more.insert.rows.len(), 4);
}

/// Inserts any shape, as code did before nested models could be inserted.
fn add<E: Relation + CanInsert, V: Insertable<E>>(shape: &V) -> InsertRows<E, V, Many> {
    insert::<E>().values(shape).values(shape)
}

/// Inserts a model with nested rows of any entity, naming no bound on its id.
fn save<E, M>(model: &M) -> Write<E::Id, InsertOf<E, M>>
where
    E: Entity + CanInsert,
    M: InsertValue<E, Insert = Write<E::Id, InsertOf<E, M>>>,
{
    insert::<E>().values(model)
}

/// Inserts one value or several, of any kind.
fn put<N, V: IntoInsertable<Orders, N>>(values: V) -> V::Insert {
    insert().values(values)
}

#[test]
fn generic_code_takes_shapes_or_nested_models() {
    let rows = add::<Orders, _>(&Gift);
    let (id, _) = execute(DialectId::Sqlite, || {
        save::<Orders, _>(&order(None, lines(1)))
    });

    assert_eq!(rows.insert.rows.len(), 2);
    assert_eq!(id, 7);
    assert_eq!(put(&Gift).insert.rows.len(), 1);
    assert_eq!(put(&[Gift, Gift]).insert.rows.len(), 2);

    let (ids, _) = execute(DialectId::Sqlite, || put([&order(None, lines(1))]));

    assert_eq!(ids, [7]);
}

#[test]
fn a_nested_model_gives_the_id_of_its_row() {
    let (id, sent) = execute(DialectId::Sqlite, || {
        insert::<Orders>().values(&order(None, lines(1)))
    });

    assert_eq!(id, 7);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "INSERT lines", "COMMIT"]);
}

#[test]
fn nested_models_give_their_ids_in_one_transaction() {
    let orders = [order(None, lines(1)), order(None, lines(0))];

    let (ids, sent) = execute(DialectId::Sqlite, || insert::<Orders>().values(&orders));

    assert_eq!(ids, [7, 7]);
    assert_eq!(
        sent,
        [
            "BEGIN",
            "INSERT orders",
            "INSERT lines",
            "INSERT orders",
            "COMMIT"
        ]
    );
}

#[test]
fn no_nested_models_send_nothing() {
    let none: [Order; 0] = [];

    let (ids, sent) = execute(DialectId::MySql, || insert::<Orders>().values(&none));
    let (count, counted) = execute(DialectId::MySql, || {
        insert::<Orders>().values(&none).affected()
    });

    assert_eq!((ids, count), (Vec::new(), 0));
    assert_eq!((sent, counted), (Vec::new(), Vec::new()));
}

#[test]
fn a_nested_insert_counts_its_own_rows_and_reads_nothing_it_does_not_need() {
    let orders = [order(None, lines(0)), order(None, lines(0))];

    let (count, sent) = execute(DialectId::MySql, || {
        insert::<Orders>().values(&orders).affected()
    });

    assert_eq!(count, 2);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "INSERT orders", "COMMIT"]);
}

#[test]
fn a_shape_gives_back_a_generated_id_on_every_dialect() {
    let (id, sent) = execute(DialectId::Sqlite, || {
        insert::<Orders>().values(&Gift).returning_id()
    });

    assert_eq!((id, sent), (7, vec!["INSERT orders".to_owned()]));

    let (id, sent) = execute(DialectId::MySql, || {
        insert::<Orders>().values(&Gift).returning_id()
    });

    assert_eq!(id, 7);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "SELECT", "COMMIT"]);
}

#[test]
fn a_shape_gives_back_a_supplied_id_without_reading_it() {
    let (id, sent) = execute(DialectId::MySql, || {
        insert::<Orders>().values(&NewOrder(Some(3))).returning_id()
    });

    assert_eq!((id, sent), (3, vec!["INSERT orders".to_owned()]));
}

#[test]
fn mysql_gives_back_the_id_it_generates_for_a_zero() {
    let (id, sent) = execute(DialectId::MySql, || {
        insert::<Orders>().values(&NewOrder(Some(0))).returning_id()
    });

    assert_eq!(id, 7);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "SELECT", "COMMIT"]);
}

#[test]
fn mysql_refuses_the_id_of_a_generated_key_that_is_no_identity() {
    let id = insert::<Tokens>().values(&Tokens).returning_id();
    let model = insert::<Tokens>().values(&Tokens).returning_model();
    let refusals = [
        refused_on(DialectId::MySql, id),
        refused_on(DialectId::MySql, model),
    ];

    for refusal in refusals {
        assert!(matches!(
            refusal,
            ResultError::Write(WriteError::KeyNotReturned { table }) if table == Tokens::TABLE
        ));
    }
}

#[test]
#[should_panic(expected = "expected a table with a key")]
fn the_id_of_a_row_of_an_entity_without_a_key_is_a_bug() {
    let _ = insert::<Events>().values(&Notes(1)).returning_id();
}

#[test]
fn several_shapes_give_their_ids_in_order_on_every_dialect() {
    let orders = [NewOrder(Some(3)), NewOrder(Some(0)), NewOrder(Some(1))];
    let write = || insert::<Orders>().values(&orders).returning_id();

    let (ids, sent) = execute(DialectId::MySql, write);

    assert_eq!(ids, [3, 7, 1]);
    assert_eq!(
        sent,
        [
            "BEGIN",
            "INSERT orders",
            "INSERT orders",
            "SELECT",
            "INSERT orders",
            "COMMIT"
        ]
    );
}

#[test]
fn a_list_of_one_gives_a_list_and_an_empty_one_sends_nothing() {
    let (one, sent) = execute(DialectId::Sqlite, || {
        insert::<Orders>().values(&[Gift]).returning_id()
    });
    let (none, unsent) = execute(DialectId::MySql, || {
        insert::<Orders>().values(&[] as &[Gift]).returning_id()
    });

    assert_eq!((one, sent), (vec![7], vec!["INSERT orders".to_owned()]));
    assert_eq!((none, unsent), (Vec::new(), Vec::new()));
}

#[test]
fn a_finisher_of_nested_models_gives_their_ids_too() {
    let orders = [order(None, lines(1)), order(None, lines(1))];
    let (id, _) = execute(DialectId::Sqlite, || {
        insert::<Orders>().values(&orders[0]).returning_id()
    });
    let (ids, _) = execute(DialectId::Sqlite, || {
        insert::<Orders>().values(&orders).returning_id()
    });

    assert_eq!((id, ids), (7, vec![7, 7]));
}
