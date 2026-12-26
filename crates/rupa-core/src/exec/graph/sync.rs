//! Running a [`Write`] on a sync executor.

use super::{Script, Write};
use crate::dialect::Dialect;
use crate::exec::{Buffered, Execute, Immediate, sealed};
use crate::sync::{Executor, Transactional};

impl<E: Transactional + ?Sized, R, W> sealed::Sealed<E, Buffered<Immediate>> for Write<R, W> {}

/// A write on a sync executor: in one transaction, unless it is a single
/// statement. A model that can't be written sends nothing.
impl<E: Transactional + ?Sized, R, W> Execute<E, Buffered<Immediate>> for Write<R, W> {
    #[allow(refining_impl_trait)]
    fn execute(self, engine: &E) -> Result<R, E::Error> {
        let mut program = self.finished();

        run_atomically(&mut program, engine)?;

        Ok(program.into_result())
    }
}

/// Runs `script` on `engine`, in a transaction where it takes more than one
/// statement.
pub(crate) fn run_atomically<E, S>(script: &mut S, engine: &E) -> Result<(), E::Error>
where
    E: Transactional + ?Sized,
    S: Script + ?Sized,
{
    let dialect = engine.dialect().id();

    script.ensure_runnable(dialect)?;

    match script.is_one_statement(dialect) {
        true => run(script, engine),
        false => engine.transaction(|tx| run(script, tx)),
    }
}

/// Runs every statement of `script` on `engine`.
fn run<E, S>(script: &mut S, engine: &E) -> Result<(), E::Error>
where
    E: Executor + ?Sized,
    S: Script + ?Sized,
{
    let dialect = engine.dialect().id();

    while let Some((statement, expect)) = script.next(dialect)? {
        let outcome = engine.execute(statement, expect)?;

        script.feed(outcome)?;
    }

    Ok(())
}
