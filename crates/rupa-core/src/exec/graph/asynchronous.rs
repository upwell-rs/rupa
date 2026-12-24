//! Running a [`Write`] on an async executor.

use std::future::Future;

use super::Write;
use crate::asynchronous::{Executor, Transaction, Transactional};
use crate::dialect::Dialect;
use crate::exec::{Awaited, Buffered, Execute, sealed};

impl<E: Transactional + ?Sized, R: Send, W> sealed::Sealed<E, Buffered<Awaited>> for Write<R, W> {}

/// A write on an async executor: in one transaction, unless it is a single
/// statement. A model that can't be written sends nothing.
///
/// Dropping the future drops the open transaction, which rolls back before
/// the connection's next statement. Dropped while the transaction begins or
/// ends, it poisons the connection (see the [module docs](crate::tx)).
impl<E: Transactional + ?Sized, R: Send, W> Execute<E, Buffered<Awaited>> for Write<R, W> {
    #[allow(refining_impl_trait)]
    fn execute(self, engine: &E) -> impl Future<Output = Result<R, E::Error>> + Send {
        run_atomically(self.finished(), engine)
    }
}

/// Runs `write` on `engine`, in a transaction where it takes more than one
/// statement. The guard API, because the future of
/// [`Transactional::transaction`] is not known to be `Send` here.
///
/// The write's own error wins over that of its rollback: a rollback that
/// failed is left to the connection, as a dropped transaction's is.
async fn run_atomically<E: Transactional + ?Sized, R: Send>(
    write: Write<R>,
    engine: &E,
) -> Result<R, E::Error> {
    let dialect = engine.dialect().id();

    write.graph.ensure_runnable(dialect)?;

    if write.graph.is_one_statement(dialect) {
        return run(write, engine).await;
    }

    let tx = engine.begin().await?;

    match run(write, &tx).await {
        Ok(result) => {
            tx.commit().await?;

            Ok(result)
        }
        Err(error) => {
            let _ = tx.rollback().await;

            Err(error)
        }
    }
}

/// Runs every statement of `write` on `engine`, and reads its result.
async fn run<E: Executor + ?Sized, R>(mut write: Write<R>, engine: &E) -> Result<R, E::Error> {
    let dialect = engine.dialect().id();

    while let Some((statement, expect)) = write.graph.next(dialect)? {
        let outcome = engine.execute(statement, expect).await?;

        write.graph.feed(outcome)?;
    }

    Ok(write.finish()?)
}
