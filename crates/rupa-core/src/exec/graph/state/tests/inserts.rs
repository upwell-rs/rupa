//! Inserted rows, and the keys read back from them on each dialect.

use super::*;

#[test]
fn a_generated_key_comes_back_with_returning() {
    for dialect in RETURNING {
        let mut graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));

        assert!(graph.is_one_statement(dialect));

        let ran = run(&mut graph, dialect, vec![row(vec![Value::I64(7)])]).expect("it runs");

        assert_eq!(
            ran,
            [insert(
                Orders::TABLE,
                vec![("note", text("gift"))],
                Some(&["id"])
            )]
        );
        assert_eq!(graph.finish().expect("a key"), [Value::I64(7)]);
    }
}

#[test]
fn mysql_reads_an_identity_key_back_after_the_insert() {
    let mut graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));

    assert!(!graph.is_one_statement(DialectId::MySql));

    let outcomes = vec![Outcome::Affected(1), row(vec![Value::I64(7)])];
    let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

    assert_eq!(
        ran,
        [
            insert(Orders::TABLE, vec![("note", text("gift"))], None),
            read(
                Orders::TABLE,
                &["id"],
                equal("id", ExprNode::Call("LAST_INSERT_ID", Vec::new())),
            ),
        ]
    );
    assert_eq!(graph.finish().expect("a key"), [Value::I64(7)]);
}

#[test]
fn mysql_reads_other_columns_back_by_a_supplied_key() {
    let mut graph = Graph::default();
    let line = Line {
        number: 1,
        sku: "pen",
    };
    let link = Link {
        column: "order_id",
        value: Input::Value(Value::I64(7)),
    };
    let node = graph.insert::<Lines>([("number", ValueRef::I32(line.number))], &[link]);
    let sku = graph.column(node, "sku");

    graph.insert::<Tokens>(
        [],
        &[Link {
            column: "name",
            value: sku,
        }],
    );

    let outcomes = vec![
        Outcome::Affected(1),
        row(vec![Value::Text("ink".into())]),
        Outcome::Affected(1),
    ];
    let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

    assert_eq!(
        ran[1..],
        [
            read(
                Lines::TABLE,
                &["sku"],
                both(
                    equal("order_id", value(7)),
                    equal("number", ExprNode::Value(Value::I32(1))),
                ),
            ),
            insert(Tokens::TABLE, vec![("name", text("ink"))], None),
        ]
    );
}

#[test]
fn a_generated_key_reaches_the_rows_that_refer_to_it() {
    let lines = vec![
        Line {
            number: 1,
            sku: "pen",
        },
        Line {
            number: 2,
            sku: "ink",
        },
    ];
    let line = |number, sku| {
        let row = vec![
            ("number", ExprNode::Value(Value::I32(number))),
            ("sku", text(sku)),
            ("order_id", value(7)),
        ];

        insert(Lines::TABLE, row, None)
    };
    let mut graph = Graph::inserting::<Orders, _>(&order(None, lines));

    assert!(!graph.is_one_statement(DialectId::Sqlite));

    let outcomes = vec![
        row(vec![Value::I64(7)]),
        Outcome::Affected(1),
        Outcome::Affected(1),
    ];
    let ran = run(&mut graph, DialectId::Sqlite, outcomes).expect("it runs");

    assert_eq!(ran[1..], [line(1, "pen"), line(2, "ink")]);
    assert_eq!(graph.finish().expect("a key"), [Value::I64(7)]);
}

#[test]
fn a_supplied_key_is_not_read_back() {
    for dialect in [DialectId::Sqlite, DialectId::MySql] {
        let mut graph = Graph::default();
        let line = graph.insert::<Lines>(
            [("order_id", ValueRef::I64(7)), ("number", ValueRef::I32(1))],
            &[],
        );

        assert_eq!(graph.column(line, "number"), Input::Value(Value::I32(1)));
        assert!(graph.is_one_statement(dialect));

        let ran = run(&mut graph, dialect, vec![Outcome::Affected(1)]).expect("it runs");

        assert_eq!(ran.len(), 1);
    }
}

#[test]
fn a_key_of_a_default_is_refused_on_mysql_before_anything_is_sent() {
    let new_token =
        |graph: &mut Graph| graph.insert::<Tokens>([("name", ValueRef::Text("a"))], &[]);
    let not_returned = WriteError::KeyNotReturned {
        table: Tokens::TABLE,
    };
    let mut graph = Graph::default();

    graph.insert::<Orders>([("note", ValueRef::Text("gift"))], &[]);

    let token = new_token(&mut graph);

    graph.column(token, "id");

    assert!(graph.ensure_runnable(DialectId::Postgres).is_ok());
    assert!(matches!(
        graph.next(DialectId::MySql),
        Err(ResultError::Write(error)) if error == not_returned
    ));

    let mut unread = Graph::default();

    new_token(&mut unread);

    assert!(unread.ensure_runnable(DialectId::MySql).is_ok());
}

#[test]
fn a_key_that_does_not_come_back_is_an_error() {
    for outcome in [rows(Vec::new()), row(vec![Value::Null(SqlType::I64)])] {
        let mut graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));

        assert_eq!(
            refused(&mut graph, vec![outcome]),
            WriteError::KeyNotReturned {
                table: Orders::TABLE
            }
        );
    }
}
