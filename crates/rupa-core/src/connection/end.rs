//! Open transactions, and how they end in each mode.

use std::future::Future;
#[cfg(feature = "sync")]
use std::future::ready;

#[cfg(feature = "async")]
use crate::asynchronous;
#[cfg(feature = "async")]
use crate::exec::Awaited;
use crate::exec::Engine;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
#[cfg(feature = "sync")]
use crate::sync;

use super::{Connection, Mode};

/// How an open transaction ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxEnd {
    /// Commit the transaction (or release the savepoint).
    Commit,
    /// Roll the transaction (or savepoint) back.
    Rollback,
}

/// An open transaction, in either mode: what [`Connection::begin_tx`] returns.
///
/// Dropping one without ending it rolls it back, as its mode's transaction
/// guard does.
pub trait OpenTransaction: Connection + Sized {
    /// Commits or rolls back the transaction.
    fn end_tx(self, end: TxEnd) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// How open transactions of one mode end. Implemented by `Immediate` for
/// sync transactions and by `Awaited` for async ones; not public API.
#[doc(hidden)]
pub trait Ends<T>: Mode<T> {
    /// [`OpenTransaction::end_tx`] on `tx`.
    fn end_tx(tx: T, end: TxEnd) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

#[cfg(feature = "sync")]
impl<T: sync::Transaction + sync::Transactional> Ends<T> for Immediate {
    fn end_tx(tx: T, end: TxEnd) -> impl Future<Output = Result<(), T::Error>> + Send {
        ready(match end {
            TxEnd::Commit => tx.commit(),
            TxEnd::Rollback => tx.rollback(),
        })
    }
}

#[cfg(feature = "async")]
impl<T: asynchronous::Transaction + asynchronous::Transactional> Ends<T> for Awaited {
    async fn end_tx(tx: T, end: TxEnd) -> Result<(), <T as asynchronous::Executor>::Error> {
        match end {
            TxEnd::Commit => tx.commit().await,
            TxEnd::Rollback => tx.rollback().await,
        }
    }
}

impl<T> OpenTransaction for T
where
    T: Engine,
    <T as Engine>::Mode: Ends<T>,
{
    fn end_tx(self, end: TxEnd) -> impl Future<Output = Result<(), Self::Error>> + Send {
        <<T as Engine>::Mode as Ends<T>>::end_tx(self, end)
    }
}
