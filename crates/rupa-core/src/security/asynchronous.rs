//! Row-level security for async transactions.

use std::future::Future;

use super::{SecureTx, SecurityContext, check_native_rls};
use crate::asynchronous::{Executor, Transaction, Transactional};
use crate::connection::DynPortal;
use crate::dialect::{Supports, caps};
use crate::error::TxError;
use crate::exec::{Awaited, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::tx::TxOptions;

impl<T: Executor> Executor for SecureTx<T> {
    type Dialect = T::Dialect;
    type Error = T::Error;

    fn dialect(&self) -> &T::Dialect {
        self.tx.dialect()
    }

    fn execute(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, T::Error>> + Send {
        self.tx.execute(statement, expect)
    }

    fn execute_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, T::Error>> + Send {
        self.tx.execute_bound(bound, expect)
    }

    fn run<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, T::Error>> + Send {
        self.tx.run(query)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.tx.portal()
    }
}

impl<T: Transaction> Transaction for SecureTx<T> {
    fn commit(self) -> impl Future<Output = Result<(), T::Error>> + Send {
        self.tx.commit()
    }

    fn rollback(self) -> impl Future<Output = Result<(), T::Error>> + Send {
        self.tx.rollback()
    }
}

impl<T: Transactional> Transactional for SecureTx<T> {
    type Tx<'s>
        = T::Tx<'s>
    where
        Self: 's;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<T::Tx<'_>, T::Error>> + Send {
        self.tx.begin_with(options)
    }
}

/// Opening async transactions with a [`SecurityContext`]; see
/// `sync::SecureTransactional`.
pub trait SecureTransactional: Transactional {
    /// Opens a transaction with `context` applied; see
    /// `sync::SecureTransactional::begin_with_security`.
    fn begin_with_security(
        &self,
        options: TxOptions,
        context: SecurityContext,
    ) -> impl Future<Output = Result<SecureTx<Self::Tx<'_>>, Self::Error>> + Send
    where
        Self::Dialect: Supports<caps::NativeRls>,
    {
        async move {
            let tx = self.begin_with(options).await?;
            apply_security(tx, context).await
        }
    }

    /// [`begin_with_security`](Self::begin_with_security), checked at run
    /// time instead; see `sync::SecureTransactional::try_begin_with_security`.
    fn try_begin_with_security(
        &self,
        options: TxOptions,
        context: SecurityContext,
    ) -> impl Future<Output = Result<SecureTx<Self::Tx<'_>>, Self::Error>> + Send
    where
        Self::Error: From<TxError>,
    {
        async move {
            check_native_rls(self.dialect())?;
            let tx = self.begin_with(options).await?;
            apply_security(tx, context).await
        }
    }
}

impl<E: Transactional + ?Sized> SecureTransactional for E {}

/// Applies `context` inside the freshly opened `tx`. On failure `tx` is
/// dropped, which rolls it back.
pub async fn apply_security<T: Executor>(
    tx: T,
    context: SecurityContext,
) -> Result<SecureTx<T>, T::Error> {
    if !context.is_empty() {
        tx.execute(&Statement::ApplySecurity(context.clone()), Expect::Affected)
            .await?;
    }

    Ok(SecureTx::from_parts(tx, context))
}
