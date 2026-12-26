//! A write that gives back its models, read by their keys before it is
//! committed.

use super::runs::{On, execute, is_not_found, sqlite};
use super::writes::{insert_order, update_order};
use super::*;
use crate::arity::{Many, One};
use crate::entity::FromRow;
use crate::exec::graph::returning::ReadModels;
use crate::exec::graph::script::{ReadBack, Script};
use crate::ir::{ExprNode, SourceId};
use crate::model::{Handles, Part, Plan};
use crate::row::Row;

impl Handles for Orders {
    type Fields = ();

    const FIELDS: () = ();

    fn fields(_source: SourceId) {}
}

/// An order reads nothing but its key, which is read after its columns.
impl FromRow for Order {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        Self::read(row, 0)
    }
}

impl Part for Order {
    type Base = Orders;
    type Fields = ();
    type Tables = (Orders,);
    type Scope = Orders;

    const SOURCES: u16 = 1;
    const WIDTH: usize = 0;
    const PRESENCE: usize = 0;
    const PRESENT: () = ();

    fn fields(_base: SourceId) {}

    fn plan(_plan: &mut Plan, _base: SourceId, _left: bool) {}

    fn presence(_plan: &mut Plan, _base: SourceId) {}

    fn present(_row: &dyn Row, _at: usize) -> Result<bool, ResultError> {
        Ok(true)
    }

    fn read(row: &dyn Row, at: usize) -> Result<Self, ResultError> {
        let id = i64::from_key(vec![row.get(at, SqlType::I64)?])?;

        Ok(order(Some(id), Vec::new()))
    }
}

/// Inserts an order with `count` lines, and gives it back.
fn inserted(count: i32) -> Write<Order> {
    insert_order(count).reading_back::<_, One>()
}

/// Updates the order 7, and gives it back.
fn updated() -> Write<Order> {
    update_order(Some(7)).reading_back::<_, One>()
}

#[test]
fn a_model_is_read_back_before_the_commit() {
    let (order, sent) = execute(sqlite, On::Connection, || inserted(1));

    assert_eq!(order.expect("inserts").id, Some(7));
    assert_eq!(
        sent,
        ["BEGIN", "INSERT orders", "INSERT lines", "SELECT", "COMMIT"]
    );
}

#[test]
fn a_write_of_one_statement_and_its_read_share_a_transaction() {
    let (order, sent) = execute(sqlite, On::Connection, updated);

    assert_eq!(order.expect("updates").id, Some(7));
    assert_eq!(sent, ["BEGIN", "UPDATE orders", "SELECT", "COMMIT"]);

    let (order, sent) = execute(sqlite, On::Transaction, || inserted(0));

    assert_eq!(order.expect("inserts").id, Some(7));
    assert_eq!(
        sent,
        [
            "BEGIN",
            "SAVEPOINT 1",
            "INSERT orders",
            "SELECT",
            "RELEASE 1",
            "COMMIT"
        ]
    );
}

/// Whether an error is the one a case expects.
type IsExpected = fn(&Fake) -> bool;

#[test]
fn a_read_that_fails_undoes_the_write() {
    let cases: [(Odd, IsExpected); 3] = [
        (Odd::Fails, |error| matches!(error, Fake::Tx(TxError::Busy))),
        (Odd::NoRow, |error| {
            matches!(
                error,
                Fake::Result(ResultError::Write(WriteError::NotReadBack { table }))
                    if *table == Orders::TABLE
            )
        }),
        (Odd::TwoRows, |error| {
            matches!(error, Fake::Result(ResultError::TooManyRows))
        }),
    ];

    for (odd, expected) in cases {
        let conn = || sqlite().with("SELECT", odd);
        let (order, sent) = execute(conn, On::Connection, updated);
        let error = order.err().expect("a read that fails");

        assert!(expected(&error), "{odd:?}: {error:?}");
        assert_eq!(sent, ["BEGIN", "UPDATE orders", "SELECT", "ROLLBACK"]);
    }
}

#[test]
fn a_missing_row_is_not_read() {
    let missing = || sqlite().with("UPDATE orders", Odd::NoRow);
    let (order, sent) = execute(missing, On::Connection, updated);

    assert!(is_not_found(&order, "orders"));
    assert_eq!(sent, ["BEGIN", "UPDATE orders", "ROLLBACK"]);
}

/// The keys that the write asks for its models by on `dialect`, when the
/// first statement answers `written`, and that statement.
fn read_by(write: Write<Order>, dialect: DialectId, written: Outcome) -> (Statement, Vec<Value>) {
    let mut program = write.finished();

    program.prepare(dialect).expect("it can run");

    let (first, _) = next(&mut program, dialect);

    program.feed(written).expect("the row is written");

    let (read, _) = next(&mut program, dialect);

    (first, asked(&read))
}

/// The next statement of `program`, which has one.
fn next(program: &mut dyn Script, dialect: DialectId) -> (Statement, Expect) {
    let (statement, expect) = program
        .next(dialect)
        .expect("it runs")
        .expect("a statement is left");

    (statement.clone(), expect)
}

#[test]
fn a_model_is_read_back_by_the_key_the_database_stored() {
    let supplied = || {
        let values = [("id", Value::I64(5)), ("note", Value::Text("gift".into()))];

        Write::<_>::new(Graph::inserting_rows::<Orders, _>([values]), i64::from_key)
            .reading_back::<_, One>()
    };
    let (insert, keys) = read_by(supplied(), DialectId::Postgres, row(vec![Value::I64(7)]));

    assert!(matches!(insert, Statement::Insert(insert) if insert.returning.is_some()));
    assert_eq!(keys, [Value::I64(7)]);

    let (_, keys) = read_by(supplied(), DialectId::MySql, Outcome::Affected(1));

    assert_eq!(keys, [Value::I64(5)], "nothing but the key finds the row");

    let (_, keys) = read_by(updated(), DialectId::Postgres, Outcome::Affected(1));

    assert_eq!(keys, [Value::I64(7)], "the update found the row by it");
}

/// The keys that `statement` binds.
fn asked(statement: &Statement) -> Vec<Value> {
    let Statement::Select(select) = statement else {
        panic!("models are read with a select, not {statement:?}");
    };
    let Some(ExprNode::In { list, .. }) = &select.filter else {
        panic!("models are read by their keys, not {:?}", select.filter);
    };

    list.iter()
        .map(|node| match node {
            ExprNode::Value(value) => value.clone(),
            node => panic!("expected a key, not {node:?}"),
        })
        .collect()
}

#[test]
fn more_keys_than_one_statement_binds_are_read_in_parts_and_in_order() {
    let count = i64::try_from(DialectId::Sqlite.max_params()).expect("fits") + 1;
    let keys = (0..count).map(Value::I64).collect();
    let mut reading: Box<dyn ReadBack<Vec<Order>>> =
        Box::new(ReadModels::<Order, Many>::new(keys, DialectId::Sqlite));
    let mut parts = Vec::new();

    while let Some((statement, _)) = reading.next() {
        let keys = asked(statement);

        parts.push(keys.len());

        let answer = keys.into_iter().rev().map(|key| vec![key]).collect();

        reading.feed(rows(answer)).expect("reads the rows");
    }

    let models = reading.finish().expect("every key has a row");

    assert_eq!(parts, [DialectId::Sqlite.max_params(), 1]);
    assert!((0..count).eq(models.iter().filter_map(|order| order.id)));
}
