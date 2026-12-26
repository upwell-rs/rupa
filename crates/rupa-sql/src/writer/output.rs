//! The [`Writer`]'s entry points: one statement in, its SQL out.

use rupa_core::Value;
use rupa_core::ir::{Binding, Statement};

use super::Writer;
use crate::{Keep, RenderError, Rendered};

/// What rendering a statement yields.
struct Output {
    rendered: Rendered,
    /// [`Writer::sources`], when recorded.
    sources: Vec<*const Value>,
    /// [`Writer::bindings`], when preparing.
    bindings: Vec<Binding>,
    /// [`Writer::keep`].
    keep: Keep,
}

impl Writer<'_> {
    pub(crate) fn statement(self, stmt: &Statement) -> Result<Rendered, RenderError> {
        self.render(stmt).map(|output| output.rendered)
    }

    /// Renders `stmt`, also returning whether to keep the statement prepared
    /// from it: [`Keep::Once`] when its SQL holds text made at run time
    /// ([`RawPart::Ident`](rupa_core::ir::RawPart::Ident),
    /// [`RawPart::Unchecked`](rupa_core::ir::RawPart::Unchecked)), in a
    /// subquery or the result of a lowering too.
    pub(crate) fn statement_with_keep(
        self,
        stmt: &Statement,
    ) -> Result<(Rendered, Keep), RenderError> {
        self.render(stmt)
            .map(|output| (output.rendered, output.keep))
    }

    /// Renders `stmt`, also returning the address of the IR value behind each
    /// placeholder, in placeholder order (see [`crate::cache`]). A value the
    /// writer creates itself (none outside `ApplySecurity` and `Lock`) has an address
    /// that is not in the IR, which the cache treats as uncacheable.
    pub(crate) fn statement_with_sources(
        mut self,
        stmt: &Statement,
    ) -> Result<(Rendered, Vec<*const Value>), RenderError> {
        self.sources = Some(Vec::new());
        self.render(stmt)
            .map(|output| (output.rendered, output.sources))
    }

    /// Renders `stmt` once for many calls: its slots become placeholders,
    /// and what each placeholder binds is returned in their order.
    /// [`Keep`] is what [`statement_with_keep`](Self::statement_with_keep)
    /// returns.
    pub(crate) fn prepare(
        mut self,
        stmt: &Statement,
    ) -> Result<(String, Vec<Binding>, Keep), RenderError> {
        self.bindings = Some(Vec::new());
        self.render(stmt)
            .map(|output| (output.rendered.sql, output.bindings, output.keep))
    }

    fn render(mut self, stmt: &Statement) -> Result<Output, RenderError> {
        match stmt {
            Statement::Select(s) => self.select(s)?,
            Statement::Exists(s) => self.exists(s)?,
            Statement::Count(s) => {
                self.sql.push_str("SELECT COUNT(*) FROM (");
                self.select(s)?;
                self.sql.push_str(") AS ");
                self.ident("counted");
            }
            Statement::Insert(i) => self.insert(i)?,
            Statement::Update(u) => self.update(u)?,
            Statement::Delete(d) => self.delete(d)?,
            Statement::ApplySecurity(ctx) => self.apply_security(ctx)?,
            Statement::Lock(lock) => self.lock(lock)?,
            Statement::Raw(raw) => self.raw(raw)?,
        }

        Ok(Output {
            rendered: Rendered {
                sql: self.sql,
                params: self.params,
            },
            sources: self.sources.unwrap_or_default(),
            bindings: self.bindings.unwrap_or_default(),
            keep: self.keep,
        })
    }
}
