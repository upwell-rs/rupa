//! The commands a sync catalog runs on a dedicated connection: [`Apply`],
//! [`Revert`], [`Recover`], [`Adopt`] and [`Inspect`].

use rupa_core::dialect::Dialect;

use super::{
    ApplyResult, Migration, RevertResult, Session, adopt, apply, inspect, recover, revert,
};
use crate::{
    AdoptReport, Adoption, ApplyOptions, ApplyPlan, ApplyReport, Catalog, Error, MigrationInfo,
    Recovery, RevertPlan, RevertTarget, RunError, Status,
};

/// Applies a catalog on a dedicated native connection, then closes it.
pub trait Apply {
    /// The catalog's entry type.
    type Entry;

    /// Applies pending migrations under `options`; no runner/session
    /// wrapper is required, the driver owns exclusion and cleanup.
    fn apply_with<S: Session>(
        &self,
        connection: S,
        options: &ApplyOptions,
    ) -> ApplyResult<S, Self::Entry>
    where
        Self::Entry: Migration<S>;

    /// Applies pending migrations strictly, refusing late artifacts.
    fn apply<S: Session>(&self, connection: S) -> ApplyResult<S, Self::Entry>
    where
        Self::Entry: Migration<S>,
    {
        self.apply_with(connection, &ApplyOptions::DEFAULT)
    }
}

/// Undoes installations on a dedicated native connection, then closes it.
pub trait Revert {
    /// The catalog's entry type.
    type Entry;

    /// Undoes the newest installations `target` selects, newest first, each
    /// committed on its own. Every selected installation must be reversible
    /// and history must match the catalog, or nothing runs.
    fn revert<S: Session>(
        &self,
        connection: S,
        target: RevertTarget,
    ) -> RevertResult<S, Self::Entry>
    where
        Self::Entry: Migration<S>;
}

/// Records an operator's recovery assertion on a dedicated native
/// connection, then closes it.
pub trait Recover {
    /// Records `recovery` under exclusion, checked against this catalog.
    fn recover<S: Session>(
        &self,
        connection: S,
        recovery: &Recovery<'_>,
    ) -> Result<(), Error<S::Error>>;
}

/// Records an operator's adoption on a dedicated native connection, then
/// closes it.
pub trait Adopt {
    /// Records `adoption` of this catalog's incrementals at or below its
    /// boundary under exclusion, without running any body.
    fn adopt<S: Session>(
        &self,
        connection: S,
        adoption: &Adoption<'_>,
    ) -> Result<AdoptReport, Error<S::Error>>;
}

/// Reads a target on a dedicated native connection, then closes it, without
/// acquiring exclusion, writing or executing a body.
pub trait Inspect {
    /// This catalog against the target.
    fn status<S: Session>(&self, connection: S) -> Result<Status<'_>, Error<S::Error>>;

    /// What an apply with `options` would run on the target: its status and
    /// the pending steps, rendered for the session's dialect after the checks
    /// apply runs first.
    fn plan_with<S: Session>(
        &self,
        connection: S,
        options: &ApplyOptions,
    ) -> Result<ApplyPlan<'_>, Error<S::Error>>;

    /// What a revert to `target` would undo on the target: its status and
    /// the steps, rendered for the session's dialect after the checks a
    /// revert runs first.
    fn revert_plan<S: Session>(
        &self,
        connection: S,
        target: RevertTarget,
    ) -> Result<RevertPlan<'_>, Error<S::Error>>;

    /// What a strict apply would run on the target.
    fn plan<S: Session>(&self, connection: S) -> Result<ApplyPlan<'_>, Error<S::Error>> {
        self.plan_with(connection, &ApplyOptions::DEFAULT)
    }
}

impl<M: MigrationInfo> Inspect for Catalog<'_, M> {
    fn status<S: Session>(&self, mut connection: S) -> Result<Status<'_>, Error<S::Error>> {
        let dialect = Dialect::id(connection.dialect());

        self.lowerable(dialect)?;

        Ok(self.classify(inspect(&mut connection)?, dialect))
    }

    fn plan_with<S: Session>(
        &self,
        connection: S,
        options: &ApplyOptions,
    ) -> Result<ApplyPlan<'_>, Error<S::Error>> {
        let dialect = Dialect::id(connection.dialect());

        self.check(dialect, S::POLICIES)?;

        let status = self.status(connection)?;

        Ok(self.plan_for(status, options)?)
    }

    fn revert_plan<S: Session>(
        &self,
        connection: S,
        target: RevertTarget,
    ) -> Result<RevertPlan<'_>, Error<S::Error>> {
        let dialect = Dialect::id(connection.dialect());

        self.check(dialect, S::POLICIES)?;

        let status = self.status(connection)?;

        Ok(self.revert_for(status, target)?)
    }
}

impl<M> Recover for Catalog<'_, M> {
    fn recover<S: Session>(
        &self,
        mut connection: S,
        recovery: &Recovery<'_>,
    ) -> Result<(), Error<S::Error>> {
        self.lowerable(Dialect::id(connection.dialect()))?;

        recover(
            &mut connection,
            self.stream,
            self.scheme,
            &self.entries,
            recovery,
        )
    }
}

impl<M> Adopt for Catalog<'_, M> {
    fn adopt<S: Session>(
        &self,
        mut connection: S,
        adoption: &Adoption<'_>,
    ) -> Result<AdoptReport, Error<S::Error>> {
        adopt(&mut connection, self, adoption)
    }
}

impl<M: MigrationInfo> Apply for Catalog<'_, M> {
    type Entry = M;

    fn apply_with<S: Session>(
        &self,
        mut connection: S,
        options: &ApplyOptions,
    ) -> Result<ApplyReport, RunError<S::Error, M::Error>>
    where
        M: Migration<S>,
    {
        apply(&mut connection, self, options)
    }
}

impl<M: MigrationInfo> Revert for Catalog<'_, M> {
    type Entry = M;

    fn revert<S: Session>(&self, mut connection: S, target: RevertTarget) -> RevertResult<S, M>
    where
        M: Migration<S>,
    {
        revert(&mut connection, self, target)
    }
}
