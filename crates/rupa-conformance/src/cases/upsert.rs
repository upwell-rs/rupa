//! Upserts: one statement that inserts a row or handles the conflict on its
//! unique key. Where the dialects report differently (affected-row counts,
//! what `outcome()` can tell), the case says what each one reports.

use rupa::Upserted;
use rupa::core::SqlType;
use rupa::core::ir::Statement;
use rupa::core::query::Expect;
use rupa::excluded;

use super::*;
use crate::fixture::{NewSetting, Setting};

fn dialect<E: AsyncExecutor>(e: &E) -> DialectId {
    e.dialect().id()
}

async fn settings<E: AsyncExecutor>(e: &E) -> Vec<Setting> {
    select::<Setting>()
        .order_by(Setting::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("select settings")
}

async fn put<E: AsyncExecutor>(e: &E, row: &NewSetting) -> u64 {
    insert::<Setting>()
        .value(row)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update((Setting::VALUE, Setting::HITS))
        .affected()
        .execute(e)
        .await
        .expect("upsert")
}

fn setting(id: i64, stack: &str, key: &str, value: &str, hits: i64) -> Setting {
    Setting {
        id,
        stack: stack.into(),
        key: key.into(),
        value: value.into(),
        hits,
    }
}

/// An updated row counts once, except on MySQL, which counts it twice.
fn updated_count<E: AsyncExecutor>(e: &E) -> u64 {
    match dialect(e) {
        DialectId::MySql => 2,
        _ => 1,
    }
}

pub async fn case_upsert_inserts_then_updates<E: AsyncExecutor>(e: &E) {
    let first = NewSetting::new("prod", "theme", "dark");
    let changed = NewSetting {
        hits: 5,
        ..NewSetting::new("prod", "theme", "light")
    };

    assert_eq!(put(e, &first).await, 1, "no row had the key: inserted");
    assert_eq!(put(e, &changed).await, updated_count(e));
    assert_eq!(
        settings(e).await,
        [setting(1, "prod", "theme", "light", 5)],
        "the existing row is updated in place, its id kept"
    );
}

pub async fn case_upsert_do_nothing_keeps_the_row<E: AsyncExecutor>(e: &E) {
    let keep = || {
        insert::<Setting>()
            .value(&NewSetting::new("prod", "theme", "ignored"))
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_nothing()
            .affected()
    };
    put(e, &NewSetting::new("prod", "theme", "dark")).await;

    let skipped = keep().execute(e).await.expect("do nothing");

    let expected = match dialect(e) {
        DialectId::MySql => 1,
        _ => 0,
    };
    assert_eq!(skipped, expected, "MySQL counts a row left as it was");

    let written = insert::<Setting>()
        .value(&NewSetting::new("prod", "theme", "ignored"))
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_nothing()
        .build::<bool>()
        .execute(e)
        .await;
    match dialect(e) {
        DialectId::MySql => assert!(
            written.is_err(),
            "MySQL counts a skip 1, so a bool cannot say whether it wrote"
        ),
        _ => assert!(!written.expect("do nothing as a bool"), "skipped"),
    }

    assert_eq!(settings(e).await, [setting(1, "prod", "theme", "dark", 1)]);
}

/// Each assignment sees the existing row as it was, and `excluded(..)` the
/// proposed one.
pub async fn case_upsert_assignments_read_existing_and_proposed<E: AsyncExecutor>(e: &E) {
    put(e, &NewSetting::new("prod", "theme", "dark")).await;

    let n = insert::<Setting>()
        .value(&NewSetting::new("prod", "theme", "light"))
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update_set([
            Setting::VALUE.to(Setting::STACK),
            Setting::KEY.to(excluded(Setting::KEY)),
            Setting::HITS.to(10_i64),
        ])
        .affected()
        .execute(e)
        .await
        .expect("upsert with assignments");

    assert_eq!(n, updated_count(e));
    assert_eq!(settings(e).await, [setting(1, "prod", "theme", "prod", 10)]);
}

pub async fn case_upsert_several_rows<E: AsyncExecutor>(e: &E) {
    put(e, &NewSetting::new("prod", "theme", "dark")).await;
    let rows = [
        NewSetting::new("prod", "theme", "light"),
        NewSetting::new("prod", "lang", "en"),
    ];

    let n = insert::<Setting>()
        .values(&rows)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update(Setting::VALUE)
        .affected()
        .execute(e)
        .await
        .expect("upsert of several rows");

    assert_eq!(n, updated_count(e) + 1);
    let stored = settings(e).await;
    assert_eq!(stored.len(), 2, "one row updated, one inserted: {stored:?}");
    assert_eq!(stored[0].value, "light");
    assert_eq!(
        (stored[1].key.as_str(), stored[1].value.as_str()),
        ("lang", "en")
    );
}

/// What `outcome()` reports, per dialect (see `Upserted`).
pub async fn case_upsert_outcome<E: AsyncExecutor>(e: &E) {
    let update = |value| {
        insert::<Setting>()
            .value(&NewSetting::new("prod", "theme", value))
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_update(Setting::VALUE)
            .outcome()
    };
    let nothing = || {
        insert::<Setting>()
            .value(&NewSetting::new("prod", "theme", "ignored"))
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_nothing()
            .outcome()
    };

    match dialect(e) {
        DialectId::Postgres | DialectId::Memory => {
            let inserted = update("dark").execute(e).await.expect("first upsert");
            let updated = update("light").execute(e).await.expect("second upsert");
            let skipped = nothing().execute(e).await.expect("do nothing");

            assert_eq!(
                [inserted, updated, skipped],
                [Upserted::Inserted, Upserted::Updated, Upserted::Skipped]
            );
            assert_eq!(settings(e).await[0].value, "light");
        }
        DialectId::Sqlite => {
            let inserted = nothing().execute(e).await.expect("first upsert");
            let refused = update("light").execute(e).await;
            let skipped = nothing().execute(e).await.expect("do nothing");

            assert_eq!([inserted, skipped], [Upserted::Inserted, Upserted::Skipped]);
            assert!(
                refused.is_err(),
                "SQLite cannot tell an inserted row from an updated one"
            );
            assert_eq!(settings(e).await[0].value, "ignored", "nothing ran");
        }
        DialectId::MySql => {
            let update = update("dark").execute(e).await;
            let nothing = nothing().execute(e).await;

            assert!(update.is_err(), "MySQL cannot tell what an upsert did");
            assert!(nothing.is_err(), "MySQL cannot tell what an upsert did");
            assert_eq!(settings(e).await, [], "nothing ran");
        }
        other => panic!("no expected upsert outcomes for {other:?}"),
    }

    let several = insert::<Setting>()
        .values(&[
            NewSetting::new("a", "b", "c"),
            NewSetting::new("d", "e", "f"),
        ])
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_nothing()
        .outcome()
        .execute(e)
        .await;
    assert!(several.is_err(), "an outcome covers one row");
}

/// The stored row comes back, inserted or updated; a skipped one does not.
pub async fn case_upsert_returning<E: AsyncExecutor>(e: &E) {
    if !returning(e) {
        return;
    }

    let row = NewSetting::new("prod", "theme", "dark");

    let inserted = insert::<Setting>()
        .value(&row)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update(Setting::VALUE)
        .returning_one()
        .execute(e)
        .await
        .expect("returning insert");
    let updated = insert::<Setting>()
        .value(&NewSetting::new("prod", "theme", "light"))
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update(Setting::VALUE)
        .returning_one()
        .execute(e)
        .await
        .expect("returning update");
    let skipped = insert::<Setting>()
        .value(&row)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_nothing()
        .returning_one()
        .execute(e)
        .await
        .expect("returning skip");

    assert_eq!(inserted, Some(setting(1, "prod", "theme", "dark", 1)));
    assert_eq!(updated.map(|s| (s.id, s.value)), Some((1, "light".into())));
    assert_eq!(skipped, None);
}

/// A target names the conflict it handles; a conflict on another unique key
/// stays an error everywhere (MySQL refuses the target before running).
pub async fn case_upsert_other_keys_still_conflict<E: AsyncExecutor>(e: &E) {
    put(e, &NewSetting::new("prod", "theme", "dark")).await;

    let r = insert::<Setting>()
        .value(&NewSetting::new("prod", "theme", "light"))
        .on_conflict(Setting::ID)
        .do_update(Setting::VALUE)
        .affected()
        .execute(e)
        .await;

    assert!(r.is_err(), "the (stack, key) conflict is not the id's");
    assert_eq!(settings(e).await[0].value, "dark");
}

/// A named constraint works where the dialect can name one; SQLite cannot.
pub async fn case_upsert_on_constraint<E: AsyncExecutor>(e: &E) {
    put(e, &NewSetting::new("prod", "theme", "dark")).await;

    let r = insert::<Setting>()
        .value(&NewSetting::new("prod", "theme", "light"))
        .on_constraint("settings_stack_key")
        .do_update(Setting::VALUE)
        .affected()
        .execute(e)
        .await;

    match dialect(e) {
        DialectId::Sqlite => assert!(r.is_err(), "SQLite cannot name a constraint"),
        _ => {
            assert_eq!(r.expect("upsert on a named constraint"), updated_count(e));
            assert_eq!(settings(e).await[0].value, "light");
        }
    }
}

/// A proposed row that breaks `NOT NULL` is refused even when its key
/// exists, whether the action skips the row or updates only columns the
/// `NULL` is not in: every engine checks the row before it handles the
/// conflict.
pub async fn case_upsert_checks_not_null_before_the_conflict<E: AsyncExecutor>(e: &E) {
    let row = NewSetting::new("prod", "theme", "dark");
    let upserts = [
        insert::<Setting>()
            .value(&row)
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_nothing()
            .affected(),
        insert::<Setting>()
            .value(&row)
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_update(Setting::HITS)
            .affected(),
    ];

    put(e, &row).await;

    for upsert in upserts {
        let Statement::Insert(mut proposed) = upsert.into_statement() else {
            panic!("an upsert is an insert");
        };
        let at = proposed
            .columns
            .iter()
            .position(|c| *c == "value")
            .expect("the insert sets the value");

        proposed.rows[0][at] = ExprNode::Param(Value::Null(SqlType::Text));

        let result = e
            .execute(&Statement::Insert(proposed), Expect::Affected)
            .await;

        assert!(result.is_err(), "a NULL value is refused: {result:?}");
    }

    assert_eq!(
        settings(e).await,
        [setting(1, "prod", "theme", "dark", 1)],
        "the existing row is untouched"
    );
}
