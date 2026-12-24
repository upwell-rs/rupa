//! Updated rows, their links, and the check of joined rows.

use super::*;

#[test]
fn an_update_writes_the_row_of_its_key() {
    for dialect in [DialectId::Postgres, DialectId::MySql] {
        let mut graph = Graph::updating::<Orders, _>(&order(Some(7), Vec::new()));

        assert!(graph.is_one_statement(dialect));

        let ran = run(&mut graph, dialect, vec![Outcome::Affected(1)]).expect("it runs");

        assert_eq!(
            ran,
            [update(
                Orders::TABLE,
                vec![("note", text("gift"))],
                equal("id", value(7)),
            )]
        );
        assert!(graph.finish().expect("it ran").is_empty());
    }
}

#[test]
fn a_link_restricts_an_update_and_is_never_set() {
    let mut graph = Graph::default();
    let link = Link {
        column: "customer_id",
        value: Input::Value(Value::I64(3)),
    };

    update_order(&mut graph, &["note", "customer_id"], &[link]);

    let ran = run(&mut graph, DialectId::Sqlite, vec![Outcome::Affected(1)]).expect("it runs");

    assert_eq!(
        ran,
        [update(
            Orders::TABLE,
            vec![("note", text("gift"))],
            both(equal("id", value(7)), equal("customer_id", value(3))),
        )]
    );
}

#[test]
fn a_link_that_is_part_of_the_key_replaces_it() {
    let mut graph = Graph::default();
    let link = Link {
        column: "order_id",
        value: Input::Value(Value::I64(7)),
    };

    graph
        .update::<Lines>(
            |key| {
                key.scalar(&99_i64);
                key.scalar(&1_i32);

                Ok(())
            },
            [("sku", ValueRef::Text("pen"))],
            &[link],
        )
        .expect("a key");

    let ran = run(&mut graph, DialectId::Sqlite, vec![Outcome::Affected(1)]).expect("it runs");

    assert_eq!(
        ran,
        [update(
            Lines::TABLE,
            vec![("sku", text("pen"))],
            both(
                equal("number", ExprNode::Value(Value::I32(1))),
                equal("order_id", value(7)),
            ),
        )]
    );
}

#[test]
fn an_update_that_sets_nothing_looks_for_its_row() {
    let mut graph = Graph::default();

    update_order(&mut graph, &[], &[]);

    assert!(graph.is_one_statement(DialectId::Sqlite));

    let ran = run(
        &mut graph,
        DialectId::Sqlite,
        vec![row(vec![Value::I64(7)])],
    )
    .expect("it runs");

    assert_eq!(ran, [read(Orders::TABLE, &["id"], equal("id", value(7)))]);

    let mut graph = Graph::default();

    update_order(&mut graph, &[], &[]);

    assert_eq!(
        refused(&mut graph, vec![rows(Vec::new())]),
        WriteError::NotFound {
            table: Orders::TABLE
        }
    );
}

#[test]
fn a_joined_row_must_be_the_one_referred_to() {
    let run_with = |found: Value| {
        let mut graph = Graph::default();
        let order = update_order(&mut graph, &["note"], &[]);
        let customer = graph.column(order, "customer_id");

        graph.require_linked::<Tokens>(vec![(customer, Input::Value(Value::I32(3)))]);

        assert!(!graph.is_one_statement(DialectId::Sqlite));

        run(
            &mut graph,
            DialectId::Sqlite,
            vec![Outcome::Affected(1), row(vec![found])],
        )
    };
    let ran = run_with(Value::I64(3)).expect("the row referred to");

    assert_eq!(
        ran[1],
        read(Orders::TABLE, &["customer_id"], equal("id", value(7)))
    );

    for other in [Value::I64(4), Value::Null(SqlType::I64)] {
        assert!(matches!(
            run_with(other),
            Err(ResultError::Write(WriteError::NotLinked { table })) if table == Tokens::TABLE
        ));
    }

    let mut graph = Graph::default();
    let null = || Input::Value(Value::Null(SqlType::I64));

    graph.require_linked::<Tokens>(vec![(null(), null())]);

    assert_eq!(
        refused(&mut graph, Vec::new()),
        WriteError::NotLinked {
            table: Tokens::TABLE
        }
    );
}

#[test]
fn a_model_without_a_key_is_refused_before_anything_is_sent() {
    let mut graph = Graph::updating::<Orders, _>(&order(None, Vec::new()));

    assert!(graph.ensure_runnable(DialectId::Sqlite).is_err());
    assert_eq!(
        refused(&mut graph, Vec::new()),
        WriteError::NoKey {
            table: Orders::TABLE
        }
    );
    assert!(graph.finish().is_err());
}

#[test]
fn a_key_that_identifies_no_row_keeps_its_own_error() {
    let refused = Graph::default().update::<Lines>(|_| Ok(()), [], &[]);

    assert!(matches!(
        refused,
        Err(ResultError::Key(KeyError::Arity {
            expected: 2,
            found: 0
        }))
    ));
}

/// Events, which have no key.
struct Events;

impl Relation for Events {
    const TABLE: TableRef = TableRef::new("events");
    const ID_COLUMNS: &'static [&'static str] = &[];
    const COLUMNS: &'static [ColumnMeta] = &[column("note", SqlType::Text)];
}

#[test]
#[should_panic(expected = "a table with a key")]
fn an_update_of_a_table_without_a_key_is_a_bug() {
    let _ = Graph::default().update::<Events>(|_| Ok(()), [], &[]);
}
