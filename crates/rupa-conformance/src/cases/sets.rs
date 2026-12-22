//! Set columns, on every engine: empty, every one of 64 variants, `NULL`
//! and written in another order round trip; the filters; a bit or a label
//! the enum lacks is a typed error; and an enum missing a later variant
//! still reads and writes the rest.

use enumset::EnumSet;
use rupa::CursorError;
use rupa::core::DecodeReason;

use super::enum_operators::statement;
use super::enums::seed_rows;
use super::*;
use crate::set_fixture::{EarlierGrant, EarlierPermission, Grant, Permission, grants};

#[query(order_by = permissions, order_by = id, after = $after, limit = 1)]
fn by_permissions(after: Option<&Cursor>) -> CursorPage<Grant>;

/// The ids of the grants `condition` keeps, in order.
async fn grant_ids<E: Executor>(e: &E, condition: Expr<bool, Grant>) -> Vec<i64> {
    select::<Grant>()
        .filter(condition)
        .order_by(Grant::ID.asc())
        .column(Grant::ID)
        .execute(e)
        .await
        .expect("a set filters")
}

/// Sets round trip empty, full, `NULL` and of discriminants with gaps up to
/// the sign bit; MySQL takes labels in another order than its column's.
pub async fn case_sets_round_trip<E: Executor>(e: &E) {
    let rows = grants();

    seed_rows(e, &rows).await;

    if e.dialect().id() == DialectId::MySql {
        statement(
            e,
            "INSERT INTO conformance.grants (id, permissions) VALUES (5, 'admin,share,read')"
                .to_owned(),
        )
        .await;
    }

    let read = select::<Grant>()
        .filter(Grant::ID.le(4))
        .order_by(Grant::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("sets decode");
    let reordered = get::<Grant>(&5).execute(e).await.expect("a set decodes");

    assert_eq!(read, rows);

    if let Some(reordered) = reordered {
        assert_eq!(
            reordered.permissions,
            Permission::Read | Permission::Share | Permission::Admin
        );
    }
}

/// Every set filter: equality whatever order the set was built in, every
/// variant of another set, a shared variant and emptiness, which is not
/// `NULL`.
pub async fn case_sets_filter<E: Executor>(e: &E) {
    seed_rows(e, &grants()).await;

    let cases = [
        (
            Grant::PERMISSIONS.eq([Permission::Read, Permission::Admin]
                .into_iter()
                .collect::<EnumSet<_>>()),
            vec![4],
        ),
        (
            Grant::PERMISSIONS.eq([Permission::Admin, Permission::Read]
                .into_iter()
                .collect::<EnumSet<_>>()),
            vec![4],
        ),
        (
            Grant::PERMISSIONS.contains_all(EnumSet::only(Permission::Admin)),
            vec![2, 4],
        ),
        (
            Grant::PERMISSIONS.contains_all(Permission::Admin | Permission::Write),
            vec![2],
        ),
        (
            Grant::PERMISSIONS.contains_all(EnumSet::empty()),
            vec![1, 2, 3, 4],
        ),
        (
            Grant::PERMISSIONS.overlaps(Permission::Write | Permission::Read),
            vec![2, 3, 4],
        ),
        (Grant::PERMISSIONS.overlaps(EnumSet::empty()), vec![]),
        (Grant::PERMISSIONS.is_empty(), vec![1]),
        (Grant::PREVIOUS.is_empty(), vec![1]),
        (Grant::PREVIOUS.is_null(), vec![3]),
        (
            Grant::PREVIOUS.overlaps(EnumSet::only(Permission::Share)),
            vec![4],
        ),
        (Grant::BITS.eq(EnumSet::all()), vec![2]),
    ];

    for (case, (condition, expected)) in cases.into_iter().enumerate() {
        assert_eq!(grant_ids(e, condition).await, expected, "filter {case}");
    }
}

/// An enum missing a variant reads the sets without it and writes its
/// own, while a set holding the variant is a typed error naming what is
/// missing: the bit, or on MySQL the label.
pub async fn case_an_earlier_set_reads_and_writes_what_it_knows<E: Executor>(e: &E) {
    let earlier = EarlierGrant {
        id: 5,
        permissions: EarlierPermission::Share | EarlierPermission::Read,
    };

    seed_rows(e, &grants()).await;
    seed_rows(e, std::slice::from_ref(&earlier)).await;

    let known = get::<EarlierGrant>(&3)
        .execute(e)
        .await
        .expect("a set of variants it has");
    let own = get::<EarlierGrant>(&5)
        .execute(e)
        .await
        .expect("its own set");
    let later = get::<Grant>(&5)
        .execute(e)
        .await
        .expect("an earlier set")
        .expect("grant 5");
    let error = result_error(get::<EarlierGrant>(&4).execute(e).await);
    let ResultError::Decode(error) = error else {
        panic!("expected a decode error, got {error}");
    };

    assert_eq!(
        known.map(|grant| grant.permissions),
        Some(EarlierPermission::Write.into())
    );
    assert_eq!(own, Some(earlier));
    assert_eq!(later.permissions, Permission::Share | Permission::Read);
    assert_eq!(error.column(), Some("permissions"));

    match error.reason() {
        DecodeReason::UnknownLabel(unknown) => {
            assert_eq!(e.dialect().id(), DialectId::MySql);
            assert_eq!(unknown.label, "admin");
            assert_eq!(unknown.name, "EarlierPermission");
        }
        DecodeReason::UnknownBit(unknown) => {
            assert_ne!(e.dialect().id(), DialectId::MySql);
            assert_eq!(unknown.bits, 1 << 63);
            assert_eq!(unknown.name, "EarlierPermission");
        }
        other => panic!("expected the variant it lacks, got {other:?}"),
    }
}

/// Engines order a set differently, so a cursor refuses one as a key
/// before anything runs.
pub async fn case_a_set_is_no_cursor_key<E: Executor>(e: &E) {
    let error = result_error(by_permissions(None).execute(e).await);

    assert!(
        matches!(error, ResultError::Cursor(CursorError::CollectionKey)),
        "{error}"
    );
}
