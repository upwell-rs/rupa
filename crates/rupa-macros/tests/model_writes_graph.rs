//! What a model with `insert` and `update` adds to the write graph: the rows
//! and the statements they run.

#[path = "support/write_models.rs"]
mod write_models;

use rupa::core::error::{ResultError, WriteError};
use rupa::core::exec::graph::{Graph, Input, Link};
use rupa::core::model::{InsertModel, NestedInsert};
use rupa::core::{SqlType, Value};
use rupa::prelude::*;
use rupa::{DialectId, Postgres};
use write_models::{ChildLine, Country, CountryEdit, Line, LineEdit, Otherwise, line, text};

/// [`ChildLine`], its stock unit a type of the caller's choice.
#[derive(Model)]
#[model(entity = Line, insert(parent = order_id))]
struct AnyChildLine<S> {
    #[id]
    id: Option<i64>,
    sku: S,
}

/// Whether `T` is a model inserted on its own as a row of `E`: the inherent
/// constant when it is, and otherwise that of [`Otherwise`].
struct Models<T, E>(std::marker::PhantomData<(T, E)>);

impl<T, E> Otherwise for Models<T, E> {}

impl<E: Relation, T: InsertModel<E>> Models<T, E> {
    const ANSWER: bool = true;
}

/// The SQL and values of the statement `graph` runs first on PostgreSQL.
fn first_statement(graph: &mut Graph) -> (String, Vec<Value>) {
    let (statement, _) = graph
        .next(DialectId::Postgres)
        .expect("a runnable graph")
        .expect("a statement");
    let rendered = rupa::sql::render(statement, &Postgres).expect("it renders");

    (rendered.sql, rendered.params)
}

#[test]
fn a_model_is_inserted_as_a_row_of_the_graph() {
    let mut graph = Graph::inserting::<Line, _>(&line());

    let (sql, values) = first_statement(&mut graph);

    assert_eq!(
        sql,
        r#"INSERT INTO "lines" ("order_id", "stock_unit", "type") VALUES ($1, $2, $3) RETURNING "id""#
    );
    assert_eq!(
        values,
        [Value::I64(3), text("bolt"), Value::Null(SqlType::Text)]
    );
}

#[test]
fn a_model_updates_the_row_of_its_key() {
    let mut graph = Graph::updating::<Line, _>(&line());

    let (sql, values) = first_statement(&mut graph);

    assert_eq!(
        sql,
        r#"UPDATE "lines" SET "order_id" = $1, "stock_unit" = $2, "type" = $3 WHERE "id" = $4"#
    );
    assert_eq!(
        values,
        [
            Value::I64(3),
            text("bolt"),
            Value::Null(SqlType::Text),
            Value::I64(5)
        ]
    );
}

#[test]
fn a_model_with_an_unset_key_updates_nothing() {
    let new = LineEdit { id: None, ..line() };
    let mut graph = Graph::updating::<Line, _>(&new);

    let error = graph.next(DialectId::Postgres).err();

    assert!(matches!(
        error,
        Some(ResultError::Write(WriteError::NoKey { table })) if table == Line::TABLE
    ));
}

#[test]
fn a_model_under_a_parent_is_inserted_with_the_parents_columns() {
    let named = ChildLine {
        id: None,
        sku: "bolt".into(),
    };
    let generic = AnyChildLine {
        id: None,
        sku: String::from("bolt"),
    };
    let link = || Link {
        column: "order_id",
        value: Input::Value(Value::I64(7)),
    };
    let mut graphs = [Graph::default(), Graph::default()];

    NestedInsert::<Line>::insert_into(&named, &mut graphs[0], &[link()]).expect("it is added");
    NestedInsert::<Line>::insert_into(&generic, &mut graphs[1], &[link()]).expect("it is added");

    for graph in &mut graphs {
        let (sql, values) = first_statement(graph);

        assert_eq!(
            sql,
            r#"INSERT INTO "lines" ("stock_unit", "order_id") VALUES ($1, $2)"#
        );
        assert_eq!(values, [text("bolt"), Value::I64(7)]);
    }

    const { assert!(Models::<LineEdit, Line>::ANSWER) };
    const { assert!(!Models::<ChildLine, Line>::ANSWER) };
    const { assert!(!Models::<AnyChildLine<String>, Line>::ANSWER) };
}

#[test]
fn a_generic_model_is_written_through_the_graph() {
    let sweden = CountryEdit {
        code: String::from("se"),
        name: "Sweden".into(),
    };

    let (_, inserted) = first_statement(&mut Graph::inserting::<Country, _>(&sweden));
    let (_, updated) = first_statement(&mut Graph::updating::<Country, _>(&sweden));

    assert_eq!(inserted, [text("se"), text("Sweden")]);
    assert_eq!(updated, [text("Sweden"), text("se")]);
}
