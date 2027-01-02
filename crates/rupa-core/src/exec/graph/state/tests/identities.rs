//! New rows with a zero or `NULL` in their identity key: MySQL generates an
//! id for it, and what the database stored is what comes back.

use super::*;

const NOTE: (&str, ValueRef<'static>) = ("note", ValueRef::Text("gift"));

/// Tickets, keyed by their tenant and an identity number.
struct Tickets;

impl Relation for Tickets {
    const TABLE: TableRef = TableRef::new("tickets");
    const ID_COLUMNS: &'static [&'static str] = &["tenant_id", "number"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column("tenant_id", SqlType::I64).primary_key(),
        column("number", SqlType::I64)
            .primary_key()
            .generated(Generated::Identity),
    ];
}

/// Zero, which `LAST_INSERT_ID()` gives next unless an id is generated.
fn remembered_zero() -> ExprNode {
    ExprNode::Call("LAST_INSERT_ID", vec![value(0)])
}

/// The insert of an order with `id`.
fn new_order(id: ExprNode, returning: Option<&[&'static str]>) -> Statement {
    insert(
        Orders::TABLE,
        vec![("id", id), ("note", text("gift"))],
        returning,
    )
}

/// The insert of one order with `id`, which yields its id.
fn flat(id: Value) -> Graph {
    Graph::inserting_rows::<Orders, _>([[("id", id), ("note", Value::Text("gift".into()))]])
}

/// An order with the id zero and one line, which yields its id.
fn nested() -> Graph {
    let mut graph = Graph::default();
    let node = graph.insert::<Orders>([("id", ValueRef::I64(0)), NOTE], &[]);
    let link = Link {
        column: "order_id",
        value: graph.column(node, "id"),
    };

    graph.insert::<Lines>([("number", ValueRef::I32(1))], &[link]);
    graph.roots.push(node);
    graph.yield_keys::<Orders>();

    graph
}

/// The insert of the line of [`nested`] under the order `id`.
fn line_of(id: i64) -> Statement {
    let row = vec![
        ("number", ExprNode::Value(Value::I32(1))),
        ("order_id", value(id)),
    ];

    insert(Lines::TABLE, row, None)
}

#[test]
fn a_zero_key_is_given_back_as_it_is_stored() {
    for dialect in RETURNING {
        let mut graph = flat(Value::I64(0));

        assert!(graph.is_one_statement(dialect));

        let ran = run(&mut graph, dialect, vec![row(vec![Value::I64(0)])]).expect("it runs");

        assert_eq!(ran, [new_order(value(0), Some(&["id"]))]);
        assert_eq!(graph.finish().expect("a key"), [Value::I64(0)]);
    }
}

#[test]
fn mysql_gives_back_the_id_it_generates_for_a_zero_key() {
    let mut graph = flat(Value::I64(0));

    assert!(!graph.is_one_statement(DialectId::MySql));

    let outcomes = vec![Outcome::Affected(1), row(vec![Value::I64(7)])];
    let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

    assert_eq!(
        ran,
        [
            new_order(remembered_zero(), None),
            read(Orders::TABLE, &["id"], equal("id", last_id())),
        ]
    );
    assert_eq!(graph.finish().expect("a key"), [Value::I64(7)]);
}

#[test]
fn mysql_reads_a_zero_outside_an_identity_column_as_it_is_supplied() {
    let mut graph = Graph::inserting_rows::<Tickets, _>([[("tenant_id", Value::I64(0))]]);
    let outcomes = vec![Outcome::Affected(1), row(vec![Value::I64(7)])];
    let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

    assert_eq!(
        ran,
        [
            insert(Tickets::TABLE, vec![("tenant_id", value(0))], None),
            read(
                Tickets::TABLE,
                &["number"],
                both(equal("tenant_id", value(0)), equal("number", last_id())),
            ),
        ]
    );
    assert_eq!(
        graph.finish().expect("a key"),
        [Value::I64(0), Value::I64(7)]
    );
}

#[test]
fn rows_below_a_zero_key_get_the_stored_one() {
    for dialect in RETURNING {
        let mut graph = nested();

        let outcomes = vec![row(vec![Value::I64(0)]), Outcome::Affected(1)];
        let ran = run(&mut graph, dialect, outcomes).expect("it runs");

        assert_eq!(ran, [new_order(value(0), Some(&["id"])), line_of(0)]);
        assert_eq!(graph.finish().expect("a key"), [Value::I64(0)]);
    }

    let mut graph = nested();

    let outcomes = vec![
        Outcome::Affected(1),
        row(vec![Value::I64(7)]),
        Outcome::Affected(1),
    ];
    let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

    assert_eq!(ran[0], new_order(remembered_zero(), None));
    assert_eq!(ran[2], line_of(7));
    assert_eq!(graph.finish().expect("a key"), [Value::I64(7)]);
}

#[test]
fn mysql_reads_the_row_of_a_zero_key_back_by_its_generated_id() {
    let stored = vec![
        Value::I64(7),
        Value::Text("gift".into()),
        Value::Null(SqlType::I64),
    ];
    let mut graph = nested();

    graph.yield_rows::<Orders>();

    let outcomes = vec![
        Outcome::Affected(1),
        row(stored.clone()),
        Outcome::Affected(1),
    ];
    let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

    assert_eq!(
        ran[1],
        read(
            Orders::TABLE,
            &["id", "note", "customer_id"],
            equal("id", last_id()),
        )
    );
    assert_eq!(graph.finish().expect("a row"), stored);
}

#[test]
fn a_null_key_is_one_that_is_not_supplied() {
    let null = Value::Null(SqlType::I64);
    let mut graph = flat(null.clone());

    let outcomes = vec![Outcome::Affected(1), row(vec![Value::I64(7)])];
    let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

    assert_eq!(
        ran,
        [
            new_order(ExprNode::Value(null), None),
            read(Orders::TABLE, &["id"], equal("id", last_id())),
        ]
    );
    assert_eq!(graph.finish().expect("a key"), [Value::I64(7)]);
}

#[test]
fn a_key_from_an_earlier_row_may_be_a_zero_too() {
    for (found, sent, read_by) in [(0, remembered_zero(), last_id()), (5, value(5), value(5))] {
        let mut graph = Graph::default();
        let earlier = update_order(&mut graph, &["note"], &[]);
        let link = Link {
            column: "id",
            value: graph.column(earlier, "customer_id"),
        };
        let node = graph.insert::<Orders>([NOTE], &[link]);

        graph.column(node, "id");

        let outcomes = vec![
            Outcome::Affected(1),
            row(vec![Value::I64(found)]),
            Outcome::Affected(1),
            row(vec![Value::I64(9)]),
        ];
        let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

        assert_eq!(
            ran[2..],
            [
                insert(
                    Orders::TABLE,
                    vec![("note", text("gift")), ("id", sent)],
                    None
                ),
                read(Orders::TABLE, &["id"], equal("id", read_by)),
            ]
        );
    }
}

#[test]
fn an_update_finds_the_row_with_a_zero_key() {
    let mut graph = Graph::updating::<Orders, _>(&order(Some(0), Vec::new()));

    assert!(graph.is_one_statement(DialectId::MySql));

    let ran = run(&mut graph, DialectId::MySql, vec![Outcome::Affected(1)]).expect("it runs");

    assert_eq!(
        ran,
        [update(
            Orders::TABLE,
            vec![("note", text("gift"))],
            equal("id", value(0)),
        )]
    );
}

#[test]
fn a_child_whose_zero_key_is_read_back_is_not_batched() {
    let mut graph = Graph::default();

    for key in [Value::I64(0), Value::Null(SqlType::I64)] {
        graph
            .insert_child(|graph| {
                let parcel = graph.insert::<nested::Parcels>([("id", key.as_value_ref())], &[]);

                graph.column(parcel, "id");

                Ok(parcel)
            })
            .expect("it is added");
    }

    let outcomes = vec![row(vec![Value::I64(4)]), row(vec![Value::I64(5)])];
    let ran = run(&mut graph, DialectId::Postgres, outcomes).expect("it runs");

    assert_eq!(ran.len(), 2);
}
