//! The commands of one mode, each reported as a run, and its attempts, each
//! reported as a migration.

/// Emits the observed form of every command `mode!` runs, and of an attempt.
/// Expands inside the mode module, beside `mode!`.
macro_rules! entries {
    ([$($async:tt)*] [$($await:tt)*] [$($bound:tt)*]) => {
        /// Runs and reports [`run_apply`].
        pub(crate) $($async)* fn apply<S: Session, M: Migration<S> $($bound)*>(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            options: &crate::ApplyOptions,
        ) -> Result<crate::ApplyReport, crate::RunError<S::Error, M::Error>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let command = rupa_core::observe::MigrationCommand::Apply;
            let work = $crate::runner::run(dialect, Some(catalog.stream), command);

            $crate::runner::observed!([$($await)*] work, run_apply(session, catalog, options))
        }

        /// Runs and reports [`run_revert`].
        pub(crate) $($async)* fn revert<S: Session, M: Migration<S> $($bound)*>(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            target: crate::RevertTarget,
        ) -> Result<crate::RevertReport, crate::RunError<S::Error, M::Error, crate::RevertReport>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let command = rupa_core::observe::MigrationCommand::Revert;
            let work = $crate::runner::run(dialect, Some(catalog.stream), command);

            $crate::runner::observed!([$($await)*] work, run_revert(session, catalog, target))
        }

        /// Runs and reports [`run_recover`].
        pub(crate) $($async)* fn recover<S: Session>(
            session: &mut S,
            stream: &str,
            scheme: crate::VersionScheme,
            entries: &[crate::CatalogEntry],
            recovery: &crate::Recovery<'_>,
        ) -> Result<(), crate::Error<S::Error>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let command = rupa_core::observe::MigrationCommand::Recover;
            let work = $crate::runner::run(dialect, Some(stream), command);

            $crate::runner::observed!(
                [$($await)*] work,
                run_recover(session, stream, scheme, entries, recovery)
            )
        }

        /// Runs and reports [`run_adopt`].
        pub(crate) $($async)* fn adopt<S: Session, M>(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            adoption: &crate::Adoption<'_>,
        ) -> Result<crate::AdoptReport, crate::Error<S::Error>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let command = rupa_core::observe::MigrationCommand::Adopt;
            let work = $crate::runner::run(dialect, Some(catalog.stream), command);

            $crate::runner::observed!([$($await)*] work, run_adopt(session, catalog, adoption))
        }

        /// Runs and reports [`run_inspect`].
        pub(crate) $($async)* fn inspect<S: Session>(
            session: &mut S,
        ) -> Result<crate::Inspection, crate::Error<S::Error>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let command = rupa_core::observe::MigrationCommand::Inspect;
            let work = $crate::runner::run(dialect, None, command);

            $crate::runner::observed!([$($await)*] work, run_inspect(session))
        }

        /// Runs and reports [`run_attempt`].
        $($async)* fn attempt<
            S: Session,
            M: Migration<S> $($bound)*,
            R: Default + std::fmt::Debug + Send,
        >(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            entry: &crate::CatalogEntry,
            direction: crate::Direction,
            route: &mut crate::route::Route,
            unfinished: &mut Option<crate::Unfinished>,
        ) -> Result<Vec<crate::Warning>, crate::RunError<S::Error, M::Error, R>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let work = $crate::runner::migration(dialect, catalog.stream, entry, direction);

            $crate::runner::observed!(
                [$($await)*] work,
                run_attempt(session, catalog, entry, direction, route, unfinished)
            )
        }
    };
}

pub(crate) use entries;
