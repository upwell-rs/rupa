use super::*;
use crate::ir::{
    BinOp, ConflictTarget, Delete, Direction, DslCall, DslFnDef, Join, JoinKind, OrderBy, PathSeg,
    RawPart, RawSql, Subquery, SubqueryKind, UnOp, Update,
};
use crate::value::{SqlType, Value};

const USERS: TableRef = TableRef::with_schema("app", "users");
const POSTS: TableRef = TableRef::new("posts");
const UNQUALIFIED_USERS: TableRef = TableRef::new("users");

static IDENTITY: DslFnDef = DslFnDef {
    name: "identity",
    lower: |_, mut args| Ok(args.remove(0)),
    eval: None,
};

/// Column `name` of source `source`, recorded as belonging to `table`.
fn col(source: u16, table: TableRef, name: &'static str) -> ColumnRef {
    ColumnRef::of(SourceId(source), name).in_table(table)
}

fn node(column: ColumnRef) -> ExprNode {
    ExprNode::Column(column)
}

fn eq(left: ExprNode, right: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::Eq, Box::new(left), Box::new(right))
}

fn five() -> ExprNode {
    ExprNode::Param(Value::I64(5))
}

fn select(from: FromClause, filter: ExprNode) -> Statement {
    Statement::Select(Select {
        from,
        projection: vec![node(ColumnRef::new("id"))],
        filter: Some(filter),
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    })
}

fn users_join_posts(on: ExprNode) -> FromClause {
    FromClause::Join {
        base: USERS,
        joins: vec![Join {
            kind: JoinKind::Inner,
            table: POSTS,
            on,
        }],
    }
}

fn foreign(
    column: &'static str,
    table: TableRef,
    source: u16,
    sources: &[TableRef],
) -> SourceError {
    SourceError::ForeignColumn {
        column,
        table,
        row_source: SourceId(source),
        sources: sources.into(),
    }
}

fn insert(on_conflict: Option<OnConflict>, returning: Option<Vec<ColumnRef>>) -> Insert {
    Insert {
        table: USERS,
        columns: vec!["id", "email"],
        rows: vec![vec![five(), ExprNode::Param(Value::Text("a".into()))]],
        returning,
        on_conflict,
    }
}

fn upsert_setting(value: ExprNode) -> Statement {
    let conflict = OnConflict::new(
        ConflictTarget::Columns(vec!["id"]),
        ConflictAction::Update(vec![("email", value)]),
    );

    Statement::Insert(insert(Some(conflict), None))
}

#[test]
fn check_sources_passes_columns_of_the_statements_own_table() {
    let filter = eq(node(col(0, USERS, "id")), five());
    let untabled = eq(node(ColumnRef::new("id")), five());

    assert_eq!(
        select(FromClause::Table(USERS), filter).check_sources(),
        Ok(())
    );
    assert_eq!(
        select(FromClause::Table(USERS), untabled).check_sources(),
        Ok(())
    );
}

#[test]
fn check_sources_refuses_a_filter_on_another_tables_column() {
    let statement = select(
        FromClause::Table(USERS),
        eq(node(col(0, POSTS, "id")), five()),
    );

    assert_eq!(
        statement.check_sources(),
        Err(foreign("id", POSTS, 0, &[USERS]))
    );
}

#[test]
fn check_sources_compares_the_schema_too() {
    let statement = select(
        FromClause::Table(USERS),
        eq(node(col(0, UNQUALIFIED_USERS, "id")), five()),
    );

    assert_eq!(
        statement.check_sources(),
        Err(foreign("id", UNQUALIFIED_USERS, 0, &[USERS]))
    );
}

#[test]
fn check_sources_finds_foreign_columns_inside_every_expression_kind() {
    let post = || node(col(0, POSTS, "id"));
    let nested = [
        ExprNode::Unary(UnOp::IsNull, Box::new(post())),
        ExprNode::Cast(Box::new(post()), SqlType::Text),
        ExprNode::VarCharCast(Box::new(post()), 8),
        ExprNode::RawOp("||", Box::new(five()), Box::new(post())),
        ExprNode::In {
            expr: Box::new(five()),
            list: vec![five(), post()],
            negated: false,
        },
        ExprNode::Call("lower", vec![post()]),
        ExprNode::Dsl(DslCall {
            def: &IDENTITY,
            args: vec![post()],
        }),
        ExprNode::JsonPath {
            column: col(0, POSTS, "meta"),
            path: vec![PathSeg::Key("a")],
            as_text: true,
        },
    ];

    for filter in nested {
        let statement = select(FromClause::Table(USERS), filter.clone());

        assert!(
            statement.check_sources().is_err(),
            "{filter:?} names a column of `posts`"
        );
    }
}

#[test]
fn check_sources_covers_projection_order_and_paging() {
    let base = || Select {
        from: FromClause::Table(USERS),
        projection: vec![node(ColumnRef::new("id"))],
        filter: None,
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    };
    let expected = Err(foreign("id", POSTS, 0, &[USERS]));
    let projected = Select {
        projection: vec![node(col(0, POSTS, "id"))],
        ..base()
    };
    let grouped = Select {
        group_by: vec![node(col(0, POSTS, "id"))],
        ..base()
    };
    let ordered = Select {
        order_by: vec![OrderBy {
            expr: node(col(0, POSTS, "id")),
            direction: Direction::Asc,
        }],
        ..base()
    };
    let limited = Select {
        limit: Some(node(col(0, POSTS, "id"))),
        ..base()
    };
    let offset = Select {
        offset: Some(node(col(0, POSTS, "id"))),
        ..base()
    };

    assert_eq!(Statement::Select(base()).check_sources(), Ok(()));

    for statement in [projected, grouped, ordered, limited, offset] {
        assert_eq!(
            Statement::Select(statement.clone()).check_sources(),
            expected
        );
        assert_eq!(Statement::Exists(statement).check_sources(), expected);
    }
}

#[test]
fn check_sources_passes_columns_of_each_joined_source() {
    let on = eq(node(col(1, POSTS, "user_id")), node(col(0, USERS, "id")));
    let filter = eq(node(col(1, POSTS, "id")), five());

    assert_eq!(select(users_join_posts(on), filter).check_sources(), Ok(()));
}

#[test]
fn check_sources_refuses_a_joined_tables_column_on_another_source() {
    let on = eq(node(col(1, POSTS, "user_id")), node(col(0, USERS, "id")));
    let plain = select(
        users_join_posts(on.clone()),
        eq(node(col(0, POSTS, "id")), five()),
    );
    let in_on = select(
        users_join_posts(eq(node(col(1, USERS, "id")), node(col(0, USERS, "id")))),
        eq(five(), five()),
    );

    assert_eq!(
        plain.check_sources(),
        Err(foreign("id", POSTS, 0, &[USERS, POSTS]))
    );
    assert_eq!(
        in_on.check_sources(),
        Err(foreign("id", USERS, 1, &[USERS, POSTS]))
    );
}

#[test]
fn check_sources_passes_self_joins_and_leaves_unknown_sources_to_the_backend() {
    let self_join = FromClause::Join {
        base: USERS,
        joins: vec![Join {
            kind: JoinKind::Left,
            table: USERS,
            on: eq(node(col(1, USERS, "id")), node(col(0, USERS, "manager_id"))),
        }],
    };
    let unknown = eq(node(col(3, POSTS, "id")), five());

    assert_eq!(
        select(self_join, eq(five(), five())).check_sources(),
        Ok(())
    );
    assert_eq!(
        select(FromClause::Table(USERS), unknown).check_sources(),
        Ok(())
    );
}

#[test]
fn check_sources_covers_update_assignments_and_filter() {
    let update = |value: ExprNode, filter: ExprNode| {
        Statement::Update(Update {
            table: USERS,
            set: vec![("email", value)],
            filter: Some(filter),
        })
    };
    let own = || node(col(0, USERS, "email"));
    let other = || node(col(0, POSTS, "title"));
    let expected = Err(foreign("title", POSTS, 0, &[USERS]));

    assert_eq!(update(own(), eq(own(), five())).check_sources(), Ok(()));
    assert_eq!(update(other(), eq(own(), five())).check_sources(), expected);
    assert_eq!(update(own(), eq(other(), five())).check_sources(), expected);
}

#[test]
fn check_sources_covers_delete_filters() {
    let delete = |filter: ExprNode| {
        Statement::Delete(Delete {
            table: USERS,
            filter: Some(filter),
        })
    };

    assert_eq!(
        delete(eq(node(col(0, USERS, "id")), five())).check_sources(),
        Ok(())
    );
    assert_eq!(
        delete(eq(node(col(0, POSTS, "id")), five())).check_sources(),
        Err(foreign("id", POSTS, 0, &[USERS]))
    );
}

#[test]
fn check_sources_covers_insert_values_conflict_assignments_and_returning() {
    let mut in_values = insert(None, None);

    in_values.rows[0][0] = node(col(0, POSTS, "id"));

    let expected = Err(foreign("id", POSTS, 0, &[USERS]));
    let excluded = upsert_setting(ExprNode::Excluded("email"));
    let existing = upsert_setting(node(col(0, USERS, "email")));
    let other = upsert_setting(node(col(0, POSTS, "id")));
    let returning = Statement::Insert(insert(None, Some(vec![col(0, POSTS, "id")])));

    assert_eq!(excluded.check_sources(), Ok(()));
    assert_eq!(existing.check_sources(), Ok(()));
    assert_eq!(other.check_sources(), expected);
    assert_eq!(returning.check_sources(), expected);
    assert_eq!(Statement::Insert(in_values).check_sources(), expected);
}

#[test]
fn check_sources_passes_raw_sql() {
    let raw = Statement::Raw(RawSql {
        parts: vec![RawPart::Sql("SELECT 1")],
    });

    assert_eq!(raw.check_sources(), Ok(()));
}

#[test]
fn a_foreign_column_names_the_column_its_table_and_the_sources() {
    let error = foreign("id", POSTS, 0, &[USERS, POSTS]);
    let missing = foreign("id", POSTS, 4, &[USERS]);

    assert_eq!(
        error.to_string(),
        "column `id` of table `posts` is used on row source 0 (`app.users`); the statement reads `app.users`, `posts`"
    );
    assert_eq!(
        missing.to_string(),
        "column `id` of table `posts` is used on row source 4 (no such source); the statement reads `app.users`"
    );
}

#[test]
fn check_sources_checks_a_subquery_against_its_own_sources() {
    let nested = |filter| select(FromClause::Table(POSTS), filter);
    let within = |kind, filter| {
        let subquery = ExprNode::Subquery(Box::new(Subquery::new(kind, nested(filter))));

        select(FromClause::Table(USERS), subquery)
    };
    let posts_id = || eq(node(col(0, POSTS, "id")), five());
    let users_id = || eq(node(col(0, USERS, "id")), five());

    assert_eq!(
        within(SubqueryKind::Exists, posts_id()).check_sources(),
        Ok(()),
        "a column of the subquery's own table"
    );
    assert_eq!(
        within(SubqueryKind::Exists, users_id()).check_sources(),
        Err(foreign("id", USERS, 0, &[POSTS])),
        "a column of the enclosing statement's table"
    );
    assert_eq!(
        within(SubqueryKind::In(node(col(0, POSTS, "id"))), posts_id()).check_sources(),
        Err(foreign("id", POSTS, 0, &[USERS])),
        "the tested expression belongs to the enclosing statement"
    );
}

/// `kind` over a select of posts filtered by `filter`.
fn posts_subquery(kind: SubqueryKind, filter: ExprNode) -> ExprNode {
    ExprNode::Subquery(Box::new(Subquery::new(
        kind,
        select(FromClause::Table(POSTS), filter),
    )))
}

#[test]
fn check_sources_checks_an_outer_column_against_the_statement_it_reads() {
    let correlated = |outer: ColumnRef| {
        let filter = eq(node(col(0, POSTS, "user_id")), node(outer));

        select(
            FromClause::Table(USERS),
            posts_subquery(SubqueryKind::Exists, filter),
        )
    };

    assert_eq!(
        correlated(col(0, USERS, "id").outer()).check_sources(),
        Ok(()),
        "a column of the enclosing statement's table"
    );
    assert_eq!(
        correlated(col(0, POSTS, "id").outer()).check_sources(),
        Err(foreign("id", POSTS, 0, &[USERS])),
        "an outer column of a table the enclosing statement does not read"
    );
    assert_eq!(
        correlated(col(0, USERS, "id").outer().outer()).check_sources(),
        Err(SourceError::NoEnclosingStatement {
            column: "id",
            depth: 2,
        }),
        "an outer column past the outermost statement"
    );
}

#[test]
fn check_sources_reads_two_levels_out_from_a_nested_subquery() {
    let innermost = |outer: ColumnRef| eq(node(col(0, POSTS, "id")), node(outer));
    let statement = |outer| {
        let middle = ExprNode::Binary(
            BinOp::And,
            Box::new(eq(node(col(0, POSTS, "id")), five())),
            Box::new(posts_subquery(SubqueryKind::Exists, innermost(outer))),
        );

        select(
            FromClause::Table(USERS),
            posts_subquery(SubqueryKind::Exists, middle),
        )
    };

    assert_eq!(
        statement(col(0, USERS, "id").outer().outer()).check_sources(),
        Ok(()),
        "two levels out is the users select"
    );
    assert_eq!(
        statement(col(0, USERS, "id").outer()).check_sources(),
        Err(foreign("id", USERS, 0, &[POSTS])),
        "one level out is the posts subquery"
    );
}

#[test]
fn check_sources_refuses_an_outer_column_at_the_top_and_in_an_insert() {
    let top = select(
        FromClause::Table(USERS),
        eq(node(col(0, USERS, "id").outer()), five()),
    );
    let reads_the_row = eq(node(col(0, POSTS, "id")), node(col(0, USERS, "id").outer()));
    let upsert = upsert_setting(posts_subquery(
        SubqueryKind::Scalar(SqlType::Text),
        reads_the_row,
    ));

    assert_eq!(
        top.check_sources(),
        Err(SourceError::NoEnclosingStatement {
            column: "id",
            depth: 1,
        })
    );
    assert_eq!(
        upsert.check_sources(),
        Err(SourceError::InsertCorrelation { column: "id" })
    );
}
