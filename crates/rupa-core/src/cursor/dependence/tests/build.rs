use super::*;
use crate::cursor::{CursorError, FieldKey, Keyset};
use crate::ir::{Aggregate, Direction, OrderBy, Select};
use crate::value::Value;

#[test]
fn a_child_key_fixes_the_parent_it_references() {
    for kind in [JoinKind::Inner, JoinKind::Left] {
        assert!(
            unique(&books_to_authors(kind), BOOK_AUTHOR, &[(0, "id")]),
            "{kind:?}"
        );
        assert!(
            unique(
                &books_to_authors(kind),
                BOOK_AUTHOR,
                &[(0, "author_id"), (0, "seq")]
            ),
            "{kind:?}"
        );
    }
}

#[test]
fn a_parent_key_leaves_its_children_open() {
    for kind in [JoinKind::Inner, JoinKind::Left] {
        let from = authors_to_books(kind);

        assert!(!unique(&from, AUTHOR_BOOK, &[(0, "id")]), "{kind:?}");
        assert!(!unique(&from, AUTHOR_BOOK, &[(1, "seq")]), "{kind:?}");
        assert!(
            unique(&from, AUTHOR_BOOK, &[(0, "id"), (1, "id")]),
            "{kind:?}"
        );
        assert!(
            unique(&from, AUTHOR_BOOK, &[(0, "id"), (1, "seq")]),
            "the parent's key and the child's number within it: {kind:?}"
        );
    }
}

#[test]
fn dependence_follows_a_chain_of_references() {
    let chain = from(
        Chapter::TABLE,
        vec![
            (
                JoinKind::Inner,
                Book::TABLE,
                eq(col(0, "book_id"), col(1, "id")),
            ),
            (
                JoinKind::Left,
                Author::TABLE,
                eq(col(1, "author_id"), col(2, "id")),
            ),
        ],
    );
    let sources = [
        SourceKeys::of::<Chapter>(),
        SourceKeys::of::<Book>(),
        SourceKeys::of::<Author>(),
    ];

    assert!(unique(&chain, &sources, &[(0, "id")]));
    assert!(!unique(&chain, &sources, &[(1, "id")]));
}

#[test]
fn a_join_on_a_parameter_fixes_the_row() {
    let one_author = from(
        Book::TABLE,
        vec![(
            JoinKind::Inner,
            Author::TABLE,
            eq(col(1, "id"), ExprNode::Param(Value::I64(7))),
        )],
    );

    assert!(unique(&one_author, BOOK_AUTHOR, &[(0, "id")]));
}

#[test]
fn a_nullable_unique_key_counts_once_an_inner_join_equates_it() {
    let by_slug = from(
        Author::TABLE,
        vec![(
            JoinKind::Inner,
            Book::TABLE,
            eq(col(1, "slug"), col(0, "code")),
        )],
    );
    let left_by_slug = from(
        Author::TABLE,
        vec![(
            JoinKind::Left,
            Book::TABLE,
            eq(col(1, "slug"), col(0, "code")),
        )],
    );
    let books = FromClause::Table(Book::TABLE);

    assert!(unique(&by_slug, AUTHOR_BOOK, &[(0, "id")]));
    assert!(unique(&left_by_slug, AUTHOR_BOOK, &[(0, "id")]));
    assert!(
        !unique(&books, &[SourceKeys::of::<Book>()], &[(0, "slug")]),
        "two books may both have no slug"
    );
}

#[test]
fn a_left_join_reading_an_open_source_is_not_fixed() {
    let open = from(
        Author::TABLE,
        vec![
            (
                JoinKind::Inner,
                Book::TABLE,
                eq(col(1, "author_id"), col(0, "id")),
            ),
            (
                JoinKind::Left,
                Chapter::TABLE,
                and(
                    eq(col(2, "id"), col(0, "id")),
                    eq(col(2, "code"), col(1, "slug")),
                ),
            ),
        ],
    );
    let sources = [
        SourceKeys::of::<Author>(),
        SourceKeys::of::<Book>(),
        SourceKeys::of::<Chapter>(),
    ];
    let keys = [ColumnRef::of(SourceId(0), "id")];
    let rows = fixed_by(&open, &sources, keys.iter(), |fixed| {
        [fixed.row(0), fixed.row(1), fixed.row(2)]
    });

    assert_eq!(
        rows,
        [true, false, false],
        "whether a chapter matches depends on the book"
    );
}

/// A select of `from` grouped by `group_by`, its fields, sorted by `keys`.
fn grouped(from: FromClause, group_by: Vec<ExprNode>, keys: &[ExprNode]) -> Select {
    let count = ExprNode::Aggregate(Box::new(Aggregate::count_rows()));

    Select {
        from,
        projection: group_by.iter().cloned().chain([count]).collect(),
        filter: None,
        group_by,
        having: None,
        order_by: keys
            .iter()
            .map(|key| OrderBy {
                expr: key.clone(),
                direction: Direction::Asc,
            })
            .collect(),
        limit: None,
        offset: None,
    }
}

#[test]
fn groups_sort_by_the_keys_that_determine_the_others() {
    const FIELDS: &[&str] = &["author_id", "name", "books"];
    const TYPES: &[FieldKey] = &[
        FieldKey::scalar::<i64>(),
        FieldKey::scalar::<String>(),
        FieldKey::scalar::<i64>(),
    ];
    let group_by = || vec![col(0, "author_id"), col(1, "name")];
    let keyset = |keys: &[ExprNode]| {
        Keyset::of_groups(
            &grouped(books_to_authors(JoinKind::Inner), group_by(), keys),
            BOOK_AUTHOR,
            FIELDS,
            TYPES,
        )
        .map(|_| ())
    };

    assert_eq!(keyset(&[col(0, "author_id")]), Ok(()));
    assert_eq!(keyset(&[col(1, "name"), col(0, "author_id")]), Ok(()));
    assert_eq!(keyset(&[col(1, "name")]), Err(CursorError::NotUnique));
}
