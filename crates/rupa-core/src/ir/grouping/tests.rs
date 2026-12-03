use super::*;
use crate::ir::{
    Aggregate, AggregateFn, BinOp, ColumnRef, Delete, Direction, Join, JoinKind, OrderBy, SourceId,
    Statement, TableRef, Update, Window,
};
use crate::value::{SqlType, Value};

const BOOKS: TableRef = TableRef::new("books");

fn col(name: &'static str) -> ExprNode {
    ExprNode::Column(ColumnRef::new(name))
}

fn count(x: ExprNode) -> ExprNode {
    ExprNode::Aggregate(Box::new(Aggregate::count(x, false)))
}

fn sum(x: ExprNode) -> ExprNode {
    ExprNode::Aggregate(Box::new(Aggregate::sum(x, SqlType::I64)))
}

fn over() -> ExprNode {
    ExprNode::Aggregate(Box::new(Aggregate::count_rows().over(Window::Whole)))
}

fn gt(left: ExprNode, right: i64) -> ExprNode {
    ExprNode::Binary(
        BinOp::Gt,
        Box::new(left),
        Box::new(ExprNode::Param(Value::I64(right))),
    )
}

fn select(projection: Vec<ExprNode>) -> Select {
    Select {
        from: FromClause::Table(BOOKS),
        projection,
        filter: None,
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    }
}

fn check(select: Select) -> Result<(), SourceError> {
    Statement::Select(select).check_sources()
}

fn misplaced(function: AggregateFn, clause: Clause) -> Result<(), SourceError> {
    Err(SourceError::MisplacedAggregate { function, clause })
}

#[test]
fn a_grouped_select_reads_keys_and_aggregates() {
    let grouped = Select {
        group_by: vec![col("author_id")],
        having: Some(gt(count(col("id")), 5)),
        order_by: vec![OrderBy {
            expr: sum(col("pages")),
            direction: Direction::Desc,
        }],
        ..select(vec![col("author_id"), count(col("id")), over()])
    };
    let whole = select(vec![count(col("id")), sum(col("pages"))]);
    let windowed = select(vec![col("id"), over()]);

    assert!(grouped.is_grouped());
    assert!(whole.is_grouped());
    assert!(!windowed.is_grouped());
    assert_eq!(check(grouped), Ok(()));
    assert_eq!(check(whole), Ok(()));
    assert_eq!(check(windowed), Ok(()));
}

#[test]
fn a_grouped_select_refuses_an_ungrouped_column() {
    let ungrouped = SourceError::UngroupedColumn {
        column: "title",
        row_source: SourceId(0),
    };
    let projected = Select {
        group_by: vec![col("author_id")],
        ..select(vec![col("title")])
    };
    let beside_an_aggregate = select(vec![col("title"), count(col("id"))]);
    let in_having = Select {
        having: Some(ExprNode::Binary(
            BinOp::Eq,
            Box::new(col("title")),
            Box::new(ExprNode::Param(Value::Text("x".into()))),
        )),
        ..select(vec![count(col("id"))])
    };
    let ordered = Select {
        group_by: vec![col("author_id")],
        order_by: vec![OrderBy {
            expr: col("title"),
            direction: Direction::Asc,
        }],
        ..select(vec![col("author_id")])
    };

    for statement in [projected, beside_an_aggregate, in_having, ordered] {
        assert_eq!(check(statement), Err(ungrouped.clone()));
    }
}

#[test]
fn aggregates_are_refused_where_rows_are_read() {
    let filtered = Select {
        filter: Some(gt(count(col("id")), 1)),
        ..select(vec![count(col("id"))])
    };
    let keyed = Select {
        group_by: vec![count(col("id"))],
        ..select(vec![count(col("id"))])
    };
    let limited = Select {
        limit: Some(count(col("id"))),
        ..select(vec![count(col("id"))])
    };
    let joined = Select {
        from: FromClause::Join {
            base: BOOKS,
            joins: vec![Join {
                kind: JoinKind::Inner,
                table: BOOKS,
                on: gt(sum(col("id")), 1),
            }],
        },
        ..select(vec![count(col("id"))])
    };
    let nested = select(vec![sum(count(col("id")))]);
    let windowed_having = Select {
        having: Some(gt(over(), 1)),
        ..select(vec![count(col("id"))])
    };

    assert_eq!(
        check(filtered),
        misplaced(AggregateFn::Count, Clause::Filter)
    );
    assert_eq!(check(keyed), misplaced(AggregateFn::Count, Clause::GroupBy));
    assert_eq!(
        check(limited),
        misplaced(AggregateFn::Count, Clause::Paging)
    );
    assert_eq!(
        check(joined),
        misplaced(AggregateFn::Sum, Clause::JoinCondition)
    );
    assert_eq!(
        check(nested),
        misplaced(AggregateFn::Count, Clause::Aggregate)
    );
    assert_eq!(
        check(windowed_having),
        misplaced(AggregateFn::Count, Clause::Having)
    );
}

#[test]
fn writes_refuse_aggregates() {
    let update = Statement::Update(Update {
        table: BOOKS,
        set: vec![("pages", count(col("id")))],
        filter: None,
    });
    let delete = Statement::Delete(Delete {
        table: BOOKS,
        filter: Some(gt(count(col("id")), 1)),
    });

    assert_eq!(
        update.check_sources(),
        misplaced(AggregateFn::Count, Clause::Write)
    );
    assert_eq!(
        delete.check_sources(),
        misplaced(AggregateFn::Count, Clause::Write)
    );
}
