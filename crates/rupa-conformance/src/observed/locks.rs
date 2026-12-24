//! The cases of advisory locks: an application's own lock statements are
//! statements, and so are the releases its connection owes for them.
//! Written once and emitted for both modes; an engine without advisory
//! locks (SQLite) refuses them, so it skips these.

use rupa::core::Capability;
use rupa::lock::{LockKey, LockNamespace};
use rupa::prelude::*;
use rupa::{Dialect, DialectId, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{NOTHING, captured_async, captured_sync};
use crate::rows::loaded::items_in_twos;

const OBSERVED: LockNamespace = LockNamespace::new("conformance-observed");

pub(super) fn key(case: &str) -> LockKey {
    OBSERVED.key(case)
}

/// Leaves the release of a held session lock owed to its connection, as
/// dropping an async guard does. A sync guard sends its release while it is
/// dropped, through the executor and so as a `lock` statement; its
/// connection owes one only where `defer_unlock` is called.
macro_rules! owe_release {
    (sync, $e:ident, $guard:ident) => {
        let key = $guard.key();

        std::mem::forget($guard);
        $e.defer_unlock(key);
    };
    (asynchronous, $e:ident, $guard:ident) => {
        drop($guard);
    };
}

macro_rules! lock_cases {
    ($mode:ident, $read:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The cases of one mode.
        pub mod $mode {
            use super::*;
            use crate::rows::$read::collect;
            use rupa::$mode::{Portal, Transactional, TxConnection};
            use rupa::lock::$mode::{Locking as _, SessionLocking as _};

            /// A lock the application takes or releases itself is a `lock`
            /// statement, for a transaction and for the session. The end of
            /// a transaction releases its locks: PostgreSQL does it unasked,
            /// while MySQL has session locks only, so a release is sent and
            /// reported.
            pub $($async)* fn an_application_lock<E: Transactional + TxConnection>(e: &E) {
                if !e.dialect().supports(Capability::AdvisoryLocks) {
                    return;
                }

                let capture = Capture::new(Level::TRACE);

                $captured!(capture, {
                    let tx = e.begin()$($await)*.expect("begin");

                    tx.lock(key("transaction"))$($await)*.expect("locked");
                    tx.commit()$($await)*.expect("commit");

                    let guard = e.lock_session(key("session"))$($await)*.expect("locked");

                    guard.unlock()$($await)*.expect("unlocked");
                });

                let reported = Reported::of(&capture).on(e.dialect().id()).succeeded();
                let releases = match e.dialect().id() {
                    DialectId::MySql => 1,
                    _ => 0,
                };

                assert_eq!(reported.operations(), vec!["lock"; 3 + releases]);
            }

            /// A release the connection owes is sent before its next
            /// statement, and reported when it is.
            pub $($async)* fn an_owed_lock_release<E: Transactional + TxConnection>(e: &E) {
                if !e.dialect().supports(Capability::AdvisoryLocks) {
                    return;
                }

                let capture = Capture::new(Level::TRACE);
                let guard = e.lock_session(key("owed"))$($await)*.expect("locked");

                $captured!(capture, {
                    owe_release!($mode, e, guard);
                    assert!(e.is_dirty(), "the release is owed");
                    raw()
                        .sql(NOTHING)
                        .rows::<Vec<i64>>()
                        .execute(e)
                        $($await)*
                        .expect("runs");
                });

                let reported = Reported::of(&capture).on(e.dialect().id()).succeeded();

                assert!(!e.is_dirty(), "the release was sent");
                assert_eq!(reported.operations(), ["lock", "raw"]);
            }

            /// A release owed when a stream opens a snapshot is sent before
            /// the snapshot's `BEGIN`, and so outside its transaction. Reads
            /// the items `a_stream_that_opens_a_snapshot` made.
            pub $($async)* fn a_lock_release_owed_to_a_stream<E>(e: &E)
            where
                E: Portal + Transactional + TxConnection,
            {
                if !e.dialect().supports(Capability::AdvisoryLocks) {
                    return;
                }

                let capture = Capture::new(Level::TRACE);
                let guard = e.lock_session(key("owed"))$($await)*.expect("locked");

                let batches = $captured!(capture, {
                    owe_release!($mode, e, guard);
                    collect(items_in_twos().execute(&e))$($await)*
                });
                let reported = Reported::of(&capture).on(e.dialect().id()).succeeded();
                let (release, reads) = reported.statements.split_first().expect("a release");

                assert!(batches.iter().all(Result::is_ok));
                assert_eq!(release.operation.as_deref(), Some("lock"));
                assert_eq!(release.within, None);
                assert!(!reads.is_empty());
                assert!(reads.iter().all(|read| read.within == Some("transaction")));
            }
        }
    };
}

lock_cases!(sync, iterate, captured_sync, [], []);
lock_cases!(asynchronous, poll, captured_async, [async], [.await]);
