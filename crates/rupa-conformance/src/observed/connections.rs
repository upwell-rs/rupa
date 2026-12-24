//! The cases of opening a connection, written once and emitted for both
//! modes.

use rupa::DialectId;
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{captured_async, captured_sync};

/// What the refused URL holds, which nothing reported may.
const SECRETS: [&str; 5] = [
    "observed-user",
    "observed-password",
    "127.0.0.1",
    "observed-database",
    "://",
];

/// A URL of `dialect` nothing listens at: port 1 of this machine, or a file in
/// a directory that does not exist.
fn refused_url(dialect: DialectId) -> &'static str {
    match dialect {
        DialectId::Postgres => {
            "postgres://observed-user:observed-password@127.0.0.1:1/observed-database"
        }
        DialectId::MySql => "mysql://observed-user:observed-password@127.0.0.1:1/observed-database",
        _ => "sqlite:///observed-user/observed-password/observed-database",
    }
}

macro_rules! connection_case {
    ($(#[$doc:meta])* $name:ident, $connect:path, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        $(#[$doc])*
        pub $($async)* fn $name<C, E>(
            dialect: DialectId,
            url: &str,
            connect: impl $connect,
        ) {
            let capture = Capture::new(Level::TRACE);

            let (opened, refused) = $captured!(capture, {
                let opened = connect(url.to_owned())$($await)*.is_ok();
                let refused = connect(refused_url(dialect).to_owned())$($await)*.is_err();

                (opened, refused)
            });
            let mut reported = Reported::of(&capture).hiding(&[url]).hiding(&SECRETS);
            let failed = reported.work.pop().expect("two connections");
            let succeeded = reported.work.pop().expect("two connections");

            assert!(opened && refused);
            assert!(reported.work.is_empty(), "{reported:?}");
            assert_eq!(reported.operations(), [""; 0], "{reported:?}");
            assert_eq!(
                (succeeded.what.as_str(), succeeded.outcome.as_str()),
                ("connect", "succeeded")
            );
            assert_eq!(
                (failed.what.as_str(), failed.outcome.as_str()),
                ("connect", "failed")
            );
            assert!(failed.error.is_some());
        }
    };
}

connection_case!(
    /// Checks what `connect` reports about a connection of `dialect` to `url`,
    /// which must work, and about one that is refused.
    run_observed_connection,
    AsyncFn(String) -> Result<C, E>,
    captured_async,
    [async],
    [.await]
);
connection_case!(
    /// [`run_observed_connection`] of a sync driver, which must connect on
    /// this thread.
    run_observed_connection_sync,
    Fn(String) -> Result<C, E>,
    captured_sync,
    [],
    []
);
