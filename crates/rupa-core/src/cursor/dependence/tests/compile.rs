use super::*;
use crate::join::Rel;

/// The relation of a book to its author, as `#[column(references = ..)]`
/// declares it.
struct BookAuthor;

impl RelationKey for BookAuthor {
    const EDGE: RelationEdge =
        RelationEdge::new(Book::TABLE, &["author_id"], Author::TABLE, &["id"]);
}

/// [`cursor_unique`] over `sources` joined by `joins`, with buffers to
/// spare.
fn checked(
    sources: &[SourceKeys],
    joins: &[JoinShape<'_>],
    kind: RowKind,
    keys: &[GroupKey<'_>],
) -> bool {
    let mut rows = vec![false; sources.len()];
    let mut pins = vec![FixedColumn::EMPTY; fixed_width(joins, keys.len())];

    cursor_unique(sources, joins, kind, keys, &mut rows, &mut pins)
}

const BOOK_ID: GroupKey<'static> = GroupKey::Column(SourceColumn::new(0, "id"));
const AUTHOR_ID: GroupKey<'static> = GroupKey::Column(SourceColumn::new(0, "id"));

const _: () = assert!(
    {
        let joins = [JoinShape::declared(BOOK_AUTHOR, 1, false)];
        let mut rows = [false; 2];
        let mut pins = [FixedColumn::EMPTY; 3];

        cursor_unique(
            BOOK_AUTHOR,
            &joins,
            RowKind::Sources,
            &[BOOK_ID],
            &mut rows,
            &mut pins,
        )
    },
    "runs at compile time"
);

#[test]
fn declared_relations_are_found_in_either_direction() {
    for left in [false, true] {
        let forward = [JoinShape::declared(BOOK_AUTHOR, 1, left)];
        let reverse = [JoinShape::declared(AUTHOR_BOOK, 1, left)];
        let via = [JoinShape::via(
            AUTHOR_BOOK,
            1,
            left,
            Rel::<BookAuthor>::new(),
        )];
        let parent_and_number = [AUTHOR_ID, GroupKey::Column(SourceColumn::new(1, "seq"))];

        assert!(checked(BOOK_AUTHOR, &forward, RowKind::Sources, &[BOOK_ID]));
        assert!(!checked(
            AUTHOR_BOOK,
            &reverse,
            RowKind::Sources,
            &[AUTHOR_ID]
        ));
        assert!(!checked(AUTHOR_BOOK, &via, RowKind::Sources, &[AUTHOR_ID]));
        assert!(checked(
            AUTHOR_BOOK,
            &via,
            RowKind::Sources,
            &parent_and_number
        ));
    }
}

#[test]
fn what_compile_time_cannot_see_is_left_to_the_build() {
    let chapters = [SourceKeys::of::<Author>(), SourceKeys::of::<Chapter>()];
    let unrelated = [JoinShape::declared(&chapters, 1, false)];
    let unknown = [JoinShape::unknown(false)];

    assert!(checked(
        &chapters,
        &unrelated,
        RowKind::Sources,
        &[AUTHOR_ID]
    ));
    assert!(checked(
        AUTHOR_BOOK,
        &unknown,
        RowKind::Sources,
        &[AUTHOR_ID]
    ));
    assert!(checked(AUTHOR_BOOK, &[], RowKind::Unknown, &[]));
    assert!(
        checked(
            AUTHOR_BOOK,
            &[JoinShape::declared(AUTHOR_BOOK, 1, false)],
            RowKind::Sources,
            &[GroupKey::Field("id")]
        ),
        "a field of a struct that is not an aggregate"
    );
}

#[test]
fn a_condition_compile_time_sees_is_checked_as_the_build_does() {
    let equalities = [(
        Side::Column(SourceColumn::new(1, "author_id")),
        Side::Column(SourceColumn::new(0, "id")),
    )];
    let reads = [
        SourceColumn::new(1, "author_id"),
        SourceColumn::new(0, "id"),
    ];
    let on = [JoinShape::condition(false, &equalities, &reads)];

    let both = |keys: &[(u16, &'static str)]| {
        let columns: Vec<_> = keys
            .iter()
            .map(|(source, name)| GroupKey::Column(SourceColumn::new(*source, name)))
            .collect();

        (
            checked(AUTHOR_BOOK, &on, RowKind::Sources, &columns),
            unique(&authors_to_books(JoinKind::Inner), AUTHOR_BOOK, keys),
        )
    };

    assert_eq!(both(&[(0, "id")]), (false, false));
    assert_eq!(both(&[(0, "id"), (1, "seq")]), (true, true));
    assert_eq!(both(&[(1, "id")]), (true, true));
}

#[test]
fn groups_are_checked_by_their_grouping_keys() {
    const FIELDS: &[GroupField] = &[
        GroupField::grouped("author", Book::TABLE, "author_id", None),
        GroupField::grouped("name", Author::TABLE, "name", None),
        GroupField::aggregate("books"),
    ];
    let joins = [JoinShape::declared(BOOK_AUTHOR, 1, false)];
    let groups = RowKind::Groups(FIELDS);

    assert!(checked(
        BOOK_AUTHOR,
        &joins,
        groups,
        &[GroupKey::Field("author")]
    ));
    assert!(!checked(
        BOOK_AUTHOR,
        &joins,
        groups,
        &[GroupKey::Field("name")]
    ));
    assert!(!checked(
        BOOK_AUTHOR,
        &joins,
        groups,
        &[GroupKey::Aggregate, GroupKey::Field("books")]
    ));
    assert!(checked(
        BOOK_AUTHOR,
        &joins,
        groups,
        &[
            GroupKey::Field("name"),
            GroupKey::Column(SourceColumn::new(0, "author_id"))
        ]
    ));
}
