//! The commands an async catalog runs on a dedicated connection: [`Apply`],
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
    ) -> impl Future<Output = ApplyResult<S, Self::Entry>> + Send
    where
        Self::Entry: Migration<S>;

    /// Applies pending migrations strictly, refusing late artifacts.
    fn apply<S: Session>(
        &self,
        connection: S,
    ) -> impl Future<Output = ApplyResult<S, Self::Entry>> + Send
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
    ) -> impl Future<Output = RevertResult<S, Self::Entry>> + Send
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
    ) -> impl Future<Output = Result<(), Error<S::Error>>> + Send;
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
    ) -> impl Future<Output = Result<AdoptReport, Error<S::Error>>> + Send;
}

/// Reads a target on a dedicated native connection, then closes it, without
/// acquiring exclusion, writing or executing a body.
pub trait Inspect {
    /// This catalog against the target.
    fn status<S: Session>(
        &self,
        connection: S,
    ) -> impl Future<Output = Result<Status<'_>, Error<S::Error>>> + Send;

    /// What an apply with `options` would run on the target: its status and
    /// the pending steps, rendered for the session's dialect after the checks
    /// apply runs first.
    fn plan_with<S: Session>(
        &self,
        connection: S,
        options: &ApplyOptions,
    ) -> impl Future<Output = Result<ApplyPlan<'_>, Error<S::Error>>> + Send;

    /// What a revert to `target` would undo on the target: its status and
    /// the steps, rendered for the session's dialect after the checks a
    /// revert runs first.
    fn revert_plan<S: Session>(
        &self,
        connection: S,
        target: RevertTarget,
    ) -> impl Future<Output = Result<RevertPlan<'_>, Error<S::Error>>> + Send;

    /// What a strict apply would run on the target.
    fn plan<S: Session>(
        &self,
        connection: S,
    ) -> impl Future<Output = Result<ApplyPlan<'_>, Error<S::Error>>> + Send {
        self.plan_with(connection, &ApplyOptions::DEFAULT)
    }
}

impl<M: MigrationInfo + Sync> Inspect for Catalog<'_, M> {
    async fn status<S: Session>(&self, mut connection: S) -> Result<Status<'_>, Error<S::Error>> {
        let dialect = Dialect::id(connection.dialect());

        self.lowerable(dialect)?;

        Ok(self.classify(inspect(&mut connection).await?, dialect))
    }

    async fn plan_with<S: Session>(
        &self,
        connection: S,
        options: &ApplyOptions,
    ) -> Result<ApplyPlan<'_>, Error<S::Error>> {
        let dialect = Dialect::id(connection.dialect());

        self.check(dialect, S::POLICIES)?;

        let status = self.status(connection).await?;

        Ok(self.plan_for(status, options)?)
    }

    async fn revert_plan<S: Session>(
        &self,
        connection: S,
        target: RevertTarget,
    ) -> Result<RevertPlan<'_>, Error<S::Error>> {
        let dialect = Dialect::id(connection.dialect());

        self.check(dialect, S::POLICIES)?;

        let status = self.status(connection).await?;

        Ok(self.revert_for(status, target)?)
    }
}

impl<M> Recover for Catalog<'_, M> {
    fn recover<S: Session>(
        &self,
        mut connection: S,
        recovery: &Recovery<'_>,
    ) -> impl Future<Output = Result<(), Error<S::Error>>> + Send {
        let (stream, scheme, entries) = (self.stream, self.scheme, &self.entries);
        let lowerable = self.lowerable(Dialect::id(connection.dialect()));

        async move {
            lowerable?;

            recover(&mut connection, stream, scheme, entries, recovery).await
        }
    }
}

impl<M: Sync> Adopt for Catalog<'_, M> {
    async fn adopt<S: Session>(
        &self,
        mut connection: S,
        adoption: &Adoption<'_>,
    ) -> Result<AdoptReport, Error<S::Error>> {
        adopt(&mut connection, self, adoption).await
    }
}

impl<M: MigrationInfo + Send + Sync> Apply for Catalog<'_, M> {
    type Entry = M;

    async fn apply_with<S: Session>(
        &self,
        mut connection: S,
        options: &ApplyOptions,
    ) -> Result<ApplyReport, RunError<S::Error, M::Error>>
    where
        M: Migration<S>,
    {
        apply(&mut connection, self, options).await
    }
}

impl<M: MigrationInfo + Send + Sync> Revert for Catalog<'_, M> {
    type Entry = M;

    async fn revert<S: Session>(
        &self,
        mut connection: S,
        target: RevertTarget,
    ) -> RevertResult<S, M>
    where
        M: Migration<S>,
    {
        revert(&mut connection, self, target).await
    }
}
