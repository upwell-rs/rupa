//! Open transactions, and how they end in each mode.

use std::future::Future;

use crate::exec::Engine;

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

impl<T> OpenTransaction for T
where
    T: Engine,
    <T as Engine>::Mode: Ends<T>,
{
    fn end_tx(self, end: TxEnd) -> impl Future<Output = Result<(), Self::Error>> + Send {
        <<T as Engine>::Mode as Ends<T>>::end_tx(self, end)
    }
}
