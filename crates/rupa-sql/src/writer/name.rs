//! Names: tables, aliases and columns, quoted for the dialect.

use rupa_core::SourceError;
use rupa_core::ir::{ColumnRef, SourceId, TableRef};

use super::Writer;
use super::state::Enclosing;
use crate::RenderError;

impl Writer<'_> {
    pub(super) fn table(&mut self, t: TableRef) {
        if let Some(schema) = t.schema {
            self.ident(schema);
            self.sql.push('.');
        }

        self.ident(t.name);
    }

    pub(super) fn ident(&mut self, ident: &str) {
        self.syntax.quote_ident(ident, &mut self.sql);
    }

    /// ` AS "t<n>"` for source `id`, when the statement's sources have
    /// aliases: they come from the sources' positions, never from data.
    pub(super) fn alias(&mut self, id: SourceId) {
        if let Some(first) = self.alias {
            self.sql.push_str(" AS ");
            self.alias_ident(first, id);
        }
    }

    /// `"t<n>"`, the alias of source `id` of a statement whose first source
    /// has alias number `first`.
    pub(super) fn alias_ident(&mut self, first: u16, id: SourceId) {
        let mut out = std::mem::take(&mut self.sql);

        self.write_alias(first, id, &mut out);
        self.sql = out;
    }

    fn write_alias(&self, first: u16, id: SourceId, out: &mut String) {
        let number = u32::from(first) + u32::from(id.0);

        self.syntax.quote_ident(&format!("t{number}"), out);
    }

    pub(super) fn column(&mut self, c: ColumnRef) -> Result<(), RenderError> {
        let mut out = std::mem::take(&mut self.sql);
        let r = self.write_column(c, &mut out);
        self.sql = out;
        r
    }

    /// Writes `c`, qualified by its source's alias in a join, or by the
    /// alias of an enclosing statement's source for a column of that
    /// statement.
    pub(super) fn write_column(&self, c: ColumnRef, out: &mut String) -> Result<(), RenderError> {
        self.check_column(c)?;

        if c.depth > 0 {
            return self.write_outer_column(c, out);
        }

        if usize::from(c.source.0) >= self.source_count {
            return Err(RenderError::UnknownSource(c.source));
        }

        let determined = self.determined.contains(&c);

        if determined {
            out.push_str("MIN(");
        }

        if let Some(table) = self.existing {
            self.syntax.quote_ident(table, out);
            out.push('.');
        } else if let (true, Some(first)) = (self.qualify, self.alias) {
            self.write_alias(first, c.source, out);
            out.push('.');
        }

        self.syntax.quote_ident(self.current_name(c.name), out);

        if determined {
            out.push(')');
        }

        Ok(())
    }

    /// Writes `c`, a column of the statement `c.depth` out, qualified by
    /// the alias of that statement's source.
    fn write_outer_column(&self, c: ColumnRef, out: &mut String) -> Result<(), RenderError> {
        let enclosing = self
            .enclosing
            .len()
            .checked_sub(usize::from(c.depth))
            .map(|at| self.enclosing[at]);
        let Some(Enclosing {
            alias: Some(first),
            source_count,
        }) = enclosing
        else {
            return Err(SourceError::NoEnclosingStatement {
                column: c.name,
                depth: c.depth,
            }
            .into());
        };

        if usize::from(c.source.0) >= source_count {
            return Err(RenderError::UnknownSource(c.source));
        }

        self.write_alias(first, c.source, out);
        out.push('.');
        self.syntax.quote_ident(c.name, out);

        Ok(())
    }
}
