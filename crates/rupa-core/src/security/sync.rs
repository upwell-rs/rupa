//! Row-level security for sync transactions.

use super::{SecureTx, SecurityContext, check_native_rls};
use crate::connection::DynPortal;
use crate::dialect::{Supports, caps};
use crate::error::TxError;
use crate::exec::{Immediate, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::sync::{Executor, Transaction, Transactional};
use crate::tx::TxOptions;

impl<T: Executor> Executor for SecureTx<T> {
    type Dialect = T::Dialect;
    type Error = T::Error;

    fn dialect(&self) -> &T::Dialect {
        self.tx.dialect()
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, T::Error> {
        self.tx.execute(statement, expect)
    }

    fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, T::Error> {
        self.tx.execute_bound(bound, expect)
    }

    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, Self::Error> {
        self.tx.run(query)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        self.tx.portal()
    }
}

impl<T: Transaction> Transaction for SecureTx<T> {
    fn commit(self) -> Result<(), T::Error> {
        self.tx.commit()
    }

    fn rollback(self) -> Result<(), T::Error> {
        self.tx.rollback()
    }
}

impl<T: Transactional> Transactional for SecureTx<T> {
    type Tx<'s>
        = T::Tx<'s>
    where
        Self: 's;

    fn begin_with(&self, options: TxOptions) -> Result<T::Tx<'_>, T::Error> {
        self.tx.begin_with(options)
    }
}

/// Opening transactions with a [`SecurityContext`]. Available on every
/// transactional executor, but only callable where the dialect has native
/// row-level security: elsewhere it does not compile.
pub trait SecureTransactional: Transactional {
    /// Opens a transaction with `context` applied: one step, so the
    /// transaction and its context cannot drift apart. Only compiles for
    /// dialects with native row-level security; see
    /// [`try_begin_with_security`](Self::try_begin_with_security) for erased
    /// executors.
    fn begin_with_security(
        &self,
        options: TxOptions,
        context: SecurityContext,
    ) -> Result<SecureTx<Self::Tx<'_>>, Self::Error>
    where
        Self::Dialect: Supports<caps::NativeRls>,
    {
        apply(self.begin_with(options)?, context)
    }

    /// [`begin_with_security`](Self::begin_with_security), checked at run
    /// time instead: for executors whose dialect is only known at run time
    /// (`BoxExecutor`). Fails with
    /// [`TxError::Unsupported`] unless the dialect has native row-level
    /// security.
    fn try_begin_with_security(
        &self,
        options: TxOptions,
        context: SecurityContext,
    ) -> Result<SecureTx<Self::Tx<'_>>, Self::Error>
    where
        Self::Error: From<TxError>,
    {
        check_native_rls(self.dialect())?;

        apply(self.begin_with(options)?, context)
    }
}

impl<E: Transactional + ?Sized> SecureTransactional for E {}

/// Applies `context` inside the freshly opened `tx`. On failure `tx` is
/// dropped, which rolls it back.
fn apply<T: Executor>(tx: T, context: SecurityContext) -> Result<SecureTx<T>, T::Error> {
    if !context.is_empty() {
        tx.execute(&Statement::ApplySecurity(context.clone()), Expect::Affected)?;
    }

    Ok(SecureTx::from_parts(tx, context))
}
