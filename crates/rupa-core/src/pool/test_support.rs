//! What the tests of pools share: a manager that opens fake connections and a
//! `deadpool` pool of one of them.

use std::marker::PhantomData;
use std::time::Duration;

use deadpool::Runtime;
use deadpool::managed::{Manager, Metrics, Pool, RecycleError, RecycleResult};

use crate::asynchronous::TxConnection;

/// Opens fake connections of type `C`; recycling cleans them, as drivers do.
pub(crate) struct Fakes<C>(PhantomData<fn() -> C>);

impl<C> Fakes<C> {
    pub(crate) fn new() -> Self {
        Self(PhantomData)
    }
}

impl<C: TxConnection + Default> Manager for Fakes<C> {
    type Type = C;
    type Error = C::Error;

    async fn create(&self) -> Result<C, C::Error> {
        Ok(C::default())
    }

    async fn recycle(&self, conn: &mut C, _metrics: &Metrics) -> RecycleResult<C::Error> {
        conn.clean().await.map_err(RecycleError::Backend)
    }
}

/// A pool of one connection. Without a `timeout` it waits for ever.
pub(crate) fn pool_of_one<C>(timeout: Option<Duration>) -> Pool<Fakes<C>>
where
    C: TxConnection + Default,
{
    Pool::builder(Fakes::new())
        .max_size(1)
        .wait_timeout(timeout)
        .runtime(Runtime::Tokio1)
        .build()
        .expect("a pool")
}
