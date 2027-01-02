//! What the cache leaves out: bypasses, errors, its capacity and its use
//! from several threads.

use chrono::{TimeZone, Utc};
use rupa_core::SecurityContext;
use rupa_core::dialect::{MySql, Postgres};
use rupa_core::ir::Statement;
use rupa_core::prelude::*;
use rupa_sql::cache::MAX_CACHED_SQL_LEN;
use rupa_sql::{CacheStats, RenderCache};

use super::fixtures::{Prefs, User};
use super::{DIALECTS, by_email, check, stats};

#[test]
fn security_contexts_and_huge_statements_bypass_the_cache() {
    let cache = RenderCache::new(8);
    let ctx = Statement::ApplySecurity(SecurityContext::new().set("tenant_id", "1"));
    check(&cache, &ctx, &Postgres);
    let many: Vec<i64> = (0..(MAX_CACHED_SQL_LEN as i64 / 4)).collect();
    let huge = select::<User>()
        .filter(User::ID.in_(many))
        .all()
        .into_statement();
    check(&cache, &huge, &Postgres);
    assert_eq!(stats(&cache), (0, 0, 2));
    assert_eq!(cache.stats().entries, 0);
}

#[test]
fn errors_are_returned_not_cached() {
    let cache = RenderCache::new(8);
    let returning = insert::<User>()
        .values(&User {
            id: 1,
            email: "a".into(),
            nickname: None,
            active: true,
            created_at: Utc.timestamp_opt(0, 0).unwrap(),
            prefs: Prefs {
                theme: "t".into(),
                beta: true,
            },
            old_prefs: None,
        })
        .returning_one()
        .into_statement();
    assert!(
        cache.render(&returning, &MySql).is_err(),
        "MySQL has no RETURNING"
    );
    assert!(cache.render(&returning, &MySql).is_err(), "still an error");
    assert_eq!(cache.stats().entries, 0);
    check(&cache, &returning, &Postgres);
}

#[test]
fn capacity_bounds_the_cache() {
    let cache = RenderCache::new(32);
    for n in 1..=200usize {
        let ids: Vec<i64> = (0..n as i64).collect();
        let s = select::<User>()
            .filter(User::ID.in_(ids))
            .all()
            .into_statement();
        check(&cache, &s, &Postgres);
    }
    // 16 shards of ceil(32 / 16) = 2.
    assert!(cache.stats().entries <= 32, "{:?}", cache.stats());
    cache.set_capacity(0);
    assert_eq!(cache.stats().entries, 0);
    check(&cache, &by_email("a"), &Postgres);
    assert_eq!(cache.stats().entries, 0, "capacity 0 caches nothing");
    cache.set_capacity(16);
    check(&cache, &by_email("a"), &Postgres);
    check(&cache, &by_email("b"), &Postgres);
    assert_eq!(cache.stats().hits, 1);
    cache.clear();
    assert_eq!(
        cache.stats(),
        CacheStats {
            capacity: 16,
            ..CacheStats::default()
        }
    );
}

#[test]
fn concurrent_renders_agree() {
    let cache = RenderCache::new(64);
    std::thread::scope(|s| {
        for t in 0..8 {
            let cache = &cache;
            s.spawn(move || {
                for i in 0..200 {
                    let email = format!("{t}-{i}");
                    for dialect in DIALECTS {
                        check(cache, &by_email(&email), dialect);
                    }
                }
            });
        }
    });
    let (hits, misses, _) = stats(&cache);
    assert_eq!(hits + misses, 8 * 200 * 3);
    assert!(misses <= 8 * 3, "each shape misses at most once per thread");
}
