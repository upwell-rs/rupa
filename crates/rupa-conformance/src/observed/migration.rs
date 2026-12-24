//! A migration run reports no statement, not even the typed one of its Rust
//! migration.

use rupa::migrate::{Catalog, Metadata, MigrationInfo, Policy, VersionScheme};
use rupa::{Dialect, DialectId, Execute as _, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{NOTHING, captured_async, captured_sync};
use crate::migrations::fixture::planned_with;

/// A Rust migration of one typed statement.
struct Typed(&'static Metadata);

impl MigrationInfo for Typed {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

macro_rules! migration_case {
    ($(#[$doc:meta])* $name:ident, $mode:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The Rust migration of one mode.
        mod $mode {
            use super::*;
            use rupa::migrate::$mode::{Context, Migration, Session};

            impl<S: Session> Migration<S> for Typed {
                type Error = rupa::migrate::Error<S::Error>;

                $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                    raw()
                        .sql(NOTHING)
                        .rows::<Vec<i64>>()
                        .execute(context)
                        $($await)*?;

                    Ok(())
                }
            }
        }

        $(#[$doc])*
        pub $($async)* fn $name<S>(session: &mut S)
        where
            S: rupa::migrate::$mode::Session,
        {
            let capture = Capture::new(Level::TRACE);
            let policy = match session.dialect().id() {
                DialectId::MySql => Policy::NonTransactional,
                _ => Policy::TransactionalRequired,
            };
            let entries = [Typed(planned_with("1", policy))];
            let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries)
                .expect("valid catalog");
            let report = $captured!(capture, {
                session.apply(&catalog)$($await)*.expect("applies")
            });
            let reported = Reported::of(&capture);

            assert_eq!(report.applied.len(), 1);
            assert_eq!(reported.operations(), [""; 0], "{reported:?}");
        }
    };
}

migration_case!(
    /// Applies a catalog holding a Rust migration to `session`'s empty
    /// database and checks that no statement of the run is observed.
    run_observed_migration,
    asynchronous,
    captured_async,
    [async],
    [.await]
);
migration_case!(
    /// [`run_observed_migration`] on a sync session.
    run_observed_migration_sync,
    sync,
    captured_sync,
    [],
    []
);
