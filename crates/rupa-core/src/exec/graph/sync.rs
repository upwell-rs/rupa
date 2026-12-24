//! Running a [`Write`] on a sync executor.

use super::Write;
use crate::dialect::Dialect;
use crate::exec::{Buffered, Execute, Immediate, sealed};
use crate::sync::{Executor, Transactional};

impl<E: Transactional + ?Sized, R> sealed::Sealed<E, Buffered<Immediate>> for Write<R> {}

/// A write on a sync executor: in one transaction, unless it is a single
/// statement. A model that can't be written sends nothing.
impl<E: Transactional + ?Sized, R> Execute<E, Buffered<Immediate>> for Write<R> {
    #[allow(refining_impl_trait)]
    fn execute(self, engine: &E) -> Result<R, E::Error> {
        let dialect = engine.dialect().id();

        self.graph.ensure_runnable(dialect)?;

        match self.graph.is_one_statement(dialect) {
            true => run(self, engine),
            false => engine.transaction(|tx| run(self, tx)),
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
