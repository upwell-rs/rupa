//! The case of a pool without a free connection, written once and emitted for
//! both modes.

use std::time::Duration;

use rupa::{DbConfig, Dialect, Execute, PoolConfig, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::{Failure, Reported};
use super::{NOTHING, captured_async, captured_sync};

/// A config for [`run_observed_checkout`]: a pool of one connection to `url`
/// that soon gives up on a checkout.
pub fn impatient_pool_of_one(url: &str) -> DbConfig {
    let pool = PoolConfig::default()
        .max_size(1)
        .acquire_timeout(Some(Duration::from_millis(500)));

    DbConfig::new(url).pool(pool)
}

/// Checks that `reported` holds nothing but `count` checkouts from a pool of
/// `system` whose wait ran out, each a warning of its own.
pub(super) fn assert_timed_out(reported: &Reported, system: &str, count: usize) {
    let expected: Vec<_> = (0..count)
        .map(|_| Failure {
            what: Some(system.to_owned()),
            error: Some("Timeout(Pool)".to_owned()),
            within: None,
        })
        .collect();

    assert_eq!(reported.timed_out_checkouts, expected);
}

macro_rules! checkout_case {
    ($(#[$doc:meta])* $name:ident, $mode:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        $(#[$doc])*
        pub $($async)* fn $name<P: rupa::$mode::Pool>(pool: &P) {
            let handed_out = Capture::new(Level::TRACE);
            let refused = Capture::new(Level::TRACE);

            let held = $captured!(handed_out, {
                pool.get()$($await)*.expect("a free connection")
            });

            $captured!(refused, {
                let nothing = raw().sql(NOTHING).rows::<Vec<i64>>();

                assert!(pool.get()$($await)*.is_err());
                assert!(pool.begin()$($await)*.is_err());
                assert!(nothing.execute(pool)$($await)*.is_err());
            });
            drop(held);

            let refused = Reported::of(&refused);

            assert_timed_out(&Reported::of(&handed_out), pool.dialect().id().as_str(), 0);
            assert_timed_out(&refused, pool.dialect().id().as_str(), 3);
            assert!(refused.statements.is_empty(), "{refused:?}");
            assert!(refused.transactions.is_empty(), "{refused:?}");
            assert!(refused.work.is_empty(), "{refused:?}");
        }
    };
}

checkout_case!(
    /// Checks that `pool`, opened with [`impatient_pool_of_one`], warns once
    /// for each checkout that waited in vain, whatever it was for, and says
    /// nothing of one that succeeded.
    run_observed_checkout,
    asynchronous,
    captured_async,
    [async],
    [.await]
);
checkout_case!(
    /// [`run_observed_checkout`] of a sync pool.
    run_observed_checkout_sync,
    sync,
    captured_sync,
    [],
    []
);
