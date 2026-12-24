//! The rows an insert of models gives back, and the statements that read
//! them.

use super::*;

const COLUMNS: [&str; 3] = ["id", "note", "customer_id"];

/// A stored order with the id `id`, as the database has it.
fn stored(id: i64) -> Vec<Value> {
    vec![
        Value::I64(id),
        Value::Text("gift, wrapped".into()),
        Value::I64(3),
    ]
}

/// An insert of `orders` that gives their rows back.
fn returning(orders: &[Order]) -> Graph {
    let mut graph = Graph::inserting_all::<Orders, _>(orders);

    graph.yield_rows::<Orders>();

    graph
}

/// The insert of the line `number` of the order 7.
fn line(number: i32) -> Statement {
    insert(
        Lines::TABLE,
        vec![
            ("number", ExprNode::Value(Value::I32(number))),
            ("sku", text("pen")),
            ("order_id", value(7)),
        ],
        None,
    )
}

#[test]
fn the_insert_gives_the_whole_row_back_and_its_key_to_nested_rows() {
    for dialect in RETURNING {
        let mut graph = returning(&[order(None, lines(1))]);

        let outcomes = vec![row(stored(7)), Outcome::Affected(1)];
        let ran = run(&mut graph, dialect, outcomes).expect("it runs");

        assert_eq!(
            ran,
            [
                insert(Orders::TABLE, vec![("note", text("gift"))], Some(&COLUMNS)),
                line(0),
            ]
        );
        assert_eq!(graph.finish().expect("a row"), stored(7));
    }
}

#[test]
fn mysql_reads_the_whole_row_back_with_one_select() {
    let mut graph = returning(&[order(None, lines(1))]);

    let outcomes = vec![Outcome::Affected(1), row(stored(7)), Outcome::Affected(1)];
    let ran = run(&mut graph, DialectId::MySql, outcomes).expect("it runs");

    assert_eq!(
        ran,
        [
            insert(Orders::TABLE, vec![("note", text("gift"))], None),
            read(
                Orders::TABLE,
                &COLUMNS,
                equal("id", ExprNode::Call("LAST_INSERT_ID", Vec::new())),
            ),
            line(0),
        ]
    );
    assert_eq!(graph.finish().expect("a row"), stored(7));
}

#[test]
fn several_models_give_their_rows_in_order() {
    let mut graph = returning(&[order(None, lines(0)), order(None, lines(0))]);

    run(
        &mut graph,
        DialectId::Sqlite,
        vec![row(stored(9)), row(stored(8))],
    )
    .expect("it runs");

    assert_eq!(
        graph.finish().expect("rows"),
        [stored(9), stored(8)].concat()
    );
}

#[test]
#[should_panic(expected = "updates no row of the table it gives back")]
fn a_row_that_is_updated_again_is_not_given_back() {
    let mut graph = Graph::inserting_all::<Orders, _>(&[order(None, lines(0))]);

    update_order(&mut graph, &["note"], &[]);
    graph.yield_rows::<Orders>();
}
