//! The SQL of a migration without the `schema` feature, which reads it: it
//! may change anything.

use std::marker::PhantomData;

use rupa_core::schema::SchemaOp;

use super::names::{Name, Qualified};
use super::refusal::Refusal;
use super::{Context, FoldErrorKind, Mode, PlanSource, SchemaObject};
use crate::{Catalog, DatabaseObject, Engine, Operation};

/// What a fold keeps to read SQL: nothing without the `schema` feature.
#[derive(Debug, Clone)]
pub(super) struct Reader<M>(PhantomData<M>);

impl<M> Reader<M> {
    pub(super) const fn new() -> Self {
        Self(PhantomData)
    }

    /// No objects, since only SQL makes them.
    pub(super) const fn objects(&self) -> Vec<DatabaseObject> {
        Vec::new()
    }

    /// Follows a column in what names it.
    pub(super) const fn renamed_column(&mut self, _table: Name<'_>, _from: &str, _to: &str) {}

    /// Keeps `from` as the former name of what is `to` now.
    pub(super) const fn renamed(
        &mut self,
        _engine: Engine,
        _mode: Mode,
        _from: Name<'_>,
        _to: Name<'_>,
    ) {
    }
}

impl<M> Catalog<'_, M> {
    /// The empty schema each way starts from.
    pub(super) const fn empty(&self, engine: Engine) -> Context<PlanSource> {
        Context::new(engine, Mode::Check)
    }
}

impl<M: Clone> Context<M> {
    pub(super) fn sql(&mut self, _by: &M, _operation: &Operation) -> Result<(), Refusal<M>> {
        Ok(self.unreadable()?)
    }

    pub(super) fn follow_sql(&mut self, _by: &M, _operation: &Operation) {
        self.uncertain();
    }

    pub(crate) fn follow_script(&mut self, _by: &M, _sql: &str) {
        self.followed = true;
        self.uncertain();
    }

    /// Whether the rest of the migration can't be followed.
    pub(crate) const fn is_opaque(&self) -> bool {
        false
    }

    /// Whether SQL made a relation `name` that isn't a table.
    pub(super) const fn is_beside(&self, _name: Name<'_>) -> bool {
        false
    }

    pub(super) const fn forget_aside(&mut self, _name: Name<'_>) {}

    /// Takes a step on something SQL made that isn't a table.
    pub(super) const fn step_aside(
        &mut self,
        _by: &M,
        _op: &SchemaOp,
    ) -> Result<bool, FoldErrorKind<M>> {
        Ok(false)
    }

    /// Whether nothing SQL made keeps `name` from being created.
    pub(super) const fn room(&self, _name: Name<'_>) -> Result<(), FoldErrorKind<M>> {
        Ok(())
    }

    /// Drops the triggers SQL made on a table that goes.
    pub(super) const fn drop_triggers(&mut self, _by: &M, _table: Name<'_>) {}

    /// What SQL made that uses a type.
    pub(super) const fn writes_type(&self, _ty: &Qualified) -> Option<SchemaObject> {
        None
    }

    /// Drops a column with what `CASCADE` takes along.
    pub(super) fn take_column(
        &mut self,
        by: &M,
        table: Name<'_>,
        name: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        self.drop_column(by, table, name)
    }

    pub(super) const fn doubt_hidden(&mut self) {}

    pub(crate) fn end_migration(&mut self) {
        self.remade.clear();
        self.forget_gone();
    }

    /// An empty schema that reads SQL as this one does.
    pub(super) const fn beside(&self, mode: Mode) -> Self {
        Self::new(self.engine, mode)
    }
}
