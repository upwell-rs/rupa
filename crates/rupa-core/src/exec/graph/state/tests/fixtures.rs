//! Tables, models and statements the graph tests share.

use super::*;

pub(super) const RETURNING: [DialectId; 3] =
    [DialectId::Postgres, DialectId::Sqlite, DialectId::Memory];

pub(super) const fn column(name: &'static str, sql_type: SqlType) -> ColumnMeta {
    ColumnMeta::new(name, name, StorageKind::Scalar, sql_type, false)
}

/// Orders, whose key is an identity.
pub(crate) struct Orders;

impl Relation for Orders {
    const TABLE: TableRef = TableRef::new("orders");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column("id", SqlType::I64)
            .primary_key()
            .generated(Generated::Identity),
        column("note", SqlType::Text),
        column("customer_id", SqlType::I64),
    ];
}

/// Lines of an order, keyed by it and a number.
pub(super) struct Lines;

impl Relation for Lines {
    const TABLE: TableRef = TableRef::new("lines");
    const ID_COLUMNS: &'static [&'static str] = &["order_id", "number"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column("order_id", SqlType::I64).primary_key(),
        column("number", SqlType::I32).primary_key(),
        column("sku", SqlType::Text),
    ];
}

/// Tokens, whose key a default of the database makes.
pub(crate) struct Tokens;

impl Relation for Tokens {
    const TABLE: TableRef = TableRef::new("tokens");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column("id", SqlType::Text)
            .primary_key()
            .generated(Generated::Database),
        column("name", SqlType::Text),
    ];
}

/// Events, which have no key.
pub(crate) struct Events;

impl Relation for Events {
    const TABLE: TableRef = TableRef::new("events");
    const ID_COLUMNS: &'static [&'static str] = &[];
    const COLUMNS: &'static [ColumnMeta] = &[column("note", SqlType::Text)];
}

/// A line of an order.
pub(crate) struct Line {
    pub(in crate::exec::graph) number: i32,
    pub(in crate::exec::graph) sku: &'static str,
}

impl NestedInsert<Lines> for Line {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let values = [
            ("number", ValueRef::I32(self.number)),
            ("sku", ValueRef::Text(self.sku)),
        ];

        Ok(graph.insert::<Lines>(values, links))
    }
}

/// An order with its lines.
pub(crate) struct Order {
    pub(in crate::exec::graph) id: Option<i64>,
    pub(in crate::exec::graph) note: &'static str,
    pub(in crate::exec::graph) lines: Vec<Line>,
}

impl NestedInsert<Orders> for Order {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let order = graph.insert::<Orders>([("note", ValueRef::Text(self.note))], links);

        for line in &self.lines {
            let link = Link {
                column: "order_id",
                value: graph.column(order, "id"),
            };

            line.insert_into(graph, &[link])?;
        }

        Ok(order)
    }
}

impl KeyedModel<Orders> for Order {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(self.id.as_ref().ok_or(KeyError::Missing)?);

        Ok(())
    }
}

impl NestedUpdate<Orders> for Order {
    fn update_in(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        graph.update::<Orders>(
            |key| self.write_key(key),
            [("note", ValueRef::Text(self.note))],
            links,
        )
    }
}

/// `count` lines of an order, numbered from zero.
pub(crate) fn lines(count: i32) -> Vec<Line> {
    (0..count)
        .map(|number| Line { number, sku: "pen" })
        .collect()
}

pub(crate) fn order(id: Option<i64>, lines: Vec<Line>) -> Order {
    Order {
        id,
        note: "gift",
        lines,
    }
}

pub(super) fn value(value: impl Into<i64>) -> ExprNode {
    ExprNode::Value(Value::I64(value.into()))
}

pub(super) fn text(text: &str) -> ExprNode {
    ExprNode::Value(Value::Text(text.to_owned()))
}

/// The last id MySQL generated on the connection.
pub(super) fn last_id() -> ExprNode {
    ExprNode::Call("LAST_INSERT_ID", Vec::new())
}

pub(super) fn equal(column: &'static str, value: ExprNode) -> ExprNode {
    ExprNode::Binary(
        BinOp::Eq,
        Box::new(ExprNode::Column(ColumnRef::new(column))),
        Box::new(value),
    )
}

pub(super) fn both(a: ExprNode, b: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::And, Box::new(a), Box::new(b))
}

pub(super) fn insert(
    table: TableRef,
    row: Vec<(&'static str, ExprNode)>,
    returning: Option<&[&'static str]>,
) -> Statement {
    let (columns, row) = row.into_iter().unzip();

    Statement::Insert(Insert {
        table,
        columns,
        rows: vec![row],
        returning: returning.map(|names| names.iter().map(|name| ColumnRef::new(name)).collect()),
        on_conflict: None,
    })
}

pub(super) fn update(
    table: TableRef,
    set: Vec<(&'static str, ExprNode)>,
    filter: ExprNode,
) -> Statement {
    Statement::Update(Update {
        table,
        set,
        filter: Some(filter),
    })
}

pub(super) fn read(table: TableRef, columns: &[&'static str], filter: ExprNode) -> Statement {
    Statement::Select(Select {
        from: FromClause::Table(table),
        projection: columns
            .iter()
            .map(|name| ExprNode::Column(ColumnRef::new(name)))
            .collect(),
        filter: Some(filter),
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    })
}

/// The answer to a statement that wrote `rows` rows.
pub(super) fn wrote(rows: u64) -> Outcome {
    Outcome::Affected(rows)
}

/// The answer that reads back the one key `id`.
pub(super) fn key(id: i64) -> Outcome {
    row(vec![Value::I64(id)])
}

pub(in crate::exec::graph) fn rows(rows: Vec<Vec<Value>>) -> Outcome {
    Outcome::Rows(Box::new(ValueRows::new(rows)))
}

pub(in crate::exec::graph) fn row(values: Vec<Value>) -> Outcome {
    rows(vec![values])
}

/// Runs `graph` on `dialect`, answering each statement with the next of
/// `outcomes`, and returns the statements it ran.
pub(super) fn run(
    graph: &mut Graph,
    dialect: DialectId,
    outcomes: Vec<Outcome>,
) -> Result<Vec<Statement>, ResultError> {
    let mut outcomes = outcomes.into_iter();
    let mut ran = Vec::new();

    while let Some((statement, _)) = graph.next(dialect)? {
        ran.push(statement.clone());

        graph.feed(outcomes.next().expect("an outcome for each statement"))?;
    }

    assert!(outcomes.next().is_none(), "every outcome is asked for");

    Ok(ran)
}

/// The [`WriteError`] running `graph` on SQLite ends with.
pub(super) fn refused(graph: &mut Graph, outcomes: Vec<Outcome>) -> WriteError {
    match run(graph, DialectId::Sqlite, outcomes) {
        Err(ResultError::Write(error)) => error,
        other => panic!("expected a write error, not {other:?}"),
    }
}

pub(super) fn update_order(graph: &mut Graph, set: &[&'static str], links: &[Link]) -> NodeId {
    let set = set.iter().map(|column| (*column, ValueRef::Text("gift")));

    update_order_to(graph, set, links)
}

/// [`update_order`] with a value for each column it sets.
pub(super) fn update_order_to<'v>(
    graph: &mut Graph,
    set: impl IntoIterator<Item = (&'static str, ValueRef<'v>)>,
    links: &[Link],
) -> NodeId {
    graph
        .update::<Orders>(
            |key| {
                key.scalar(&7_i64);

                Ok(())
            },
            set,
            links,
        )
        .expect("a key")
}
