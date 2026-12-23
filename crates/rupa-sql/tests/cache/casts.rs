//! Casts to custom types that share a base type get shapes of their own.

use rupa_core::SqlType;
use rupa_core::custom::CustomType;
use rupa_core::dialect::Postgres;
use rupa_core::ir::{BinOp, ColumnRef, ExprNode, Statement};
use rupa_core::schema::ColumnType;
use rupa_sql::RenderCache;

use super::{check, select_a_where, stats};

/// An enum without a PostgreSQL type.
static LABELS: CustomType = CustomType::enumeration(&["a", "b"]);

/// A set of the labels of [`LABELS`], which has no PostgreSQL type either.
static LABEL_SET: CustomType = CustomType::set(&LABELS);

/// An array of `INTEGER`.
static INTS: CustomType = CustomType::array(SqlType::I32, ColumnType::Int);

/// An array of `BIGINT`.
static BIGS: CustomType = CustomType::array(SqlType::I64, ColumnType::BigInt);

/// `SELECT a FROM t WHERE a = CAST(a AS <ty>)`.
fn cast_to(ty: &'static CustomType) -> Statement {
    select_a_where(ExprNode::Binary(
        BinOp::Eq,
        Box::new(ExprNode::Column(ColumnRef::new("a"))),
        Box::new(ExprNode::Cast(
            Box::new(ExprNode::Column(ColumnRef::new("a"))),
            SqlType::Custom(ty),
        )),
    ))
}

#[test]
fn casts_to_a_set_and_to_its_enum_get_separate_shapes() {
    let cache = RenderCache::new(64);

    check(&cache, &cast_to(&LABELS), &Postgres);
    check(&cache, &cast_to(&LABEL_SET), &Postgres);

    assert_eq!(stats(&cache), (0, 2, 0));
}

#[test]
fn casts_to_arrays_of_other_elements_get_separate_shapes() {
    let cache = RenderCache::new(64);

    check(&cache, &cast_to(&INTS), &Postgres);
    check(&cache, &cast_to(&BIGS), &Postgres);

    assert_eq!(stats(&cache), (0, 2, 0));
}
