//! Tables and models of the rows nested in an order, and a short form of the
//! statements that write them.

use super::*;
use crate::capability::{CanDelete, CanInsert};
use crate::model::{Keys, Level, LoadField, insert_children, save_children};

/// Parcels of an order, whose key is an identity.
pub(super) struct Parcels;

impl Relation for Parcels {
    const TABLE: TableRef = TableRef::new("parcels");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column("id", SqlType::I64)
            .primary_key()
            .generated(Generated::Identity),
        column("order_id", SqlType::I64),
        column("code", SqlType::Text),
    ];
}

/// Scans of a parcel or of a line, whose key is an identity.
pub(super) struct Scans;

impl Relation for Scans {
    const TABLE: TableRef = TableRef::new("scans");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column("id", SqlType::I64)
            .primary_key()
            .generated(Generated::Identity),
        column("of", SqlType::I64),
        column("place", SqlType::Text),
    ];
}

impl CanInsert for Parcels {}
impl CanDelete for Parcels {}
impl CanInsert for Scans {}
impl CanInsert for Lines {}
impl CanDelete for Lines {}

/// A loaded field: the columns that link its children, and their select.
pub(super) struct Field {
    pub(super) link: &'static [(&'static str, &'static str)],
    pub(super) children: Select,
}

impl LoadField<()> for Field {
    fn link(&self) -> Vec<(&'static str, &'static str)> {
        self.link.to_vec()
    }

    fn children(&self) -> Select {
        self.children.clone()
    }

    fn begin(&'static self, _keys: Keys<'_>) -> Result<Option<Box<dyn Level<()>>>, ResultError> {
        Ok(None)
    }
}

/// The field of the rows of `table` linked by `link`.
pub(super) fn field(table: TableRef, link: &'static [(&'static str, &'static str)]) -> Field {
    Field {
        link,
        children: Select {
            from: FromClause::Table(table),
            projection: vec![ExprNode::Column(ColumnRef::new("loaded"))],
            filter: None,
            group_by: Vec::new(),
            having: None,
            order_by: Vec::new(),
            limit: None,
            offset: None,
        },
    }
}

pub(super) fn parcels() -> Field {
    field(Parcels::TABLE, &[("id", "order_id")])
}

pub(super) fn lines() -> Field {
    field(Lines::TABLE, &[("id", "order_id")])
}

/// The scans of a parcel.
fn parcel_scans() -> Field {
    field(Scans::TABLE, &[("id", "of")])
}

/// The scans of a line.
fn line_scans() -> Field {
    field(Scans::TABLE, &[("number", "of")])
}

/// A scan.
pub(super) struct Scan {
    pub(super) id: Option<i64>,
    pub(super) place: &'static str,
}

/// A parcel with its scans, which are inserted and updated.
pub(super) struct Parcel {
    pub(super) id: Option<i64>,
    pub(super) code: &'static str,
    pub(super) scans: Vec<Scan>,
}

/// A line with its scans, which are inserted and updated.
pub(super) struct ScannedLine {
    pub(super) number: i32,
    pub(super) scans: Vec<Scan>,
}

/// Writes the key of a row of one column.
fn write_id<'k>(id: Option<&'k i64>, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
    key.scalar(id.ok_or(KeyError::Missing)?);

    Ok(())
}

/// Writes the key of a line, whose order only its links know.
fn write_number<'k>(number: &'k i32, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
    key.scalar(&0_i64);
    key.scalar(number);

    Ok(())
}

impl KeyedModel<Scans> for Scan {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        write_id(self.id.as_ref(), key)
    }
}

impl NestedInsert<Scans> for Scan {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        Ok(graph.insert::<Scans>([("place", ValueRef::Text(self.place))], links))
    }
}

impl NestedUpdate<Scans> for Scan {
    fn update_in(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let set = [("place", ValueRef::Text(self.place))];

        graph.update::<Scans>(|key| self.write_key(key), set, links)
    }
}

impl KeyedModel<Parcels> for Parcel {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        write_id(self.id.as_ref(), key)
    }
}

impl NestedInsert<Parcels> for Parcel {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let parcel = graph.insert::<Parcels>([("code", ValueRef::Text(self.code))], links);

        insert_children::<Scans, _, _>(graph, parcel, &parcel_scans(), &self.scans)?;

        Ok(parcel)
    }
}

impl NestedUpdate<Parcels> for Parcel {
    fn update_in(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let set = [("code", ValueRef::Text(self.code))];
        let parcel = graph.update::<Parcels>(|key| self.write_key(key), set, links)?;

        save_children::<Scans, _, _>(graph, parcel, &parcel_scans(), &self.scans)?;

        Ok(parcel)
    }
}

impl KeyedModel<Lines> for ScannedLine {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        write_number(&self.number, key)
    }
}

impl NestedInsert<Lines> for ScannedLine {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let values = [("number", ValueRef::I32(self.number))];
        let line = graph.insert::<Lines>(values, links);

        insert_children::<Scans, _, _>(graph, line, &line_scans(), &self.scans)?;

        Ok(line)
    }
}

impl NestedUpdate<Lines> for ScannedLine {
    fn update_in(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let set = [("sku", ValueRef::Text("pen"))];
        let line = graph.update::<Lines>(|key| self.write_key(key), set, links)?;

        save_children::<Scans, _, _>(graph, line, &line_scans(), &self.scans)?;

        Ok(line)
    }
}

pub(super) fn scan(id: Option<i64>, place: &'static str) -> Scan {
    Scan { id, place }
}

pub(super) fn parcel(id: Option<i64>, code: &'static str) -> Parcel {
    let scans = Vec::new();

    Parcel { id, code, scans }
}

pub(super) fn line(number: i32) -> ScannedLine {
    let scans = Vec::new();

    ScannedLine { number, scans }
}

/// A graph that updates the order `7`, and what `add` adds below it.
pub(super) fn under_order(
    add: impl FnOnce(&mut Graph, NodeId) -> Result<(), ResultError>,
) -> Graph {
    let mut graph = Graph::default();
    let order = update_order(&mut graph, &["note"], &[]);

    add(&mut graph, order).expect("children that can be written");

    graph
}

/// The statements `graph` runs on `dialect` after the update of its order,
/// in short.
pub(super) fn below(graph: &mut Graph, dialect: DialectId, outcomes: Vec<Outcome>) -> Vec<String> {
    let answers = [Outcome::Affected(1)].into_iter().chain(outcomes).collect();
    let ran = run(graph, dialect, answers).expect("it runs");

    ran[1..].iter().map(short).collect()
}

/// `statement` as SQL with its values in place.
pub(super) fn short(statement: &Statement) -> String {
    let filtered = |filter: Option<&ExprNode>| filter.map_or_else(String::new, node);

    match statement {
        Statement::Insert(insert) => format!(
            "INSERT {} ({}) {}{}",
            insert.table,
            insert.columns.join(", "),
            list(&insert.rows, |row| format!("({})", list(row, node))),
            match &insert.returning {
                Some(columns) => format!(" RETURNING {}", list(columns, |c| c.name.to_owned())),
                None => String::new(),
            },
        ),
        Statement::Update(update) => format!(
            "UPDATE {} SET {} WHERE {}",
            update.table,
            list(&update.set, |(column, value)| format!(
                "{column} = {}",
                node(value)
            )),
            filtered(update.filter.as_ref()),
        ),
        Statement::Delete(delete) => {
            format!(
                "DELETE {} WHERE {}",
                delete.table,
                filtered(delete.filter.as_ref())
            )
        }
        Statement::Select(select) => format!(
            "SELECT {} FROM {} WHERE {}",
            list(&select.projection, node),
            match &select.from {
                FromClause::Table(table) => table.to_string(),
                FromClause::Join { base, joins } => format!("{base} + {}", joins.len()),
            },
            filtered(select.filter.as_ref()),
        ),
        other => panic!("a graph runs no {other:?}"),
    }
}

fn list<T>(items: &[T], short: impl Fn(&T) -> String) -> String {
    items.iter().map(short).collect::<Vec<_>>().join(", ")
}

fn node(expr: &ExprNode) -> String {
    match expr {
        ExprNode::Column(column) => column.name.to_owned(),
        ExprNode::Value(Value::I64(n)) => n.to_string(),
        ExprNode::Value(Value::I32(n)) => n.to_string(),
        ExprNode::Value(Value::Text(text)) => format!("'{text}'"),
        ExprNode::Binary(BinOp::Eq, a, b) => format!("{} = {}", node(a), node(b)),
        ExprNode::Binary(BinOp::And, a, b) => format!("{} AND {}", node(a), node(b)),
        ExprNode::Unary(UnOp::Not, inner) => format!("NOT {}", node(inner)),
        ExprNode::In {
            expr, list: items, ..
        } => format!("{} IN ({})", node(expr), list(items, node)),
        ExprNode::RowIn { left, rows } => format!(
            "({}) IN ({})",
            list(left, node),
            list(rows, |row| format!("({})", list(row, node))),
        ),
        ExprNode::Call(name, _) => format!("{name}()"),
        other => panic!("a graph builds no {other:?}"),
    }
}
