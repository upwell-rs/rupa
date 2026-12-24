//! The empty schema a catalog is folded from, with its SQL read ahead.

use super::Scripts;
use crate::fold::{Context, Mode, PlanSource};
use crate::{Catalog, Engine, Plan};

impl<M> Catalog<'_, M> {
    /// The empty schema each way starts from. It has the catalog's SQL read
    /// ahead, since a plan is folded many times.
    pub(in crate::fold) fn empty(&self, engine: Engine) -> Context<PlanSource> {
        let operations = self
            .incrementals()
            .chain(self.snapshots())
            .flat_map(|entry| [entry.plan.as_ref(), entry.down()])
            .flatten()
            .flat_map(Plan::operations);
        let scripts = operations.filter_map(|operation| operation.sql_on(engine));

        Context::new(engine, Mode::Check).reading(&Scripts::read(engine, scripts))
    }
}
