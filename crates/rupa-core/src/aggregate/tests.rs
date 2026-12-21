//! Tests of the aggregate functions.

use super::*;
use crate::column::{Column, ColumnMeta, JsonKind, Scalar};
use crate::entity::Relation;
use crate::ir::{AggregateArg, AggregateFn, BinOp, ColumnRef, TableRef};
use crate::scope::WithinGroup;
use crate::value::{SqlType, Value};

struct Book;

impl Book {
    const ID: Column<Book, i64, Scalar> = Column::scalar_in(BOOKS, "id");
    const PAGES: Column<Book, Option<i32>, Scalar> = Column::scalar_in(BOOKS, "pages");
    const TITLE: Column<Book, String, Scalar> = Column::scalar_in(BOOKS, "title");
}

const BOOKS: TableRef = TableRef::new("books");

impl Relation for Book {
    const TABLE: TableRef = BOOKS;
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

fn column(name: &'static str) -> ExprNode {
    ExprNode::Column(ColumnRef::new(name).in_table(BOOKS))
}

fn aggregate_of<T, S>(expr: Expr<T, S>) -> Aggregate {
    match expr.into_node() {
        ExprNode::Aggregate(aggregate) => *aggregate,
        other => panic!("expected an aggregate, got {other:?}"),
    }
}

fn having<E, X: IntoExpr<bool, Scope: WithinGroup<E>>>(x: X) -> ExprNode {
    x.into_node()
}

#[test]
fn each_function_fixes_its_result_type() {
    let cases = [
        (
            aggregate_of(count(Book::ID)),
            AggregateFn::Count,
            SqlType::I64,
        ),
        (
            aggregate_of(sum(Book::PAGES)),
            AggregateFn::Sum,
            SqlType::I64,
        ),
        (
            aggregate_of(avg(Book::PAGES)),
            AggregateFn::Avg,
            SqlType::F64,
        ),
        (
            aggregate_of(min(Book::TITLE)),
            AggregateFn::Min,
            SqlType::Text,
        ),
        (
            aggregate_of(max(Book::PAGES)),
            AggregateFn::Max,
            SqlType::I32,
        ),
    ];

    for (aggregate, function, ty) in cases {
        assert_eq!(aggregate.function, function);
        assert_eq!(aggregate.ty, ty, "{function:?}");
        assert_eq!(aggregate.window, None);
    }
}

#[test]
fn count_reads_values_distinct_values_or_rows() {
    let value = aggregate_of(count(Book::PAGES));
    let distinct = aggregate_of(count_distinct(Book::TITLE));
    let rows = aggregate_of(count_all().expr());

    assert_eq!(value.arg, AggregateArg::Value(column("pages")));
    assert_eq!(distinct.arg, AggregateArg::Distinct(column("title")));
    assert_eq!(rows.arg, AggregateArg::Rows);
}

#[test]
fn count_takes_json_columns_and_paths() {
    let tags: Column<Book, Vec<String>, JsonKind> = Column::json_in(BOOKS, "tags");
    let path = aggregate_of(count(tags.path("first").json()));

    assert_eq!(
        aggregate_of(count(tags)).arg,
        AggregateArg::Value(column("tags"))
    );
    assert!(matches!(
        path.arg,
        AggregateArg::Value(ExprNode::JsonPath { .. })
    ));
}

#[test]
fn a_function_generic_over_operations_counts_its_operand() {
    fn counted<X: ExprOps<Scope: RowScope>>(x: X) -> Expr<i64, Of<X>> {
        count(x)
    }

    assert_eq!(
        aggregate_of(counted(Book::PAGES)).arg,
        AggregateArg::Value(column("pages"))
    );
}

#[test]
fn count_all_over_is_a_whole_window() {
    let windowed = aggregate_of(count_all().over());

    assert_eq!(windowed.window, Some(Window::Whole));
    assert_eq!(windowed.arg, AggregateArg::Rows);
}

#[test]
fn integer_sums_are_marked_for_a_bigint_cast() {
    assert!(aggregate_of(sum(Book::ID)).is_integer_sum());
    assert!(!aggregate_of(max(Book::ID)).is_integer_sum());
}

#[test]
fn having_takes_aggregates_values_and_keys_of_the_relation() {
    let compared = having::<Book, _>(count(Book::ID).gt(5));
    let mixed = having::<Book, _>(sum(Book::PAGES).ge(10).and(Book::TITLE.eq("x")));
    let rows = having::<Book, _>(count_all().lt(sum(Book::ID)));

    let ExprNode::Binary(BinOp::Gt, left, right) = compared else {
        panic!("expected a comparison");
    };
    assert!(matches!(*left, ExprNode::Aggregate(_)));
    assert_eq!(*right, ExprNode::Value(Value::I64(5)));
    assert!(mixed.has_group_aggregate());
    assert!(rows.has_group_aggregate());
}
