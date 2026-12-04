use super::*;
use crate::ir::{
    Aggregate, AggregateFn, BinOp, ColumnRef, Delete, Direction, Join, JoinKind, OrderBy, SourceId,
    Statement, Subquery, SubqueryKind, TableRef, Update, Window,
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

#[test]
fn a_grouped_primary_key_determines_its_tables_columns() {
    const ID: &[&str] = &["id"];
    const A_B: &[&str] = &["a", "b"];
    const BOOKS_BY_ID: TableRef = TableRef::new("books").with_primary_key(&ID);
    const AUTHORS: TableRef = TableRef::new("authors").with_primary_key(&ID);
    const PAIRS: TableRef = TableRef::new("pairs").with_primary_key(&A_B);
    let at = |source, name| ExprNode::Column(ColumnRef::of(SourceId(source), name));
    let joined = |group_by, projection| Select {
        from: FromClause::Join {
            base: BOOKS_BY_ID,
            joins: vec![Join {
                kind: JoinKind::Left,
                table: AUTHORS,
                on: ExprNode::Binary(
                    BinOp::Eq,
                    Box::new(at(1, "id")),
                    Box::new(at(0, "author_id")),
                ),
            }],
        },
        group_by,
        ..select(projection)
    };
    let ungrouped = |column, source| {
        Err(SourceError::UngroupedColumn {
            column,
            row_source: SourceId(source),
        })
    };
    let by_id = Select {
        from: FromClause::Table(BOOKS_BY_ID),
        group_by: vec![col("id")],
        having: Some(gt(col("pages"), 1)),
        order_by: vec![OrderBy {
            expr: col("title"),
            direction: Direction::Asc,
        }],
        ..select(vec![col("title"), count(col("id"))])
    };
    let unknown_key = Select {
        group_by: vec![col("id")],
        ..select(vec![col("title")])
    };
    let pair = |group_by| Select {
        from: FromClause::Table(PAIRS),
        group_by,
        ..select(vec![col("label")])
    };

    assert_eq!(check(by_id), Ok(()));
    assert_eq!(check(unknown_key), ungrouped("title", 0));
    assert_eq!(check(pair(vec![col("a")])), ungrouped("label", 0));
    assert_eq!(check(pair(vec![col("b"), col("a")])), Ok(()));
    assert_eq!(
        check(joined(
            vec![at(1, "id")],
            vec![at(1, "name"), count(at(0, "id"))]
        )),
        Ok(())
    );
    assert_eq!(
        check(joined(vec![at(1, "id")], vec![at(0, "title")])),
        ungrouped("title", 0)
    );
    assert_eq!(
        check(joined(
            vec![at(0, "id")],
            vec![at(0, "title"), at(1, "name")]
        )),
        ungrouped("name", 1)
    );
    assert_eq!(
        check(joined(
            vec![at(0, "id"), at(1, "id")],
            vec![at(0, "title"), at(1, "name")]
        )),
        Ok(())
    );
}

/// A grouped select of books projecting an `EXISTS` over books whose
/// filter reads the enclosing statement's column `outer`.
fn grouped_with_correlated(outer: &'static str) -> Select {
    let correlated = Select {
        filter: Some(ExprNode::Binary(
            BinOp::Eq,
            Box::new(col("id")),
            Box::new(ExprNode::Column(ColumnRef::new(outer).outer())),
        )),
        ..select(vec![col("id")])
    };
    let exists = ExprNode::Subquery(Box::new(Subquery::new(
        SubqueryKind::Exists,
        Statement::Select(correlated),
    )));

    Select {
        group_by: vec![col("author_id")],
        ..select(vec![col("author_id"), exists])
    }
}

#[test]
fn a_correlated_subquery_reads_only_the_groups_keys() {
    assert_eq!(
        check(grouped_with_correlated("author_id")),
        Ok(()),
        "a key of the enclosing group"
    );
    assert_eq!(
        check(grouped_with_correlated("title")),
        Err(SourceError::UngroupedColumn {
            column: "title",
            row_source: SourceId(0),
        }),
        "a column the enclosing group does not determine"
    );
}
