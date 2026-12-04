use super::*;
use crate::builder::{count_param, paged};
use crate::error::{ResultError, RowError};
use crate::exec::{Outcome, Step};
use crate::ir::{
    Aggregate, BinOp, ColumnRef, Direction, ExprNode, FromClause, OrderBy, Select, Statement,
    TableRef, Window,
};
use crate::query::{Output, Query};
use crate::row::{Row, ValueRows};
use crate::value::Value;

/// A row's width: how many columns its item decodes from.
#[derive(Debug, PartialEq)]
struct Width(usize);

impl crate::FromRow for Width {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Self(row.len()))
    }
}

/// `SELECT id FROM books WHERE id > 1 ORDER BY id`, cut to `page` if any.
fn books(page: Option<Page>) -> Select {
    let id = || ExprNode::Column(ColumnRef::new("id"));

    Select {
        from: FromClause::Table(TableRef::new("books")),
        projection: vec![id()],
        filter: Some(ExprNode::Binary(
            BinOp::Gt,
            Box::new(id()),
            Box::new(ExprNode::Param(Value::I64(1))),
        )),
        group_by: Vec::new(),
        having: None,
        order_by: vec![OrderBy {
            expr: id(),
            direction: Direction::Asc,
        }],
        limit: page.map(|p| count_param(p.limit)),
        offset: page.map(|p| count_param(p.offset)),
    }
}

fn outcome(rows: Vec<Vec<Value>>) -> Outcome {
    Outcome::Rows(Box::new(ValueRows::new(rows)))
}

fn select_of<R>(query: &Query<R>) -> &Select {
    match query.statement() {
        Statement::Select(select) => select,
        other => panic!("a paged query is a select, not {other:?}"),
    }
}

fn refusal<R>(query: &Query<R>) -> Option<PagedError> {
    match query.ensure_runnable() {
        Ok(()) => None,
        Err(ResultError::Paged(error)) => Some(error),
        Err(other) => panic!("refused for another reason: {other}"),
    }
}

fn done<R: crate::QueryResult>(query: Query<R>, rows: Vec<Vec<Value>>) -> R {
    match query.finish(outcome(rows)).expect("decodes") {
        Step::Done(result) => result,
        Step::Then(_) => panic!("the page should carry its total"),
    }
}

#[test]
fn has_next_compares_the_rows_seen_with_the_total() {
    let cases = [
        (Paged::new(vec![1, 2], 5, Page::first(2)), true),
        (Paged::new(vec![5], 5, Page::new(2, 4)), false),
        (Paged::new(vec![3, 4], 4, Page::new(2, 2)), false),
        (Paged::new(Vec::new(), 4, Page::new(2, 10)), false),
        (Paged::new(Vec::new(), 0, Page::first(2)), false),
    ];

    for (page, expected) in cases {
        assert_eq!(page.has_next(), expected, "{page:?}");
    }
}

#[test]
fn a_paged_select_selects_the_window_count_last() {
    let page = Page::new(2, 4);
    let query = paged::<i64>(books(Some(page)), None);
    let select = select_of(&query);
    let window = ExprNode::Aggregate(Box::new(Aggregate::count_rows().over(Window::Whole)));

    assert_eq!(refusal(&query), None);
    assert_eq!(query.counted(), Some(page));
    assert_eq!(select.projection.len(), 2);
    assert_eq!(select.projection.last(), Some(&window));
    assert_eq!(select.filter, books(None).filter);
}

#[test]
fn a_paged_select_after_a_cursor_is_refused() {
    let query = paged::<i64>(books(Some(Page::first(2))), Some(PagedError::AfterCursor));

    assert_eq!(refusal(&query), Some(PagedError::AfterCursor));
    assert_eq!(
        select_of(&query).filter,
        Some(ExprNode::Param(Value::Bool(false))),
        "a refused page matches nothing"
    );
}

#[test]
fn a_paged_select_without_a_limit_pages_every_row_from_its_offset() {
    let mut skipped = books(None);

    skipped.offset = Some(count_param(3));

    let cases = [
        (books(None), Page::new(u64::MAX, 0)),
        (skipped, Page::new(u64::MAX, 3)),
    ];

    for (select, page) in cases {
        let query = paged::<i64>(select, None);

        assert_eq!(refusal(&query), None);
        assert_eq!(query.counted(), Some(page));
        assert_eq!(select_of(&query).limit, None);
    }
}

#[test]
fn a_grouped_paged_select_counts_its_groups_with_the_window() {
    let mut grouped = books(Some(Page::first(2)));
    let mut having = books(Some(Page::first(2)));

    grouped
        .group_by
        .push(ExprNode::Column(ColumnRef::new("id")));
    having.having = Some(ExprNode::Param(Value::Bool(true)));

    for select in [grouped, having] {
        let query = paged::<i64>(select.clone(), None);
        let window = ExprNode::Aggregate(Box::new(Aggregate::count_rows().over(Window::Whole)));

        assert_eq!(refusal(&query), None);
        assert_eq!(select_of(&query).projection.last(), Some(&window));
        assert_eq!(select_of(&query).filter, select.filter);
    }
}

#[test]
fn a_grouped_page_past_the_end_counts_groups() {
    let mut grouped = books(Some(Page::new(2, 10)));

    grouped
        .group_by
        .push(ExprNode::Column(ColumnRef::new("id")));

    let query = paged::<i64>(grouped, None);
    let Step::Then(pending) = query.finish(outcome(Vec::new())).expect("decodes") else {
        panic!("a page past the end is counted");
    };
    let Statement::Count(counted) = pending.statement() else {
        panic!("groups are counted around the grouped select");
    };

    assert_eq!(
        counted.projection,
        [ExprNode::Aggregate(Box::new(Aggregate::count_rows()))]
    );
    assert_eq!(counted.group_by, [ExprNode::Column(ColumnRef::new("id"))]);
    assert!(counted.order_by.is_empty());
    assert_eq!((&counted.limit, &counted.offset), (&None, &None));
}

#[test]
fn an_unlimited_page_has_no_next_page() {
    let page = Page::new(u64::MAX, 2);
    let result = done(
        paged::<Width>(books(None), None),
        vec![vec![Value::I64(3), Value::I64(4)]],
    );

    assert!(!Paged::new(vec![1, 2], 4, page).has_next());
    assert_eq!(result.page, Page::new(u64::MAX, 0));
    assert_eq!(result.total, 4);
}

#[test]
fn items_decode_without_the_total_column() {
    let page = Page::first(2);
    let rows = vec![
        vec![Value::I64(2), Value::Text("x".into()), Value::I64(5)],
        vec![Value::I64(3), Value::Text("y".into()), Value::I64(5)],
    ];
    let result = done(paged::<Width>(books(Some(page)), None), rows);

    assert_eq!(result, Paged::new(vec![Width(2), Width(2)], 5, page));
}

#[test]
fn an_empty_first_page_counts_no_rows_without_a_second_statement() {
    let page = Page::first(2);
    let result = done(paged::<i64>(books(Some(page)), None), Vec::new());

    assert_eq!(result, Paged::new(Vec::new(), 0, page));
}

#[test]
fn a_page_past_the_end_is_counted_by_a_second_statement() {
    let cases = [Page::new(2, 10), Page::first(0)];

    for page in cases {
        let query = paged::<i64>(books(Some(page)), None);
        let Step::Then(pending) = query.finish(outcome(Vec::new())).expect("decodes") else {
            panic!("{page:?} has no row to carry its total");
        };
        let expected = crate::builder::counting(books(None));

        assert_eq!(pending.statement(), expected.statement(), "{page:?}");
        assert_eq!(pending.expect(), expected.expect());

        let Step::Done(result) = pending
            .resume(outcome(vec![vec![Value::I64(7)]]))
            .expect("a count")
        else {
            panic!("a count finishes the page");
        };

        assert_eq!(result, Paged::new(Vec::new(), 7, page));
    }
}

#[test]
fn decode_refuses_a_page_it_cannot_count() {
    let query = paged::<i64>(books(Some(Page::new(2, 10))), None);
    let mut rows = ValueRows::new(Vec::new());

    assert!(matches!(
        query.decode(Output::Rows(&mut rows)),
        Err(ResultError::Paged(PagedError::Uncounted))
    ));
}

#[test]
fn a_row_without_columns_is_refused() {
    let query = paged::<i64>(books(Some(Page::first(2))), None);

    assert!(matches!(
        query.finish(outcome(vec![Vec::new()])),
        Err(ResultError::Row(RowError::IndexOutOfRange {
            index: 0,
            len: 0
        }))
    ));
}

#[test]
fn a_page_needs_its_query() {
    let mut rows = ValueRows::new(Vec::new());

    assert!(matches!(
        <Paged<i64> as crate::QueryResult>::from_output(Output::Rows(&mut rows)),
        Err(ResultError::ShapeMismatch)
    ));
}
