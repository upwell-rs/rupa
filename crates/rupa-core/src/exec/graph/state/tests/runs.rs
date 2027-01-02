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
fn an_outcome_of_another_kind_is_refused() {
    let mut graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));

    graph.next(DialectId::Sqlite).expect("it starts");

    assert!(matches!(
        graph.feed(Outcome::Affected(1)),
        Err(ResultError::ShapeMismatch)
    ));
}

#[test]
fn a_failed_graph_never_runs_on() {
    let lines = vec![Line {
        number: 1,
        sku: "pen",
    }];
    let mut graph = Graph::inserting::<Orders, _>(&order(None, lines));
    let failed = |result: Result<(), ResultError>| {
        assert!(matches!(
            result,
            Err(ResultError::Write(WriteError::NotFound { .. }))
        ));
    };

    graph.next(DialectId::MySql).expect("it starts");

    failed(graph.feed(Outcome::Affected(0)));
    failed(graph.feed(Outcome::Affected(1)));
    failed(graph.next(DialectId::MySql).map(drop));
    failed(graph.finish().map(drop));
}

#[test]
fn a_graph_refused_by_its_dialect_keeps_that_error() {
    let mut graph = Graph::default();
    let token = graph.insert::<Tokens>([("name", ValueRef::Text("ci"))], &[]);
    let not_returned = |result: Result<(), ResultError>| {
        assert!(matches!(
            result,
            Err(ResultError::Write(WriteError::KeyNotReturned { .. }))
        ));
    };

    graph.column(token, "id");

    not_returned(graph.next(DialectId::MySql).map(drop));
    not_returned(graph.feed(Outcome::Affected(1)));
    not_returned(graph.finish().map(drop));
}

#[test]
#[should_panic(expected = "a graph run to its end")]
fn a_graph_that_has_not_run_to_its_end_cannot_be_finished() {
    let graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));

    let _ = graph.finish();
}

#[test]
#[should_panic(expected = "a statement from `next`")]
fn an_outcome_without_a_statement_cannot_be_fed() {
    let mut graph = Graph::inserting::<Orders, _>(&order(None, Vec::new()));

    let _ = graph.feed(Outcome::Affected(1));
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
        WriteError::NotReadBack { table },
        WriteError::NotFound { table },
        WriteError::NotLinked { table },
        WriteError::KeyNotReturned { table },
    ] {
        assert!(error.to_string().contains("`shop.orders`"), "{error}");
    }
}
