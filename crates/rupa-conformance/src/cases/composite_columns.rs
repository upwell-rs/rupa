//! Composite columns, PostgreSQL's only: every field type round trips,
//! values compare as a whole with `pg_catalog`'s operators, a composite is
//! an id, and a Rust type that declares other fields than the database's
//! type is a typed error, never a value in the wrong field.

use std::error::Error as StdError;

use rupa::FieldMismatch;
use rupa::core::RowError;
use rupa::core::ScalarColumn as _;
use rupa::core::builder::get_slots;
use rupa::core::prepared::{Placeholder, StaticQuery};

use super::enum_operators::{planted_calls, statement};
use super::enums::seed_rows;
use super::statics::run;
use super::*;
use crate::composite_fixture::{
    Contents, NarrowerParcel, Nothing, Parcel, Pin, Pinned, Point, Spot, SwappedParcel, Void,
    WiderParcel, full, parcels,
};
use crate::planted::Operands;

#[query(filter = origin == $at, order_by = id)]
fn parcels_at(at: &Point) -> Vec<Parcel>;

/// The ids of the parcels with contents, in a slot.
fn holding() -> Query<Vec<i64>> {
    select::<Parcel>()
        .filter(Parcel::CONTENTS.eq(Placeholder::<Contents>::new(0)))
        .order_by(Parcel::ID.asc())
        .column(Parcel::ID)
}

static HOLDING: StaticQuery<Vec<i64>> = StaticQuery::new(holding);

/// A spot by its composite id, built once: the id is a slot.
static SPOT: StaticQuery<Option<Spot>> = StaticQuery::new(get_slots::<Spot>);

/// Whether `e`'s database has composite types.
fn has_composites<E: Executor>(e: &E) -> bool {
    e.dialect().id() == DialectId::Postgres
}

/// The ids of the parcels `condition` keeps, in order.
async fn parcel_ids<E: Executor>(e: &E, condition: Expr<bool, Parcel>) -> Vec<i64> {
    select::<Parcel>()
        .filter(condition)
        .order_by(Parcel::ID.asc())
        .column(Parcel::ID)
        .execute(e)
        .await
        .expect("a composite filters")
}

/// Every field type, `NULL` fields, a `NULL` composite, a nested composite,
/// an enum and a domain field read back as written: as rows, as a column of
/// its own and by id, and after a `set`.
pub async fn case_composites_round_trip<E: Executor>(e: &E) {
    if !has_composites(e) {
        return;
    }

    let written = parcels();

    seed_rows(e, &written).await;

    let all = select::<Parcel>()
        .order_by(Parcel::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("composites decode");
    let contents = select::<Parcel>()
        .order_by(Parcel::ID.asc())
        .column(Parcel::CONTENTS)
        .execute(e)
        .await
        .expect("a column of composites decodes");
    let first = get::<Parcel>(&1)
        .execute(e)
        .await
        .expect("a get decodes")
        .expect("the parcel");
    let set = update::<Parcel>()
        .set(Parcel::CONTENTS, &Some(full()))
        .set(Parcel::ORIGIN, &Point::at(7, 8))
        .filter(Parcel::ID.eq(3))
        .affected()
        .execute(e)
        .await
        .expect("a set binds composites");
    let changed = get::<Parcel>(&3)
        .execute(e)
        .await
        .expect("a get decodes")
        .expect("the parcel");

    assert_eq!(all, written);
    assert_eq!(set, 1);
    assert_eq!(
        changed,
        Parcel {
            id: 3,
            origin: Point::at(7, 8),
            contents: Some(full()),
        }
    );
    assert_eq!(
        contents,
        written
            .iter()
            .map(|p| p.contents.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(first.contents, Some(full()));
}

/// `eq`, `ne`, `IN`, `NOT IN` and `NULL` tests compare a composite as a
/// whole; two `NULL` fields are equal. So does a statement built once and a
/// prepared repository function.
pub async fn case_composites_filter<E: Executor>(e: &E) {
    if !has_composites(e) {
        return;
    }

    let written = parcels();
    let half = Point {
        x: Some(5),
        y: None,
    };
    let nulls = written[1].contents.clone().expect("contents");
    let filters = [
        ("eq", Parcel::ORIGIN.eq(Point::at(3, 4)), vec![2]),
        ("ne", Parcel::ORIGIN.ne(Point::at(3, 4)), vec![1, 3]),
        ("eq with a NULL field", Parcel::ORIGIN.eq(half), vec![3]),
        (
            "in_",
            Parcel::ORIGIN.in_([Point::at(1, 2), half]),
            vec![1, 3],
        ),
        (
            "not_in",
            Parcel::ORIGIN.not_in([Point::at(1, 2)]),
            vec![2, 3],
        ),
        (
            "eq of NULL fields",
            Parcel::CONTENTS.eq(nulls.clone()),
            vec![2],
        ),
        ("is_null", Parcel::CONTENTS.is_null(), vec![3]),
        ("is_not_null", Parcel::CONTENTS.is_not_null(), vec![1, 2]),
    ];
    let mut found = Vec::new();

    seed_rows(e, &written).await;

    for (name, condition, _) in &filters {
        found.push((*name, parcel_ids(e, condition.clone()).await));
    }

    let slotted = run(e, &HOLDING, &[full().to_value_ref()]).await;
    let slotted_nulls = run(e, &HOLDING, &[nulls.to_value_ref()]).await;
    let at = parcels_at(&Point::at(1, 2))
        .execute(e)
        .await
        .expect("a prepared function binds a composite");

    assert_eq!(
        found,
        filters
            .iter()
            .map(|(name, _, ids)| (*name, ids.clone()))
            .collect::<Vec<_>>()
    );
    assert_eq!(slotted, [1]);
    assert_eq!(slotted_nulls, [2]);
    assert_eq!(at, written[..1]);
}

/// A composite id: inserted, got given and in a slot, updated and deleted.
pub async fn case_a_composite_is_an_id<E: Executor>(e: &E) {
    if !has_composites(e) {
        return;
    }

    let spots = [
        Spot {
            spot: Point::at(1, 1),
            note: "one".into(),
        },
        Spot {
            spot: Point {
                x: Some(2),
                y: None,
            },
            note: "half".into(),
        },
    ];

    seed_rows(e, &spots).await;

    let found = get::<Spot>(&Point::at(1, 1))
        .execute(e)
        .await
        .expect("a get by a composite");
    let half = run(e, &SPOT, &[spots[1].spot.to_value_ref()]).await;
    let updated = update::<Spot>()
        .set(Spot::NOTE, &"first".to_owned())
        .filter(Spot::SPOT.eq(Point::at(1, 1)))
        .affected()
        .execute(e)
        .await
        .expect("an update by a composite");
    let deleted = delete::<Spot>()
        .by_id(&spots[1].spot)
        .affected()
        .execute(e)
        .await
        .expect("a delete by a composite");
    let left = select::<Spot>()
        .all()
        .execute(e)
        .await
        .expect("spots decode");

    assert_eq!(found.as_ref(), Some(&spots[0]));
    assert_eq!(half.as_ref(), Some(&spots[1]));
    assert_eq!(updated, 1);
    assert_eq!(deleted, 1);
    assert_eq!(
        left,
        [Spot {
            spot: Point::at(1, 1),
            note: "first".into(),
        }]
    );
}

/// The [`FieldMismatch`] among `error`'s sources, if there is one: each
/// driver's error has it boxed as a variant's source, which a type-erased
/// database error wraps once more.
fn written_mismatch<'e>(error: &'e (dyn StdError + 'static)) -> Option<&'e FieldMismatch> {
    std::iter::successors(Some(error), |e| (*e).source()).find_map(|e| {
        e.downcast_ref::<Box<FieldMismatch>>()
            .map(|boxed| &**boxed)
            .or_else(|| e.downcast_ref::<FieldMismatch>())
    })
}

/// The point type's fields, as the database has them.
const DATABASE: [&str; 2] = ["x", "y"];

/// Reads the parcels as `P`, and filters them with `condition`, which
/// compares a point whose type declares `declared`: both fail with the
/// fields that differ.
async fn misdeclared<E, P>(e: &E, condition: Expr<bool, P>, declared: &[&str])
where
    E: Executor,
    P: Entity + FromRow + Debug + Send + 'static,
{
    let read = select::<P>().all().execute(e).await;
    let written = select::<P>().filter(condition).all().execute(e).await;
    let expected =
        |mismatch: &FieldMismatch| mismatch.database == DATABASE && mismatch.declared == declared;

    match result_error(read) {
        ResultError::Row(RowError::Fields { index: 1, source }) => {
            assert!(expected(&source), "{source}");
        }
        other => panic!("expected the fields that differ, got {other:?}"),
    }

    match written {
        Ok(rows) => panic!("a misdeclared composite was written, and read {rows:?}"),
        Err(error) => assert!(
            written_mismatch(&error).is_some_and(expected),
            "expected the fields that differ, got {error}"
        ),
    }
}

/// A Rust type with a field more, one fewer, or two swapped is a
/// [`FieldMismatch`] read and written, never a shifted value.
pub async fn case_composite_fields_must_match<E: Executor>(e: &E) {
    if !has_composites(e) {
        return;
    }

    seed_rows(e, &parcels()).await;

    misdeclared(
        e,
        WiderParcel::ORIGIN.eq(WiderParcel::POINT),
        &["x", "y", "z"],
    )
    .await;
    misdeclared(e, NarrowerParcel::ORIGIN.eq(NarrowerParcel::POINT), &["x"]).await;
    misdeclared(
        e,
        SwappedParcel::ORIGIN.eq(SwappedParcel::POINT),
        &["y", "x"],
    )
    .await;
}

/// A nested composite is checked against the type its field has in the
/// database, not the one its Rust type names. A pin's point is of
/// `point_yx`, the fields of the point type swapped, so writing or reading
/// one is a [`FieldMismatch`], never a value in the other field.
pub async fn case_a_nested_composite_is_checked_against_its_field<E: Executor>(e: &E) {
    if !has_composites(e) {
        return;
    }

    let pin = Pinned {
        id: 1,
        pin: Some(Pin {
            at: Some(Point::at(1, 2)),
        }),
    };
    let expected = |mismatch: &FieldMismatch| {
        mismatch.database == ["y", "x"] && mismatch.declared == ["x", "y"]
    };
    let written = insert::<Pinned>()
        .values(std::slice::from_ref(&pin))
        .affected()
        .execute(e)
        .await;
    let left = raw()
        .sql("SELECT count(*) FROM conformance.pins")
        .rows::<Vec<i64>>()
        .execute(e)
        .await
        .expect("the pins count");

    statement(
        e,
        "INSERT INTO conformance.pins VALUES (2, ROW(ROW(2, 1)))".to_owned(),
    )
    .await;

    let read = get::<Pinned>(&2).execute(e).await;

    match written {
        Ok(count) => panic!("a pin of the other point type was written: {count}"),
        Err(error) => assert!(
            written_mismatch(&error).is_some_and(expected),
            "expected the fields that differ, got {error}"
        ),
    }

    assert_eq!(left, [0]);

    match result_error(read) {
        ResultError::Row(RowError::Fields { index: 1, source }) => {
            assert!(expected(&source), "{source}");
        }
        other => panic!("expected the fields that differ, got {other:?}"),
    }
}

/// A composite type of no fields round trips, and its value is told from
/// `NULL`.
pub async fn case_an_empty_composite_round_trips<E: Executor>(e: &E) {
    if !has_composites(e) {
        return;
    }

    let voids = [
        Void {
            id: 1,
            nothing: Some(Nothing {}),
        },
        Void {
            id: 2,
            nothing: None,
        },
    ];

    seed_rows(e, &voids).await;

    let read = select::<Void>()
        .order_by(Void::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("composites of no fields decode");
    let present = select::<Void>()
        .filter(Void::NOTHING.eq(Nothing {}))
        .column(Void::ID)
        .execute(e)
        .await
        .expect("a composite of no fields binds");

    assert_eq!(read, voids);
    assert_eq!(present, [1]);
}

/// Filters, `IN` and `NOT IN`, an id given and in a slot, and a statement
/// built once compare a composite with `pg_catalog`'s operators: an exact
/// `=` for the type planted on the search path, which a bare `=` would
/// choose, never runs.
pub async fn case_a_composite_never_calls_a_planted_operator<E: Executor>(e: &E) {
    if !has_composites(e) {
        return;
    }

    let names = [Point::TYPE.composite_name().quoted()];
    let operands = Operands(&names);
    let spot = Spot {
        spot: Point::at(1, 1),
        note: "one".into(),
    };

    seed_rows(e, &parcels()).await;
    seed_rows(e, std::slice::from_ref(&spot)).await;
    statement(e, operands.plant()).await;

    let equal = parcel_ids(e, Parcel::ORIGIN.eq(Point::at(3, 4))).await;
    let unequal = parcel_ids(e, Parcel::ORIGIN.ne(Point::at(3, 4))).await;
    let among = parcel_ids(e, Parcel::ORIGIN.in_([Point::at(1, 2)])).await;
    let outside = parcel_ids(e, Parcel::ORIGIN.not_in([Point::at(1, 2)])).await;
    let found = get::<Spot>(&spot.spot)
        .execute(e)
        .await
        .expect("a get by a composite");
    let slotted = run(e, &SPOT, &[spot.spot.to_value_ref()]).await;
    let at = parcels_at(&Point::at(3, 4))
        .execute(e)
        .await
        .expect("a prepared function binds a composite");
    let ran = planted_calls(e).await;

    statement(
        e,
        "SELECT count(*) FROM conformance.parcels WHERE origin = CAST(ROW(1, 2) AS \"Composite Types\".point)"
            .to_owned(),
    )
    .await;

    let bare = planted_calls(e).await;

    statement(e, operands.unplant()).await;

    assert_eq!(ran, 0, "a planted operator ran");
    assert!(bare > 0, "a bare `=` calls the planted operator");
    assert_eq!(equal, [2]);
    assert_eq!(unequal, [1, 3]);
    assert_eq!(among, [1]);
    assert_eq!(outside, [2, 3]);
    assert_eq!(found.as_ref(), Some(&spot));
    assert_eq!(slotted, Some(spot));
    assert_eq!(at.iter().map(|p| p.id).collect::<Vec<_>>(), [2]);
}
