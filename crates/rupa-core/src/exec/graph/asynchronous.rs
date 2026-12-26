//! Running a [`Write`] on an async executor.

use std::future::Future;

use super::{Script, Write};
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
        let mut program = self.finished();

        async move {
            run_atomically(&mut program, engine).await?;

            Ok(program.into_result())
        }
    }
}

/// Runs `script` on `engine`, in a transaction where it takes more than one
/// statement. The guard API, because the future of
/// [`Transactional::transaction`] is not known to be `Send` here.
///
/// The write's own error wins over that of its rollback: a rollback that
/// failed is left to the connection, as a dropped transaction's is.
pub(crate) async fn run_atomically<E, S>(script: &mut S, engine: &E) -> Result<(), E::Error>
where
    E: Transactional + ?Sized,
    S: Script + Send + ?Sized,
{
    let dialect = engine.dialect().id();

    script.ensure_runnable(dialect)?;

    if script.is_one_statement(dialect) {
        return run(script, engine).await;
    }

    let tx = engine.begin().await?;

    match run(script, &tx).await {
        Ok(()) => tx.commit().await,
        Err(error) => {
            let _ = tx.rollback().await;

            Err(error)
        }
    }
}

/// Runs every statement of `script` on `engine`.
async fn run<E, S>(script: &mut S, engine: &E) -> Result<(), E::Error>
where
    E: Executor + ?Sized,
    S: Script + Send + ?Sized,
{
    let dialect = engine.dialect().id();

    while let Some((statement, expect)) = script.next(dialect)? {
        let outcome = engine.execute(statement, expect).await?;

        script.feed(outcome)?;
    }

    Ok(())
}
