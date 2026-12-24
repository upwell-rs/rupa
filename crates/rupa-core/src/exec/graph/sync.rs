//! Running a [`Write`] on a sync executor.

use super::Write;
use crate::dialect::Dialect;
use crate::exec::{Buffered, Execute, Immediate, sealed};
use crate::sync::{Executor, Transactional};

impl<E: Transactional + ?Sized, R, W> sealed::Sealed<E, Buffered<Immediate>> for Write<R, W> {}

/// A write on a sync executor: in one transaction, unless it is a single
/// statement. A model that can't be written sends nothing.
impl<E: Transactional + ?Sized, R, W> Execute<E, Buffered<Immediate>> for Write<R, W> {
    #[allow(refining_impl_trait)]
    fn execute(self, engine: &E) -> Result<R, E::Error> {
        let write = self.finished();
        let dialect = engine.dialect().id();

        write.graph.ensure_runnable(dialect)?;

        match write.graph.is_one_statement(dialect) {
            true => run(write, engine),
            false => engine.transaction(|tx| run(write, tx)),
        }
    }
}

/// Runs every statement of `write` on `engine`, and reads its result.
fn run<E: Executor + ?Sized, R>(mut write: Write<R>, engine: &E) -> Result<R, E::Error> {
    let dialect = engine.dialect().id();

    while let Some((statement, expect)) = write.graph.next(dialect)? {
        let outcome = engine.execute(statement, expect)?;

        write.graph.feed(outcome)?;
    }

    Ok(write.finish()?)
}
