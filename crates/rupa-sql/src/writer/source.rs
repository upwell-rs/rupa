//! The row sources in scope, and their alias numbers.

use rupa_core::ir::{FromClause, Select, TableRef};

use super::Writer;
use super::state::{Enclosing, Frame};
use crate::RenderError;

impl Writer<'_> {
    /// Sets up column rendering for a select's sources: a join's columns
    /// are qualified by their aliases, and a join or a select a correlated
    /// subquery reads gets aliases.
    pub(super) fn enter_select(&mut self, s: &Select) -> Result<(), RenderError> {
        let join = matches!(s.from, FromClause::Join { .. });

        self.source_count = s.from.source_count();
        self.qualify = join;
        self.alias = match join || s.is_correlation_target() {
            true => Some(self.take_aliases(self.source_count)?),
            false => None,
        };

        Ok(())
    }

    /// Sets up column rendering for an update's or delete's one source,
    /// aliased when a correlated subquery reads it, and notes the target
    /// for a dialect whose subqueries may not read it.
    pub(super) fn enter_write(
        &mut self,
        table: TableRef,
        aliased: bool,
    ) -> Result<(), RenderError> {
        self.source_count = 1;
        self.qualify = false;
        self.alias = match aliased {
            true => Some(self.take_aliases(1)?),
            false => None,
        };

        if !self.syntax.subqueries_read_write_target() {
            self.write_target = Some(table);
        }

        Ok(())
    }

    /// The first of `count` fresh alias numbers.
    pub(super) fn take_aliases(&mut self, count: usize) -> Result<u16, RenderError> {
        let first = self.next_alias;
        let count = u16::try_from(count).map_err(|_| RenderError::TooManySources)?;

        self.next_alias = first
            .checked_add(count)
            .ok_or(RenderError::TooManySources)?;

        Ok(first)
    }

    /// Puts the enclosing statement's sources aside for a subquery's own:
    /// what [`leave_subquery`](Self::leave_subquery) restores. An upsert's
    /// existing-row qualifier and a `HAVING`'s determined columns belong
    /// to the enclosing statement.
    pub(super) fn enter_subquery(&mut self) -> Frame {
        self.enclosing.push(Enclosing {
            alias: self.alias,
            source_count: self.source_count,
        });

        Frame {
            source_count: self.source_count,
            qualify: self.qualify,
            alias: self.alias,
            existing: self.existing.take(),
            determined: std::mem::take(&mut self.determined),
        }
    }

    pub(super) fn leave_subquery(&mut self, frame: Frame) {
        self.enclosing.pop();
        self.source_count = frame.source_count;
        self.qualify = frame.qualify;
        self.alias = frame.alias;
        self.existing = frame.existing;
        self.determined = frame.determined;
    }
}
