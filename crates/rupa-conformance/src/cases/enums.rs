//! Enum columns: of a PostgreSQL enum type, of text and of domains over them,
//! each bound and read as the engine stores it.

use rupa::core::DecodeReason;
use rupa::core::ScalarColumn as _;
use rupa::core::prepared::{Placeholder, StaticQuery};
use rupa::{CanInsert, CursorError, Insertable, excluded};

use super::statics::run;
use super::*;
use crate::enum_fixture::{
    DomainOrder, EarlierOrder, Order, Size, Status, StatusNote, domain_orders, orders,
};

#[query(order_by = status, order_by = id, after = $after, limit = 1)]
fn by_status(after: Option<&Cursor>) -> CursorPage<Order>;

/// Sets the status before, by the status now: both in slots.
fn move_from() -> Query<u64> {
    update::<Order>()
        .set_expr(Order::PREVIOUS, Placeholder::<Status>::new(0))
        .filter(Order::STATUS.eq(Placeholder::<Status>::new(1)))
        .affected()
}

/// The `SQLSTATE` of an operator that does not exist.
const UNDEFINED_FUNCTION: &str = "42883";

pub(super) static MOVE_FROM: StaticQuery<u64> = StaticQuery::new(move_from);

/// Inserts `rows`.
pub(super) async fn seed_rows<E: Executor, R>(e: &E, rows: &[R])
where
    R: Entity + CanInsert + Insertable<R>,
{
    let inserted = insert::<R>()
        .values(rows)
        .affected()
        .execute(e)
        .await
        .expect("enum labels bind");

    assert_eq!(inserted, rows.len() as u64);
}

pub(super) async fn order_ids<E: Executor>(e: &E, condition: Expr<bool, Order>) -> Vec<i64> {
    let found = select::<Order>()
        .filter(condition)
        .order_by(Order::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("an enum filters");

    found.into_iter().map(|order| order.id).collect()
}

async fn order<E: Executor>(e: &E, id: i64) -> Order {
    get::<Order>(&id)
        .execute(e)
        .await
        .expect("enum labels decode")
        .expect("the order")
}

/// Every label and `NULL` read back as they were written, in rows and as a
/// column of its own.
pub async fn case_enums_round_trip<E: Executor>(e: &E) {
    seed_rows(e, &orders()).await;

    let all = select::<Order>()
        .order_by(Order::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("enum labels decode");
    let statuses = select::<Order>()
        .order_by(Order::ID.asc())
        .column(Order::STATUS)
        .execute(e)
        .await
        .expect("a column of labels decodes");

    assert_eq!(all, orders());
    assert_eq!(statuses, Status::ALL);
}

/// Equality, `IN` and `NULL` compare by label, on a column of the enum's
/// type and on one of text.
pub async fn case_enums_filter<E: Executor>(e: &E) {
    seed_rows(e, &orders()).await;

    for (status, id) in Status::ALL.into_iter().zip(1..) {
        assert_eq!(order_ids(e, Order::STATUS.eq(status)).await, [id]);
    }

    assert_eq!(order_ids(e, Order::STATUS.ne(Status::New)).await, [2, 3, 4]);
    assert_eq!(
        order_ids(e, Order::STATUS.in_([Status::Paused, Status::New])).await,
        [1, 3]
    );
    assert_eq!(order_ids(e, Order::PREVIOUS.is_null()).await, [1]);
    assert_eq!(order_ids(e, Order::PREVIOUS.eq(Status::New)).await, [2]);
    assert_eq!(order_ids(e, Order::SIZE.eq(Size::ExtraLarge)).await, [2, 4]);
    assert_eq!(
        order_ids(e, Order::SIZE.in_([Size::Small, Size::ExtraLarge])).await,
        [1, 2, 3, 4]
    );
    assert_eq!(
        order_ids(e, Order::PREVIOUS.eq(Order::STATUS)).await,
        [] as [i64; 0]
    );
}

/// An enum sorts by declaration where the engine has the type, and by its
/// label's text where it has none.
pub async fn case_enums_sort_as_the_engine_does<E: Executor>(e: &E) {
    seed_rows(e, &orders()).await;

    let sorted = select::<Order>()
        .order_by(Order::STATUS.asc())
        .all()
        .execute(e)
        .await
        .expect("order by an enum");
    let expected = match e.dialect().id() {
        DialectId::Sqlite => [3, 2, 4, 1],
        _ => [1, 2, 3, 4],
    };

    assert_eq!(
        sorted.iter().map(|order| order.id).collect::<Vec<_>>(),
        expected
    );
}

/// An enum id finds, changes and deletes its row.
pub async fn case_an_enum_is_an_id<E: Executor>(e: &E) {
    let mut note = StatusNote {
        status: Status::Done,
        note: "shipped".into(),
        size: None,
    };

    seed_rows(e, std::slice::from_ref(&note)).await;

    let missing = get::<StatusNote>(&Status::New)
        .execute(e)
        .await
        .expect("a get by an enum");

    note.size = Some(Size::Small);

    let updated = update::<StatusNote>()
        .one(&note)
        .affected()
        .execute(e)
        .await
        .expect("an update by an enum");
    let found = get::<StatusNote>(&Status::Done)
        .execute(e)
        .await
        .expect("a get by an enum");
    let deleted = delete::<StatusNote>()
        .by_id(&Status::Done)
        .affected()
        .execute(e)
        .await
        .expect("a delete by an enum");

    assert_eq!(missing, None);
    assert_eq!(found, Some(note));
    assert_eq!((updated, deleted), (1, 1));
}

/// `set` takes a label, `None` and another column of the enum.
pub async fn case_enums_are_set<E: Executor>(e: &E) {
    seed_rows(e, &orders()).await;

    let changed = update::<Order>()
        .set(Order::STATUS, &Status::Done)
        .set(Order::PREVIOUS, &None)
        .set(Order::SIZE, &Size::ExtraLarge)
        .filter(Order::ID.eq(3))
        .affected()
        .execute(e)
        .await
        .expect("an enum is set");
    let copied = update::<Order>()
        .set_expr(Order::PREVIOUS, Order::STATUS)
        .filter(Order::ID.eq(1))
        .affected()
        .execute(e)
        .await
        .expect("an enum column is copied");

    assert_eq!((changed, copied), (1, 1));
    assert_eq!(
        order(e, 3).await,
        Order {
            id: 3,
            status: Status::Done,
            previous: None,
            size: Size::ExtraLarge,
        }
    );
    assert_eq!(order(e, 1).await.previous, Some(Status::New));
}

/// An upsert finds its conflict by an enum key and updates enum columns, from
/// the proposed row and from a label.
pub async fn case_enums_are_upserted<E: Executor>(e: &E) {
    let row = |note: &str, size| StatusNote {
        status: Status::Paused,
        note: note.into(),
        size,
    };
    let stored = async || {
        get::<StatusNote>(&Status::Paused)
            .execute(e)
            .await
            .expect("the note decodes")
    };
    let upsert = |note: &StatusNote| {
        insert::<StatusNote>()
            .value(note)
            .on_conflict(StatusNote::STATUS)
    };

    for note in [
        row("first", None),
        row("second", Some(Size::Small)),
        row("third", None),
    ] {
        upsert(&note)
            .do_update((StatusNote::NOTE, StatusNote::SIZE))
            .affected()
            .execute(e)
            .await
            .expect("an upsert by an enum");

        assert_eq!(stored().await, Some(note));
    }

    upsert(&row("fourth", None))
        .do_update_set([
            StatusNote::NOTE.to(excluded(StatusNote::NOTE)),
            StatusNote::SIZE.to(Size::ExtraLarge),
        ])
        .affected()
        .execute(e)
        .await
        .expect("an upsert that sets an enum");

    assert_eq!(stored().await, Some(row("fourth", Some(Size::ExtraLarge))));
}

/// A statement built once binds an enum, and `NULL` of one, per call.
pub async fn case_a_statement_built_once_binds_enums<E: Executor>(e: &E) {
    let new = Status::New;
    let known = Some(Status::Done);
    let unknown: Option<Status> = None;

    seed_rows(e, &orders()).await;

    let set = run(e, &MOVE_FROM, &[known.to_value_ref(), new.to_value_ref()]).await;
    let previous = order(e, 1).await.previous;
    let cleared = run(e, &MOVE_FROM, &[unknown.to_value_ref(), new.to_value_ref()]).await;

    assert_eq!((set, cleared), (1, 1));
    assert_eq!(previous, known);
    assert_eq!(order(e, 1).await.previous, None);
}

/// A label the Rust enum lacks is the typed error, with the label, the enum
/// and the column.
pub async fn case_an_unknown_label_is_a_typed_error<E: Executor>(e: &E) {
    seed_rows(e, &orders()).await;

    let known = get::<EarlierOrder>(&1)
        .execute(e)
        .await
        .expect("a label it has");
    let error = result_error(get::<EarlierOrder>(&3).execute(e).await);
    let ResultError::Decode(error) = error else {
        panic!("expected a decode error, got {error}");
    };
    let DecodeReason::UnknownLabel(unknown) = error.reason() else {
        panic!("expected an unknown label, got {error}");
    };

    assert!(known.is_some());
    assert_eq!(unknown.label, "On Hold");
    assert_eq!(unknown.name, "EarlierStatus");
    assert_eq!(error.column(), Some("status"));
}

/// Engines order an enum differently, so a cursor refuses one as a key
/// before anything runs.
pub async fn case_an_enum_is_no_cursor_key<E: Executor>(e: &E) {
    let error = result_error(by_status(None).execute(e).await);

    assert!(
        matches!(error, ResultError::Cursor(CursorError::EnumKey)),
        "{error}"
    );
}

async fn domain_ids<E: Executor>(
    e: &E,
    condition: Expr<bool, DomainOrder>,
) -> Result<Vec<i64>, E::Error> {
    let found = select::<DomainOrder>()
        .filter(condition)
        .order_by(DomainOrder::ID.asc())
        .all()
        .execute(e)
        .await?;

    Ok(found.into_iter().map(|order| order.id).collect())
}

/// On PostgreSQL each column is of a domain: values are written as what the
/// domain is over, and read back.
pub async fn case_domains_take_their_base_types_values<E: Executor>(e: &E) {
    let mut all = domain_orders();
    let filters = [
        (DomainOrder::SIZE.eq(Size::Small), vec![1, 3]),
        (DomainOrder::SIZE.in_([Size::ExtraLarge]), vec![2, 4]),
        (DomainOrder::NOTE.eq("order 2"), vec![2]),
        (DomainOrder::QUANTITY.gt(11), vec![3, 4]),
        (DomainOrder::PREVIOUS.is_null(), vec![1]),
    ];

    seed_rows(e, &all).await;

    for (condition, expected) in filters {
        let found = domain_ids(e, condition).await.expect("a domain filters");

        assert_eq!(found, expected);
    }

    let changed = update::<DomainOrder>()
        .set(DomainOrder::STATUS, &Status::New)
        .set(DomainOrder::PREVIOUS, &None)
        .set(DomainOrder::SIZE, &Size::ExtraLarge)
        .set(DomainOrder::NOTE, "changed")
        .set(DomainOrder::QUANTITY, &99)
        .filter(DomainOrder::ID.eq(4))
        .affected()
        .execute(e)
        .await
        .expect("domains are set");
    let read = select::<DomainOrder>()
        .order_by(DomainOrder::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("domains decode");

    all[3] = DomainOrder {
        id: 4,
        status: Status::New,
        previous: None,
        size: Size::ExtraLarge,
        note: "changed".into(),
        quantity: 99,
    };

    assert_eq!(changed, 1);
    assert_eq!(read, all);
}

/// PostgreSQL has no `=` for a domain over an enum, whatever writes the SQL,
/// so its server refuses the filter. Without domains the column is the enum.
pub async fn case_a_domain_over_an_enum_compares_where_the_engine_can<E: Executor>(e: &E) {
    seed_rows(e, &domain_orders()).await;

    let found = domain_ids(e, DomainOrder::STATUS.eq(Status::Paused)).await;

    if e.dialect().id() == DialectId::Postgres {
        let error = format!("{:?}", found.expect_err("no operator"));

        assert!(error.contains(UNDEFINED_FUNCTION), "{error}");
    } else {
        assert_eq!(found.expect("an enum filters"), [3]);
    }
}
