//! [`Guarded`] and [`TxCursor`]: a transaction's connection, and a stream on
//! it, together with the guard their statements run in.

use crate::observe::TransactionGuard;

/// The connection a transaction runs on and the guard that reports the
/// transaction. While something listens, it is the
/// [`DynPortal`](crate::connection::DynPortal) the transaction lends in the
/// connection's place.
pub(crate) struct Guarded<C> {
    pub(crate) conn: C,
    /// Reports the transaction; statements run inside it.
    pub(crate) guard: TransactionGuard,
}

/// A streamed result on a transaction: the connection's cursor, whose rows
/// and statements belong to the transaction.
pub struct TxCursor<'t, C> {
    pub(super) cursor: C,
    pub(super) guard: &'t TransactionGuard,
}
