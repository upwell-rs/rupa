//! Rows a model's own row refers to: orders with a joined customer, and with
//! another order.

use super::*;
use crate::model::{check_joined, insert_joined, joined_beside, update_joined};

const LINK: &[(&str, &str)] = &[("id", "customer_id")];

/// An order that joins another one by `customer_id`, or a new one.
fn joined(id: Option<i64>) -> Order {
    order(id, Vec::new())
}

/// Inserts an order after the `row` it joins.
fn inserting(row: Option<&Order>) -> Graph {
    let mut graph = Graph::default();
    let mut links = Vec::new();

    insert_joined::<Orders, Orders, _>(&mut graph, &mut links, LINK, row).expect("a row");
    graph.insert::<Orders>([("note", ValueRef::Text("base"))], &links);

    graph
}

/// Updates the order 7, which holds `customer` if it is given, and then the
/// `row` it joins.
fn updating(customer: Option<i64>, row: Option<&Order>) -> Graph {
    let mut graph = Graph::default();
    let set = customer
        .as_ref()
        .map(|id| ("customer_id", ValueRef::I64(*id)));
    let base = graph
        .update::<Orders>(
            |key| {
                key.scalar(&7_i64);

                Ok(())
            },
            [("note", ValueRef::Text("base"))].into_iter().chain(set),
            &[],
        )
        .expect("a key");

    update_joined::<Orders, _>(&mut graph, base, LINK, row).expect("a row");

    graph
}

fn note_of(id: i64, note: &str) -> Statement {
    update(
        Orders::TABLE,
        vec![("note", text(note))],
        equal("id", value(id)),
    )
}

fn new_order(
    note: &str,
    customer: Option<ExprNode>,
    returning: Option<&[&'static str]>,
) -> Statement {
    let link = customer.map(|customer| ("customer_id", customer));
    let row = [("note", text(note))].into_iter().chain(link).collect();

    insert(Orders::TABLE, row, returning)
}

#[test]
fn a_joined_row_is_inserted_first_and_its_key_fills_the_base() {
    let ran = run(
        &mut inserting(Some(&joined(None))),
        DialectId::Sqlite,
        vec![row(vec![Value::I64(3)]), Outcome::Affected(1)],
    )
    .expect("it runs");

    assert_eq!(
        ran,
        [
            new_order("gift", None, Some(&["id"])),
            new_order("base", Some(value(3)), None),
        ]
    );
}

#[test]
fn no_joined_row_is_inserted_as_null() {
    let ran = run(
        &mut inserting(None),
        DialectId::Sqlite,
        vec![Outcome::Affected(1)],
    )
    .expect("it runs");
    let null = ExprNode::Value(Value::Null(SqlType::I64));

    assert_eq!(ran, [new_order("base", Some(null), None)]);
}

#[test]
fn a_joined_row_is_updated_after_the_base_that_holds_its_key() {
    let ran = run(
        &mut updating(Some(3), Some(&joined(Some(3)))),
        DialectId::Sqlite,
        vec![Outcome::Affected(1), Outcome::Affected(1)],
    )
    .expect("it runs");

    assert_eq!(
        ran,
        [
            update(
                Orders::TABLE,
                vec![("note", text("base")), ("customer_id", value(3))],
                equal("id", value(7)),
            ),
            note_of(3, "gift"),
        ]
    );
}

#[test]
fn a_base_that_lacks_the_link_is_read_for_it() {
    let ran = run(
        &mut updating(None, Some(&joined(Some(3)))),
        DialectId::Sqlite,
        vec![
            Outcome::Affected(1),
            row(vec![Value::I64(3)]),
            Outcome::Affected(1),
        ],
    )
    .expect("it runs");

    assert_eq!(
        ran,
        [
            note_of(7, "base"),
            read(Orders::TABLE, &["customer_id"], equal("id", value(7))),
            note_of(3, "gift"),
        ]
    );
}

#[test]
fn a_row_the_base_does_not_refer_to_is_refused() {
    let not_linked = WriteError::NotLinked {
        table: Orders::TABLE,
    };
    let held = refused(
        &mut updating(Some(4), Some(&joined(Some(3)))),
        vec![Outcome::Affected(1)],
    );

    assert_eq!(held, not_linked);

    for found in [Value::I64(4), Value::Null(SqlType::I64)] {
        let read = refused(
            &mut updating(None, Some(&joined(Some(3)))),
            vec![Outcome::Affected(1), row(vec![found])],
        );

        assert_eq!(read, not_linked);
    }
}

#[test]
fn no_joined_row_updates_only_the_base() {
    let ran = run(
        &mut updating(None, None),
        DialectId::Sqlite,
        vec![Outcome::Affected(1)],
    )
    .expect("it runs");

    assert_eq!(ran, [note_of(7, "base")]);
}

#[test]
fn a_new_joined_row_is_refused_before_anything_is_sent() {
    let mut graph = updating(None, Some(&joined(None)));

    assert!(graph.ensure_runnable(DialectId::Sqlite).is_err());
    assert_eq!(
        refused(&mut graph, Vec::new()),
        WriteError::NoKey {
            table: Orders::TABLE
        }
    );
}

#[test]
fn a_checked_row_is_not_written() {
    let mut graph = Graph::default();
    let base = update_order(&mut graph, &["note"], &[]);

    check_joined::<Orders, _>(&mut graph, base, LINK, Some(&joined(Some(3)))).expect("a key");

    let ran = run(
        &mut graph,
        DialectId::Sqlite,
        vec![Outcome::Affected(1), row(vec![Value::I64(3)])],
    )
    .expect("it runs");

    assert_eq!(ran.len(), 2);
}

#[test]
fn only_a_stored_row_of_the_deleted_table_is_kept() {
    let kept = |row: Option<&Order>| {
        let beside = joined_beside::<Orders, Orders, _>(row).expect("a key");

        format!("{beside:?}")
    };
    let other = joined_beside::<Lines, Orders, _>(Some(&joined(Some(3)))).expect("a key");

    assert!(kept(Some(&joined(Some(3)))).contains("I64(3)"));
    assert_eq!(kept(Some(&joined(None))), kept(None));
    assert_eq!(format!("{other:?}"), kept(None));
}
