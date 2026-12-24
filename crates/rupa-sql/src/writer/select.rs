//! Selects, and the clauses they share with other statements.

use rupa_core::custom::CustomType;
use rupa_core::ir::{Direction, ExprNode, FromClause, JoinKind, Select, SourceId};

use super::{NullsOrdering, Writer, prec};
use crate::RenderError;

impl Writer<'_> {
    /// `SELECT EXISTS (SELECT 1 ..)`.
    pub(super) fn exists(&mut self, s: &Select) -> Result<(), RenderError> {
        self.sql.push_str("SELECT EXISTS (");
        self.exists_select(s)?;
        self.sql.push(')');

        Ok(())
    }

    /// `SELECT 1 ..`: a select whose rows only count. A select grouped
    /// without keys (a `HAVING`, or aggregates only) makes one group of every
    /// row, even over no rows; `SELECT 1` would drop that grouping, and
    /// SQLite takes such a select for an aggregate one only when it selects
    /// an aggregate, refusing its `HAVING` otherwise. That one selects
    /// `COUNT(*)` instead of `1`.
    pub(super) fn exists_select(&mut self, s: &Select) -> Result<(), RenderError> {
        self.enter_select(s)?;
        if s.group_by.is_empty() && s.is_grouped() {
            self.sql.push_str("SELECT COUNT(*)");
        } else {
            self.sql.push_str("SELECT 1");
        }

        self.select_tail(s)
    }

    pub(super) fn select(&mut self, s: &Select) -> Result<(), RenderError> {
        self.select_as(s, None)
    }

    /// A select whose columns are cast to `compared`, when given: the
    /// named type a comparison with them is of.
    pub(super) fn select_as(
        &mut self,
        s: &Select,
        compared: Option<&'static CustomType>,
    ) -> Result<(), RenderError> {
        self.enter_select(s)?;
        self.sql.push_str("SELECT ");
        if s.projection.is_empty() {
            self.sql.push('1');
        }

        for (i, node) in s.projection.iter().enumerate() {
            if i > 0 {
                self.sql.push_str(", ");
            }

            self.typed_operand(node, compared, prec::ANY)?;
        }

        self.select_tail(s)
    }

    /// `FROM ... [WHERE ...] [GROUP BY ...] [HAVING ...] [ORDER BY ...]
    /// [LIMIT ...] [OFFSET ...]`
    ///
    /// A condition may use this source and earlier ones only:
    /// a later alias isn't in scope yet.
    ///
    /// `(x IS NULL) ASC` puts NULLs last; DESC puts them first.
    fn select_tail(&mut self, s: &Select) -> Result<(), RenderError> {
        self.sql.push_str(" FROM ");
        match &s.from {
            FromClause::Table(t) => {
                self.table(*t);
                self.alias(SourceId(0));
            }
            FromClause::Join { base, joins } => {
                self.table(*base);
                self.alias(SourceId(0));
                for (n, join) in joins.iter().enumerate() {
                    self.sql.push_str(match join.kind {
                        JoinKind::Inner => " INNER JOIN ",
                        JoinKind::Left => " LEFT JOIN ",
                    });
                    self.table(join.table);
                    let id = u16::try_from(n + 1).map_err(|_| RenderError::TooManySources)?;
                    self.alias(SourceId(id));
                    self.sql.push_str(" ON ");
                    let all = std::mem::replace(&mut self.source_count, n + 2);
                    let on = self.expr(&join.on, prec::ANY);
                    self.source_count = all;
                    on?;
                }
            }
        }

        self.where_clause(s.filter.as_ref())?;
        for (i, key) in s.group_by.iter().enumerate() {
            self.sql.push_str(if i == 0 { " GROUP BY " } else { ", " });
            self.expr(key, prec::ANY)?;
        }

        if let Some(having) = &s.having {
            self.sql.push_str(" HAVING ");
            if !self.syntax.having_reads_determined_columns() {
                self.determined = s.determined_in_having();
            }

            let written = self.expr(having, prec::ANY);

            self.determined.clear();
            written?;
        }

        for (i, o) in s.order_by.iter().enumerate() {
            self.sql.push_str(if i == 0 { " ORDER BY " } else { ", " });
            let dir = match o.direction {
                Direction::Asc => " ASC",
                Direction::Desc => " DESC",
            };
            match self.syntax.nulls_ordering() {
                NullsOrdering::Default => {
                    self.expr(&o.expr, prec::ANY)?;
                    self.sql.push_str(dir);
                }
                NullsOrdering::Keyword => {
                    self.expr(&o.expr, prec::ANY)?;
                    self.sql.push_str(dir);
                    self.sql.push_str(match o.direction {
                        Direction::Asc => " NULLS LAST",
                        Direction::Desc => " NULLS FIRST",
                    });
                }
                NullsOrdering::Emulate => {
                    self.sql.push('(');
                    self.expr(&o.expr, prec::ABOVE_CMP)?;
                    self.sql.push_str(" IS NULL)");
                    self.sql.push_str(dir);
                    self.sql.push_str(", ");
                    self.expr(&o.expr, prec::ANY)?;
                    self.sql.push_str(dir);
                }
            }
        }

        if let Some(limit) = &s.limit {
            self.sql.push_str(" LIMIT ");
            self.expr(limit, prec::ANY)?;
        } else if let (Some(_), Some(unbounded)) = (&s.offset, self.syntax.unbounded_limit()) {
            self.sql.push_str(" LIMIT ");
            self.sql.push_str(unbounded);
        }

        if let Some(offset) = &s.offset {
            self.sql.push_str(" OFFSET ");
            self.expr(offset, prec::ANY)?;
        }

        Ok(())
    }

    pub(super) fn where_clause(&mut self, filter: Option<&ExprNode>) -> Result<(), RenderError> {
        if let Some(f) = filter {
            self.sql.push_str(" WHERE ");
            self.expr(f, prec::ANY)?;
        }

        Ok(())
    }
}
