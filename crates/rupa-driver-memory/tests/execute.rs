//! `query.execute(&engine)` (the prelude's `Execute`): the engine decides whether the result comes back
//! directly or as a future to `.await`.

use rupa::prelude::*;
use rupa_conformance::{Item, items};
use rupa_core::ResultError;
use rupa_core::asynchronous::{self, Blocking, Pool as _, SingleConnection};
use rupa_core::exec::ExecError;
use rupa_core::sem::LikeError;
use rupa_core::sync::BoxExecutor;
use rupa_driver_memory::{MemoryDb, MemoryError};

fn seeded() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Item>();
    insert::<Item>()
        .values(&items())
        .affected()
        .execute(&db)
        .expect("items are seeded");

    db
}

#[test]
fn a_sync_engine_returns_the_result() {
    let db = seeded();

    let all = select::<Item>()
        .order_by(Item::ID.asc())
        .all()
        .execute(&db)
        .expect("select runs");
    let missing = select::<Item>()
        .filter(Item::ID.eq(99))
        .one()
        .execute(&db)
        .expect_err("no item 99");

    assert_eq!(all, items());
    assert!(matches!(
        missing.result_error(),
        Some(&ResultError::NotFound)
    ));
}

#[test]
fn a_like_pattern_ending_in_an_escape_is_a_like_error() {
    let db = seeded();

    let error = select::<Item>()
        .filter(Item::NAME.like("a\\"))
        .all()
        .execute(&db)
        .expect_err("the pattern ends in an escape");

    assert!(matches!(
        error,
        MemoryError::Like(LikeError::TrailingEscape)
    ));
}

#[test]
fn an_async_engine_returns_a_future() {
    let db = seeded().into_async();

    let removed = pollster::block_on(
        delete::<Item>()
            .filter(Item::ACTIVE.eq(true))
            .affected()
            .execute(&db),
    )
    .expect("delete runs");
    let left = pollster::block_on(select::<Item>().all().execute(&db)).expect("select runs");

    assert_eq!(removed, 3);
    assert_eq!(left.len(), items().len() - 3);
}

#[test]
fn a_blocking_sync_engine_is_awaited() {
    let db = Blocking(seeded());

    let exists = pollster::block_on(
        select::<Item>()
            .filter(Item::ID.eq(2))
            .exists()
            .execute(&db),
    )
    .expect("exists runs");

    assert!(exists);
}

#[test]
fn erased_and_pooled_engines_keep_their_mode() {
    let boxed = BoxExecutor::new(seeded());
    let boxed_async = asynchronous::BoxExecutor::new(seeded().into_async());
    let pool = SingleConnection::new(seeded().into_async());
    let pooled = pollster::block_on(pool.get()).expect("the connection is free");

    let sync = select::<Item>().all().execute(&boxed).expect("runs");
    let awaited = pollster::block_on(select::<Item>().all().execute(&boxed_async)).expect("runs");
    let through_pool = pollster::block_on(select::<Item>().all().execute(&pooled)).expect("runs");

    assert_eq!(sync.len(), items().len());
    assert_eq!(awaited.len(), items().len());
    assert_eq!(through_pool.len(), items().len());
}

#[test]
fn raw_sql_holding_run_time_text_is_unsupported() {
    let db = seeded();
    let table = String::from("items");

    let named = raw()
        .sql("SELECT id FROM ")
        .ident(table)
        .rows::<Vec<i64>>()
        .execute(&db)
        .expect_err("a run-time name is raw SQL");
    let text = raw()
        .sql("SELECT id FROM items")
        .sql_unchecked(String::from(" ORDER BY id"))
        .rows::<Vec<i64>>()
        .execute(&db)
        .expect_err("run-time text is raw SQL");

    assert!(matches!(named, MemoryError::Unsupported(_)), "{named:?}");
    assert!(matches!(text, MemoryError::Unsupported(_)), "{text:?}");
}
