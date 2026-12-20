//! Statements that change rows or settings.

use rupa_core::ir::{ConflictReport, Delete, Insert, SourceId, Update};
use rupa_core::{Capability, SecurityContext, Value};

use super::{Writer, prec};
use crate::RenderError;

impl Writer<'_> {
    /// `SELECT set_config($1, $2, true), ..`: transaction-local settings, and
    /// the role through the `role` setting (`SET LOCAL ROLE`, but bindable).
    /// Every name and value is a bound parameter. Only Postgres has native
    /// row-level security (`NativeRls`); everything else is refused.
    pub(super) fn apply_security(&mut self, ctx: &SecurityContext) -> Result<(), RenderError> {
        if !self.dialect.supports(Capability::NativeRls) {
            return Err(RenderError::UnsupportedCapability(Capability::NativeRls));
        }

        if let Some(bad) = ctx.invalid_key() {
            return Err(RenderError::InvalidSecurityKey(bad.to_owned()));
        }

        let mut pairs: Vec<(String, String)> =
            ctx.settings().map(|(k, v)| (k, v.to_owned())).collect();
        if let Some(role) = ctx.get_role() {
            pairs.push(("role".into(), role.to_owned()));
        }

        self.sql.push_str("SELECT ");
        for (i, (name, value)) in pairs.into_iter().enumerate() {
            if i > 0 {
                self.sql.push_str(", ");
            }

            self.sql.push_str("set_config(");
            self.param(&Value::Text(name));
            self.sql.push_str(", ");
            self.param(&Value::Text(value));
            self.sql.push_str(", true)");
        }

        Ok(())
    }

    pub(super) fn insert(&mut self, i: &Insert) -> Result<(), RenderError> {
        if i.rows.is_empty() {
            return Err(RenderError::EmptyInsert);
        }

        self.check_upsert(i)?;
        self.sql.push_str("INSERT INTO ");
        self.table(i.table);
        if i.on_conflict.is_some() {
            self.upsert_target_alias();
        }
        self.sql.push_str(" (");
        for (n, c) in i.columns.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(", ");
            }

            self.ident(c);
        }

        self.sql.push_str(") VALUES ");
        for (n, row) in i.rows.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(", ");
            }

            self.list(row)?;
        }

        if let Some(conflict) = &i.on_conflict {
            self.upsert(i, conflict)?;

            if conflict.report == ConflictReport::Outcome {
                self.upsert_report();
            }
        }

        if let Some(cols) = &i.returning {
            if !self.dialect.supports(Capability::Returning) {
                return Err(RenderError::UnsupportedCapability(Capability::Returning));
            }

            self.sql.push_str(" RETURNING ");
            for (n, c) in cols.iter().enumerate() {
                if n > 0 {
                    self.sql.push_str(", ");
                }

                self.column(*c)?;
            }
        }

        Ok(())
    }

    pub(super) fn update(&mut self, u: &Update) -> Result<(), RenderError> {
        if u.set.is_empty() {
            return Err(RenderError::EmptyUpdate);
        }

        self.enter_write(u.table, u.is_correlation_target())?;
        self.sql.push_str("UPDATE ");
        self.table(u.table);
        self.alias(SourceId(0));
        self.sql.push_str(" SET ");
        for (n, (col, value)) in u.set.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(", ");
            }

            self.ident(col);
            self.sql.push_str(" = ");
            self.expr(value, prec::ANY)?;
        }

        self.where_clause(u.filter.as_ref())
    }

    pub(super) fn delete(&mut self, d: &Delete) -> Result<(), RenderError> {
        self.enter_write(d.table, d.is_correlation_target())?;
        self.sql.push_str("DELETE FROM ");
        self.table(d.table);
        self.alias(SourceId(0));
        self.where_clause(d.filter.as_ref())
    }
}
