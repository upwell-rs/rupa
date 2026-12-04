//! Subqueries: `EXISTS (..)`, `x IN (..)` and scalar `(..)`.

use rupa_core::Value;
use rupa_core::ir::{
    BinOp, ExprNode, FromClause, RawPart, RawSql, Select, Statement, Subquery, SubqueryKind,
};

use crate::{RenderError, SubqueryRefusal};

use super::Writer;
use super::expr::prec;

impl Writer<'_> {
    /// `EXISTS (..)`, `NOT EXISTS (..)`, `(..)`, `x IN (..)` or
    /// `x NOT IN (..)`. The nested statement has its own sources: the
    /// enclosing statement's are put aside while it is written, and its
    /// parameters number on from the enclosing ones.
    pub(super) fn subquery(&mut self, subquery: &Subquery) -> Result<(), RenderError> {
        self.check_subquery()?;

        match subquery.kind() {
            SubqueryKind::Exists => self.sql.push_str("EXISTS "),
            SubqueryKind::NotExists => self.sql.push_str("NOT EXISTS "),
            SubqueryKind::Scalar(_) => {}
            SubqueryKind::In(tested) => {
                self.expr(tested, prec::ABOVE_CMP)?;
                self.sql.push_str(" IN ");
            }
            SubqueryKind::NotIn(tested) => {
                self.expr(tested, prec::ABOVE_CMP)?;
                self.sql.push_str(" NOT IN ");
            }
        }

        let frame = self.enter_subquery();

        self.sql.push('(');
        let written = self.nested(subquery);
        self.sql.push(')');
        self.leave_subquery(frame);

        written
    }

    fn nested(&mut self, subquery: &Subquery) -> Result<(), RenderError> {
        let exists = matches!(
            subquery.kind(),
            SubqueryKind::Exists | SubqueryKind::NotExists
        );

        match subquery.query() {
            Statement::Select(s) if exists => self.exists_select(s),
            Statement::Select(s) => {
                let unchecked = !self.syntax.scalar_subquery_checks_rows();
                let scalar = matches!(subquery.kind(), SubqueryKind::Scalar(_));

                if scalar && unchecked && !single_row(subquery.query()) {
                    return Err(RenderError::Subquery {
                        dialect: self.dialect.id(),
                        refusal: SubqueryRefusal::ScalarRows,
                    });
                }

                self.select(s)
            }
            Statement::Raw(raw) => {
                self.raw(raw);

                Ok(())
            }
            other => Err(RenderError::Subquery {
                dialect: self.dialect.id(),
                refusal: SubqueryRefusal::Statement {
                    statement: statement_name(other),
                },
            }),
        }
    }

    /// Static fragments as they are, parameters as placeholders.
    pub(super) fn raw(&mut self, raw: &RawSql) {
        for part in &raw.parts {
            match part {
                RawPart::Sql(s) => self.sql.push_str(s),
                RawPart::Param(v) => self.param(v),
            }
        }
    }
}

/// Whether `query` yields at most one row by its shape, whatever the data:
/// a select grouped into one group (an aggregate or `HAVING` without
/// `GROUP BY` keys), one filtered on every column of its table's primary
/// key by values, or one limited to at most one row.
pub(crate) fn single_row(query: &Statement) -> bool {
    let Statement::Select(s) = query else {
        return false;
    };

    let one_group = s.group_by.is_empty() && s.is_grouped();
    let limited = matches!(&s.limit, Some(ExprNode::Param(Value::I64(0 | 1))));

    one_group || limited || keyed(s)
}

/// Whether the filter of `s`, a select of one table, pins every column of
/// that table's primary key to a value with `=` in its top-level `AND`.
fn keyed(s: &Select) -> bool {
    let FromClause::Table(table) = &s.from else {
        return false;
    };

    let mut pinned = Vec::new();

    if let Some(filter) = &s.filter {
        conjuncts(filter, &mut pinned);
    }

    !table.primary_key.is_empty() && table.primary_key.iter().all(|key| pinned.contains(key))
}

/// The columns `node`'s top-level `AND` sets equal to a value.
fn conjuncts(node: &ExprNode, pinned: &mut Vec<&'static str>) {
    match node {
        ExprNode::Binary(BinOp::And, l, r) => {
            conjuncts(l, pinned);
            conjuncts(r, pinned);
        }
        ExprNode::Binary(BinOp::Eq, l, r) => match (&**l, &**r) {
            (ExprNode::Column(c), ExprNode::Param(_))
            | (ExprNode::Param(_), ExprNode::Column(c))
                if c.source.0 == 0 =>
            {
                pinned.push(c.name);
            }
            _ => {}
        },
        _ => {}
    }
}

/// A statement's name, for a refusal.
fn statement_name(statement: &Statement) -> &'static str {
    match statement {
        Statement::Select(_) => "SELECT",
        Statement::Exists(_) => "SELECT EXISTS",
        Statement::Count(_) => "SELECT COUNT(*)",
        Statement::Insert(_) => "INSERT",
        Statement::Update(_) => "UPDATE",
        Statement::Delete(_) => "DELETE",
        Statement::Raw(_) => "raw SQL",
        Statement::ApplySecurity(_) => "a security context",
        Statement::Lock(_) => "an advisory lock",
    }
}
