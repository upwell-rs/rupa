//! Array columns, PostgreSQL's only: every element type round trips, empty,
//! `NULL` and with `NULL` elements; the filters, whose `NULL` elements the
//! memory driver matches as PostgreSQL does; an array in a read model, a
//! filter struct, a write shape, a prepared statement and a composite's
//! field; and an element or a dimension no `Vec` holds is a typed error.

use rupa::core::DecodeReason;
use rupa::core::RowError;
use rupa::core::ScalarColumn as _;
use rupa::core::prepared::{Placeholder, StaticQuery};

use super::enum_operators::statement;
use super::enums::seed_rows;
use super::statics::run;
use super::*;
use crate::array_fixture::{Badged, Bag, StrictTagged, Tagged, badged, tagged};
use crate::composite_fixture::Point;
use crate::enum_fixture::Status;

/// The tags of a tagged row, read through a model.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Tagged)]
pub struct TagsOf {
    id: i64,
    tags: Vec<String>,
}

/// The tagged rows of exactly these tags or statuses.
#[derive(Debug, Default, Filter)]
#[filter(entity = Tagged)]
pub struct TaggedFilter {
    #[filter(eq = tags)]
    pub tags: Option<Vec<String>>,
    #[filter(eq = statuses)]
    pub statuses: Option<Vec<Status>>,
}

/// A tagged row as an application writes it, without scores.
#[derive(Debug, Clone, Insertable)]
#[insertable(entity = Tagged)]
pub struct NewTagged {
    pub id: i64,
    pub tags: Vec<String>,
    pub statuses: Vec<Status>,
    pub points: Vec<Point>,
}

/// New tags and scores of one tagged row.
#[derive(Debug, Clone, Updatable)]
#[updatable(entity = Tagged)]
pub struct Retag {
    #[id]
    pub id: i64,
    pub tags: Option<Vec<String>>,
    pub scores: Option<Option<Vec<Option<i32>>>>,
}

#[query(filter = $filter, order_by = id)]
fn tagged_matching(filter: &TaggedFilter) -> Vec<Tagged>;

#[query(filter = tags == $tags, order_by = id)]
fn tagged_exactly(tags: Vec<String>) -> Vec<Tagged>;

/// The ids of the tagged rows sharing a tag with a slot.
fn sharing() -> Query<Vec<i64>> {
    select::<Tagged>()
        .filter(Tagged::TAGS.overlaps(Placeholder::<Vec<String>>::new(0)))
        .order_by(Tagged::ID.asc())
        .column(Tagged::ID)
}

static SHARING: StaticQuery<Vec<i64>> = StaticQuery::new(sharing);

/// Whether `e`'s database has array types.
fn has_arrays<E: Executor>(e: &E) -> bool {
    e.dialect().id() == DialectId::Postgres
}

/// The ids of the tagged rows `condition` keeps, in order.
async fn tagged_ids<E: Executor>(e: &E, condition: Expr<bool, Tagged>) -> Vec<i64> {
    select::<Tagged>()
        .filter(condition)
        .order_by(Tagged::ID.asc())
        .column(Tagged::ID)
        .execute(e)
        .await
        .expect("an array filters")
}

/// `tags` as owned strings.
fn tags(tags: &[&str]) -> Vec<String> {
    tags.iter().map(|tag| (*tag).to_owned()).collect()
}

/// An array of every element type round trips, full and empty, and a
/// nullable one as `NULL`, empty and with `NULL` elements.
pub async fn case_arrays_round_trip<E: Executor>(e: &E) {
    if !has_arrays(e) {
        return;
    }

    let bags = [Bag::full(1), Bag::empty(2)];
    let rows = tagged();

    seed_rows(e, &bags).await;
    seed_rows(e, &rows).await;

    let read_bags = select::<Bag>()
        .order_by(Bag::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("every element type decodes");
    let read_rows = select::<Tagged>()
        .order_by(Tagged::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("nullable arrays decode");

    assert_eq!(read_bags, bags);
    assert_eq!(read_rows, rows);
}

/// Every array filter: equality, an element, every element of another
/// array and a shared element, over text, enum and composite elements; and
/// emptiness, which is not `NULL`.
pub async fn case_arrays_filter<E: Executor>(e: &E) {
    if !has_arrays(e) {
        return;
    }

    seed_rows(e, &tagged()).await;

    let cases = [
        (Tagged::TAGS.eq(tags(&["red", "round"])), vec![1]),
        (Tagged::TAGS.eq(tags(&["round", "red"])), vec![]),
        (Tagged::TAGS.contains("round"), vec![1, 3]),
        (Tagged::TAGS.contains("blue"), vec![]),
        (Tagged::TAGS.contains_all(tags(&["round", "red"])), vec![1]),
        (Tagged::TAGS.contains_all(Vec::new()), vec![1, 2, 3]),
        (Tagged::TAGS.overlaps(tags(&["blue", "round"])), vec![1, 3]),
        (Tagged::TAGS.overlaps(Vec::new()), vec![]),
        (Tagged::TAGS.is_empty(), vec![2]),
        (Tagged::SCORES.is_empty(), vec![3]),
        (Tagged::SCORES.is_null(), vec![2]),
        (Tagged::SCORES.contains(3), vec![1]),
        (Tagged::STATUSES.contains(Status::Done), vec![3]),
        (
            Tagged::STATUSES.overlaps(vec![Status::Paused, Status::Done]),
            vec![1, 3],
        ),
        (Tagged::POINTS.contains(Point::at(1, 2)), vec![1, 3]),
        (
            Tagged::POINTS.contains_all(vec![Point::at(1, 2), Point::at(3, 4)]),
            vec![3],
        ),
    ];

    for (case, (condition, expected)) in cases.into_iter().enumerate() {
        assert_eq!(tagged_ids(e, condition).await, expected, "filter {case}");
    }
}

/// A `NULL` element matches as PostgreSQL matches it, in memory too: it
/// makes `contains` of an element no other matches `NULL`, which `!` keeps
/// `NULL`, and matches nothing in `contains_all` or `overlaps`, not even a
/// `NULL`.
pub async fn case_array_filters_match_null_elements_as_postgres_does<E: Executor>(e: &E) {
    if !matches!(e.dialect().id(), DialectId::Postgres | DialectId::Memory) {
        return;
    }

    seed_rows(e, &tagged()).await;

    let cases = [
        (Tagged::SCORES.contains(1), vec![1]),
        (!Tagged::SCORES.contains(2), vec![3]),
        (Tagged::SCORES.contains_all(vec![Some(1), Some(3)]), vec![1]),
        (Tagged::SCORES.contains_all(vec![None]), vec![]),
        (Tagged::SCORES.contains_all(vec![Some(1), None]), vec![]),
        (Tagged::SCORES.overlaps(vec![None]), vec![]),
        (!Tagged::SCORES.overlaps(vec![None, Some(2)]), vec![1, 3]),
    ];

    for (case, (condition, expected)) in cases.into_iter().enumerate() {
        assert_eq!(tagged_ids(e, condition).await, expected, "filter {case}");
    }
}

/// A composite's fields can be arrays, of a built-in type, an enum and a
/// composite, and a set: it round trips and binds as a filter's operand.
pub async fn case_a_composite_holds_arrays_and_a_set<E: Executor>(e: &E) {
    if !has_arrays(e) {
        return;
    }

    let rows = badged();
    let wanted = badged().swap_remove(0).badge;

    seed_rows(e, &rows).await;

    let read = select::<Badged>()
        .order_by(Badged::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("a composite reads its arrays and its set");
    let matching = select::<Badged>()
        .filter(Badged::BADGE.eq(wanted))
        .order_by(Badged::ID.asc())
        .column(Badged::ID)
        .execute(e)
        .await
        .expect("a composite binds its arrays and its set");

    assert_eq!(read, rows);
    assert_eq!(matching, [1]);
}

/// An array is a field of a read model, a filter struct, an insert and an
/// update shape, a `#[query]` parameter and a slot of a statement built
/// once.
pub async fn case_arrays_in_every_shape<E: Executor>(e: &E) {
    if !has_arrays(e) {
        return;
    }

    let new = NewTagged {
        id: 4,
        tags: tags(&["new"]),
        statuses: vec![Status::InProgress],
        points: vec![Point::at(0, 0)],
    };
    let retag = Retag {
        id: 1,
        tags: Some(tags(&["blue"])),
        scores: Some(None),
    };

    seed_rows(e, &tagged()).await;
    insert::<Tagged>()
        .values(std::slice::from_ref(&new))
        .affected()
        .execute(e)
        .await
        .expect("an insert shape binds arrays");
    update::<Tagged>()
        .one(&retag)
        .affected()
        .execute(e)
        .await
        .expect("an update shape binds arrays");

    let models = select::<TagsOf>()
        .order_by(|row| row.id.asc())
        .all()
        .execute(e)
        .await
        .expect("a model reads an array");
    let filtered = tagged_matching(&TaggedFilter {
        statuses: Some(vec![Status::InProgress]),
        ..TaggedFilter::default()
    })
    .execute(e)
    .await
    .expect("a filter struct binds an array");
    let exact = tagged_exactly(tags(&["blue"]))
        .execute(e)
        .await
        .expect("a prepared function binds an array");
    let slotted = run(e, &SHARING, &[tags(&["new", "round"]).to_value_ref()]).await;
    let retagged = get::<Tagged>(&1)
        .execute(e)
        .await
        .expect("the retagged row")
        .expect("row 1");

    assert_eq!(
        models,
        [
            TagsOf {
                id: 1,
                tags: tags(&["blue"])
            },
            TagsOf {
                id: 2,
                tags: Vec::new()
            },
            TagsOf {
                id: 3,
                tags: tags(&["round"])
            },
            TagsOf {
                id: 4,
                tags: tags(&["new"])
            },
        ]
    );
    assert_eq!(filtered.iter().map(|row| row.id).collect::<Vec<_>>(), [4]);
    assert_eq!(exact.iter().map(|row| row.id).collect::<Vec<_>>(), [1]);
    assert_eq!(slotted, [3, 4]);
    assert_eq!(retagged.scores, None);
}

/// A `NULL` element read into a `Vec` of a type without `NULL` is a typed
/// error naming the element, and an array of two dimensions one naming the
/// column: neither is read as something else.
pub async fn case_an_array_a_vec_cannot_hold_is_a_typed_error<E: Executor>(e: &E) {
    if !has_arrays(e) {
        return;
    }

    seed_rows(e, &tagged()).await;

    let empty = get::<StrictTagged>(&3)
        .execute(e)
        .await
        .expect("an array without NULL decodes");
    let holes = result_error(get::<StrictTagged>(&1).execute(e).await);

    statement(
        e,
        "UPDATE conformance.tagged SET scores = '{{1, 2}, {3, 4}}' WHERE id = 3".to_owned(),
    )
    .await;

    let square = result_error(get::<StrictTagged>(&3).execute(e).await);

    assert_eq!(empty.and_then(|row| row.scores), Some(Vec::new()));

    let ResultError::Decode(holes) = holes else {
        panic!("expected a decode error, got {holes}");
    };

    assert!(
        matches!(holes.reason(), DecodeReason::NullElement { index: 1 }),
        "{holes}"
    );
    assert!(
        matches!(
            square,
            ResultError::Row(RowError::Dimensions { dimensions: 2, .. })
        ),
        "{square}"
    );
}
