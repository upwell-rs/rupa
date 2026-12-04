use super::plan::{Plan, presence_column, present, shift};
use crate::column::{ColumnMeta, StorageKind};
use crate::entity::Relation;
use crate::error::ResultError;
use crate::ir::{BinOp, ColumnRef, ExprNode, PathSeg, SourceId, TableRef};
use crate::row::Row;
use crate::value::{SqlType, Value};

const fn meta(name: &'static str, nullable: bool) -> ColumnMeta {
    ColumnMeta::new(name, name, StorageKind::Scalar, SqlType::I64, nullable)
}

struct Keyed;

impl Relation for Keyed {
    const TABLE: TableRef = TableRef::new("keyed");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        meta("note", true),
        meta("code", false),
        meta("id", false).primary_key(),
    ];
}

struct Nullable;

impl Relation for Nullable {
    const TABLE: TableRef = TableRef::new("nullable");
    const ID_COLUMNS: &'static [&'static str] = &[];
    const COLUMNS: &'static [ColumnMeta] = &[meta("note", true)];
}

struct Keyless;

impl Relation for Keyless {
    const TABLE: TableRef = TableRef::new("keyless");
    const ID_COLUMNS: &'static [&'static str] = &[];
    const COLUMNS: &'static [ColumnMeta] = &[meta("note", true), meta("code", false)];
}

fn column(source: u16, name: &'static str) -> ExprNode {
    ExprNode::Column(ColumnRef::of(SourceId(source), name))
}

#[test]
fn presence_is_the_id_or_else_the_first_not_null_column() {
    assert_eq!(presence_column::<Keyed>(), Some(2));
    assert_eq!(presence_column::<Keyless>(), Some(1));
    assert_eq!(presence_column::<Nullable>(), None);
}

#[test]
fn a_table_without_a_presence_column_still_builds_its_plan_code() {
    let presence: fn(&mut Plan, SourceId) = Plan::presence::<Nullable>;
    let present: fn(&dyn Row, usize) -> Result<bool, ResultError> = present::<Nullable>;

    let _ = (presence, present);
}

#[test]
fn shift_renumbers_every_column_a_condition_reads() {
    let mut on = ExprNode::Binary(
        BinOp::And,
        Box::new(ExprNode::Binary(
            BinOp::Eq,
            Box::new(column(0, "id")),
            Box::new(column(2, "owner_id")),
        )),
        Box::new(ExprNode::JsonPath {
            column: ColumnRef::of(SourceId(1), "meta"),
            path: vec![PathSeg::Key("a")],
            as_text: true,
        }),
    );
    let expected = ExprNode::Binary(
        BinOp::And,
        Box::new(ExprNode::Binary(
            BinOp::Eq,
            Box::new(column(3, "id")),
            Box::new(column(5, "owner_id")),
        )),
        Box::new(ExprNode::JsonPath {
            column: ColumnRef::of(SourceId(4), "meta"),
            path: vec![PathSeg::Key("a")],
            as_text: true,
        }),
    );

    shift(&mut on, 3);

    assert_eq!(on, expected);
}

#[test]
fn shift_by_zero_leaves_the_condition() {
    let mut on = ExprNode::Binary(
        BinOp::Eq,
        Box::new(column(1, "id")),
        Box::new(ExprNode::Value(Value::I64(1))),
    );
    let expected = on.clone();

    shift(&mut on, 0);

    assert_eq!(on, expected);
}
