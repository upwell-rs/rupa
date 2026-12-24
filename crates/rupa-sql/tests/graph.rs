//! The statements of a write graph, rendered: a generated key comes back
//! with `RETURNING`, or with a `SELECT` by the connection's last generated
//! value on MySQL.

use rupa_core::column::{ColumnMeta, Generated, ScalarCodec, column_meta};
use rupa_core::exec::graph::{Graph, Link, NodeId};
use rupa_core::ir::TableRef;
use rupa_core::model::{InsertModel, NestedInsert};
use rupa_core::row::ValueRows;
use rupa_core::{
    Dialect, MySql, Outcome, Postgres, Relation, ResultError, Sqlite, Value, ValueRef,
};
use rupa_sql::render;

/// Orders, whose key is an identity.
struct Orders;

impl Relation for Orders {
    const TABLE: TableRef = TableRef::new("orders");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id")
            .primary_key()
            .generated(Generated::Identity),
        column_meta::<String, ScalarCodec<String>>("note", "note"),
    ];
}

/// An order to insert.
struct NewOrder;

impl NestedInsert<Orders> for NewOrder {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        Ok(graph.insert::<Orders>([("note", ValueRef::Text("gift"))], links))
    }
}

impl InsertModel<Orders> for NewOrder {}

/// The SQL inserting a [`NewOrder`] runs on `dialect`, answered with
/// `outcomes`.
fn rendered(dialect: &dyn Dialect, outcomes: Vec<Outcome>) -> Vec<String> {
    let mut graph = Graph::inserting::<Orders, _>(&NewOrder);
    let mut sql = Vec::new();

    for outcome in outcomes {
        let (statement, _) = graph
            .next(dialect.id())
            .expect("a graph that runs")
            .expect("a statement for each outcome");

        sql.push(render(statement, dialect).expect("it renders").sql);
        graph.feed(outcome).expect("the outcome it asked for");
    }

    assert_eq!(graph.finish().expect("a key"), [Value::I64(7)]);

    sql
}

fn key() -> Outcome {
    Outcome::Rows(Box::new(ValueRows::new(vec![vec![Value::I64(7)]])))
}

#[test]
fn a_generated_key_is_read_back_as_each_dialect_can() {
    assert_eq!(
        rendered(&Postgres, vec![key()]),
        [r#"INSERT INTO "orders" ("note") VALUES ($1) RETURNING "id""#]
    );
    assert_eq!(
        rendered(&Sqlite, vec![key()]),
        [r#"INSERT INTO "orders" ("note") VALUES (?) RETURNING "id""#]
    );
    assert_eq!(
        rendered(&MySql, vec![Outcome::Affected(1), key()]),
        [
            "INSERT INTO `orders` (`note`) VALUES (?)",
            "SELECT `id` FROM `orders` WHERE `id` = LAST_INSERT_ID()",
        ]
    );
}
