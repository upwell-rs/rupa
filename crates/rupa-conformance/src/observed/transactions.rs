//! The cases of transactions that apply a security context or fail to begin
//! or commit, written once and emitted for both modes.

use rupa::core::Capability;
use rupa::prelude::*;
use rupa::{Dialect, DialectId, SecurityContext, TxError, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{captured_async, captured_sync};

/// A setting of the security context, which nothing reported may hold.
const TENANT: &str = "observed-tenant";

macro_rules! transaction_cases {
    ($mode:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The cases of one mode.
        pub mod $mode {
            use super::*;
            use rupa::$mode::{Executor, Transaction, Transactional, TxConnection};

            /// Applying a security context is an operation of its own, whose
            /// settings are not reported.
            pub $($async)* fn a_security_context<E>(e: &E)
            where
                E: Transactional,
                E::Error: From<TxError>,
            {
                if !e.dialect().supports(Capability::NativeRls) {
                    return;
                }

                let capture = Capture::new(Level::TRACE);
                let context = SecurityContext::new().set("tenant", TENANT);

                $captured!(capture, {
                    let tx = e
                        .try_begin_with_security(TxOptions::default(), context)
                        $($await)*
                        .expect("begin");

                    tx.commit()$($await)*.expect("commit");
                });

                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .in_a_transaction()
                    .hiding(&[TENANT]);

                assert_eq!(reported.operations(), ["security"]);
            }

            /// Runs `sql`, which controls transactions behind the guards'
            /// backs.
            $($async)* fn control<E: Executor>(e: &E, sql: &'static str) {
                raw().sql(sql).affected().execute(e)$($await)*.expect("runs");
            }

            /// A `BEGIN` and a `COMMIT` that fail are failures of their
            /// transactions, once each. SQLite refuses them while a
            /// transaction is open or none is, the others on a connection
            /// that is unusable, as `e` is afterwards on every engine.
            pub $($async)* fn steps_that_fail<E>(e: &E)
            where
                E: Transactional + TxConnection,
            {
                let capture = Capture::new(Level::TRACE);
                let is_sqlite = e.dialect().id() == DialectId::Sqlite;

                $captured!(capture, {
                    if is_sqlite {
                        control(e, "BEGIN")$($await)*;
                        assert!(e.begin()$($await)*.is_err());
                        control(e, "ROLLBACK")$($await)*;
                    }

                    let tx = e.begin()$($await)*.expect("begin");

                    if is_sqlite {
                        control(&tx, "COMMIT")$($await)*;
                    } else {
                        e.poison();
                    }

                    assert!(tx.commit()$($await)*.is_err());

                    if !is_sqlite {
                        assert!(e.begin()$($await)*.is_err());
                    }
                });

                let reported = Reported::of(&capture).on(e.dialect().id());
                let mut steps: Vec<_> = reported
                    .failed_steps
                    .iter()
                    .map(|failure| (failure.what.as_deref(), failure.within))
                    .collect();

                steps.sort();

                assert_eq!(
                    steps,
                    [
                        (Some("begin"), Some("transaction")),
                        (Some("commit"), Some("transaction")),
                    ]
                );
                assert_eq!(reported.transactions, ["failed", "failed"]);
            }
        }
    };
}

transaction_cases!(sync, captured_sync, [], []);
transaction_cases!(asynchronous, captured_async, [async], [.await]);
