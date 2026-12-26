//! The cases of a script run on an executor itself: only sending it is
//! observed.

use std::fmt::Debug;

use rupa::core::Capability;
use rupa::core::query::Expect;
use rupa::lock::asynchronous::SessionLocking as _;
use rupa::{Dialect, raw};
use tracing::Level;

use super::capture::Capture;
use super::locks::key;
use super::reported::Reported;
use super::{NOTHING, captured_async, captured_sync};

/// The text in [`SCRIPT`], which nothing reported may hold.
const MARKER: &str = "observed-script";

/// A script every database runs.
const SCRIPT: &str = "SELECT 'observed-script';";

macro_rules! script_case {
    ($(#[$doc:meta])* $name:ident, $mode:ident, $run:path, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        $(#[$doc])*
        pub $($async)* fn $name<E: rupa::$mode::Portal, R: Debug>(e: &E, script: impl $run) {
            let capture = Capture::new(Level::TRACE);
            let statement = raw().sql(NOTHING).rows::<Vec<i64>>().into_statement();
            let cursor = e.cursor(statement, Expect::Many, None).expect("opens");

            let refused = $captured!(capture, { script(SCRIPT)$($await)*.is_err() });

            drop(cursor);

            assert!(refused, "a stream is open");
            assert_eq!(Reported::of(&capture).operations(), [""; 0]);

            let capture = Capture::new(Level::TRACE);

            $captured!(capture, {
                script(SCRIPT)$($await)*.expect("runs");
            });

            let reported = Reported::of(&capture)
                .hiding(&[MARKER])
                .on(e.dialect().id())
                .succeeded();

            assert_eq!(reported.statements.len(), 1, "{reported:?}");
            assert_eq!(reported.operations(), ["raw"]);
            assert_eq!(reported.statements[0].sql, None);
        }
    };
}

script_case!(
    /// Checks what `script`, which runs a script on `e`, reports: no statement
    /// when `e` refuses it while a stream is open, as nothing was sent, and
    /// else one `raw` statement without its text.
    refused_then_run,
    asynchronous,
    AsyncFn(&str) -> Result<(), R>,
    captured_async,
    [async],
    [.await]
);
script_case!(
    /// [`run_observed_script`] of a sync driver, without what its connection
    /// owes apart from the script.
    run_observed_script_sync,
    sync,
    Fn(&str) -> Result<(), R>,
    captured_sync,
    [],
    []
);

/// Checks what `script`, which runs a script on `e`, reports: no statement
/// when `e` refuses it while a stream is open, else one `raw` statement without
/// its text, and what the connection owes apart from the script.
pub async fn run_observed_script<E, R>(e: &E, script: impl AsyncFn(&str) -> Result<(), R>)
where
    E: rupa::asynchronous::Portal + rupa::asynchronous::TxConnection,
    R: Debug,
{
    refused_then_run(e, &script).await;

    if !e.dialect().supports(Capability::AdvisoryLocks) {
        return;
    }

    let capture = Capture::new(Level::TRACE);
    let guard = e.lock_session(key("script")).await.expect("locked");

    captured_async!(capture, {
        drop(guard);
        script(SCRIPT).await.expect("runs");
    });

    let reported = Reported::of(&capture).on(e.dialect().id()).succeeded();

    assert_eq!(reported.operations(), ["lock", "raw"]);
    assert!(
        reported
            .statements
            .iter()
            .all(|statement| statement.within.is_none())
    );
}
