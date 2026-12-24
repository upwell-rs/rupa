//! The cases of advisory locks: an application's own lock statements are
//! statements, and the releases rupa sends on its own account are none.
//! Written once and emitted for both modes; an engine without advisory
//! locks (SQLite) refuses them, so it skips these.

use rupa::core::Capability;
use rupa::lock::{LockKey, LockNamespace};
use rupa::prelude::*;
use rupa::{Dialect, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{NOTHING, captured_async, captured_sync};

const OBSERVED: LockNamespace = LockNamespace::new("conformance-observed");

fn key(case: &str) -> LockKey {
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
    ($mode:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The cases of one mode.
        pub mod $mode {
            use super::*;
            use rupa::$mode::{Transactional, TxConnection};
            use rupa::lock::$mode::{Locking as _, SessionLocking as _};

            /// A lock the application takes or releases itself is a `lock`
            /// statement, for a transaction and for the session. The end of
            /// a transaction releases its locks unreported.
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

                assert_eq!(reported.operations(), ["lock"; 3]);
            }

            /// A release the connection owes is sent before its next
            /// statement, and only that statement is reported.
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
                assert_eq!(reported.operations(), ["raw"]);
            }
        }
    };
}

lock_cases!(sync, captured_sync, [], []);
lock_cases!(asynchronous, captured_async, [async], [.await]);
