//! Which statements share a cached text and which get their own.

use chrono::{TimeZone, Utc};
use rupa_core::Value;
use rupa_core::dialect::Postgres;
use rupa_core::prelude::*;
use rupa_sql::RenderCache;

use super::fixtures::{Prefs, User};
use super::{DIALECTS, by_email, check, stats};

#[test]
fn same_shape_reuses_sql_and_binds_new_values() {
    let cache = RenderCache::new(64);
    let first = cache.render(&by_email("a@x"), &Postgres).unwrap();
    let second = cache.render(&by_email("b@x"), &Postgres).unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&first.sql, &second.sql),
        "one shared text"
    );
    assert_eq!(first.params[0], Value::Text("a@x".into()));
    assert_eq!(
        second.params[0],
        Value::Text("b@x".into()),
        "values are never cached"
    );
    assert_eq!(stats(&cache), (1, 1, 0));
    check(&cache, &by_email("c@x"), &Postgres);
}

#[test]
fn different_shapes_and_dialects_get_their_own_entries() {
    // Roomy: shards fill unevenly, and this test wants no evictions.
    let cache = RenderCache::new(1024);
    let statements = [
        by_email("a"),
        select::<User>()
            .filter(User::EMAIL.ne("a"))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::ID.in_([1, 2]))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::ID.in_([1, 2, 3]))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::ID.in_(Vec::<i64>::new()))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::NICKNAME.is_null())
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::PREFS.path("theme").cast::<String>().eq("dark"))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::PREFS.path("beta").cast::<bool>().eq(true))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::EMAIL.cast::<rupa_core::VarChar<8>>().eq("a"))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::EMAIL.cast::<rupa_core::VarChar<9>>().eq("a"))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::NICKNAME.cast::<rupa_core::VarChar<8>>().eq("a"))
            .all()
            .into_statement(),
        select::<User>()
            .filter(User::ID.gt(1))
            .order_by(User::NICKNAME.desc())
            .offset(5)
            .all()
            .into_statement(),
        delete::<User>().by_id(&7).affected().into_statement(),
        update::<User>()
            .set(User::EMAIL, "z")
            .filter(User::ID.eq(1))
            .affected()
            .into_statement(),
        raw()
            .sql("SELECT 1 WHERE 1 = ")
            .bind(1i64)
            .rows::<Vec<User>>()
            .into_statement(),
    ];
    for dialect in DIALECTS {
        let mut seen = std::collections::HashSet::new();
        for s in &statements {
            let sql = check(&cache, s, dialect);
            assert!(seen.insert(sql), "distinct shapes render distinctly");
        }
    }

    let (hits, misses, _) = stats(&cache);
    assert_eq!((hits, misses), (0, (statements.len() * 3) as u64));
    for dialect in DIALECTS {
        for s in &statements {
            check(&cache, s, dialect);
        }
    }

    assert_eq!(
        stats(&cache).0,
        (statements.len() * 3) as u64,
        "second round all hits"
    );
}

#[test]
fn multi_row_inserts_bind_every_row() {
    let cache = RenderCache::new(64);
    let user = |id: i64| User {
        id,
        email: format!("{id}@x"),
        nickname: (id % 2 == 0).then(|| format!("n{id}")),
        active: true,
        created_at: Utc.timestamp_opt(id, 0).unwrap(),
        prefs: Prefs {
            theme: "dark".into(),
            beta: false,
        },
        old_prefs: None,
    };
    for dialect in DIALECTS {
        let a = insert::<User>()
            .values(&[user(1), user(2)])
            .affected()
            .into_statement();
        let b = insert::<User>()
            .values(&[user(3), user(4)])
            .affected()
            .into_statement();
        check(&cache, &a, dialect);
        check(&cache, &b, dialect);
    }

    assert_eq!(stats(&cache).0, 3);
}
