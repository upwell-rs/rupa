//! How a graph runs: its order, the outcomes it refuses and its end.

use super::*;

#[test]
fn a_write_of_no_row_or_of_several_is_an_error() {
    let mut graph = Graph::updating::<Orders, _>(&order(Some(7), Vec::new()));
    let error = refused(&mut graph, vec![Outcome::Affected(0)]);

    assert_eq!(
        error,
        WriteError::NotFound {
            table: Orders::TABLE
        }
    );
    assert_eq!(ResultError::from(error).kind(), ErrorKind::NotFound);

    let mut graph = Graph::updating::<Orders, _>(&order(Some(7), Vec::new()));

    assert!(matches!(
        run(&mut graph, DialectId::Sqlite, vec![Outcome::Affected(2)]),
        Err(ResultError::TooManyRows)
    ));

    let two = rows(vec![vec![Value::I64(7)], vec![Value::I64(8)]]);
    let mut graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));

    assert!(matches!(
        run(&mut graph, DialectId::Sqlite, vec![two]),
        Err(ResultError::TooManyRows)
    ));
}

#[test]
fn a_statement_is_repeated_until_its_outcome_is_fed() {
    let mut graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));
    let mut next = || {
        graph
            .next(DialectId::MySql)
            .expect("it runs")
            .map(|(statement, expect)| (statement.clone(), expect))
    };
    let first = next();

    assert!(matches!(first, Some((_, Expect::Affected))));
    assert_eq!(first, next());

    graph.feed(Outcome::Affected(1)).expect("one row");

    assert!(matches!(
        graph.next(DialectId::MySql),
        Ok(Some((Statement::Select(_), Expect::AtMostOne)))
    ));
}

#[test]
fn a_failed_graph_never_runs_on() {
    let mut graph = Graph::inserting::<Orders, _>(&order(
        None,
        vec![Line {
            number: 1,
            sku: "pen",
        }],
    ));

    graph.next(DialectId::Sqlite).expect("it starts");

    assert!(matches!(
        graph.feed(Outcome::Affected(1)),
        Err(ResultError::ShapeMismatch)
    ));
    assert!(matches!(
        graph.next(DialectId::Sqlite),
        Err(ResultError::ShapeMismatch)
    ));
    assert!(matches!(graph.finish(), Err(ResultError::ShapeMismatch)));
}

#[test]
fn a_graph_that_has_not_run_to_its_end_yields_nothing() {
    let graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));

    assert!(matches!(graph.finish(), Err(ResultError::ShapeMismatch)));
}

#[test]
fn a_graph_crosses_threads_and_await_points() {
    fn shared<T: Send + Sync + 'static>() {}

    shared::<Graph>();
}

#[test]
fn a_write_error_names_the_table_and_no_value() {
    let table = TableRef::with_schema("shop", "orders");

    for error in [
        WriteError::NoKey { table },
        WriteError::NotFound { table },
        WriteError::NotLinked { table },
        WriteError::KeyNotReturned { table },
    ] {
        assert!(error.to_string().contains("`shop.orders`"), "{error}");
    }
}
