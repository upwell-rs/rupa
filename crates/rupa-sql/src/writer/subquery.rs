//! Subqueries: `EXISTS (..)`, `x IN (..)` and scalar `(..)`.

use rupa_core::Value;
use rupa_core::custom::CustomType;
use rupa_core::ir::{
    BinOp, ExprNode, FromClause, RawPart, RawSql, Select, SourceId, Statement, Subquery,
    SubqueryKind, TableRef,
};

use crate::{Keep, RenderError, SubqueryRefusal};

use super::Writer;
use super::qualified::Membership;

impl Writer<'_> {
    /// `EXISTS (..)`, `NOT EXISTS (..)`, `(..)`, `x IN (..)` or
    /// `x NOT IN (..)`. The nested statement has its own sources: the
    /// enclosing statement's are put aside while it is written, its
    /// parameters number on from the enclosing ones, and its columns of an
    /// enclosing statement are qualified by that statement's aliases.
    ///
    /// Where the dialect refuses the subquery as written but runs the same
    /// query as a derived table (MySQL: see [`materialized`](Self::materialized)),
    /// it is written as `(SELECT * FROM (..) AS "t<n>")`.
    pub(super) fn subquery(&mut self, subquery: &Subquery) -> Result<(), RenderError> {
        self.check_subquery()?;

        let materialized = self.materialized(subquery)?;

        let compared = match subquery.kind() {
            SubqueryKind::Exists => {
                self.sql.push_str("EXISTS ");
                None
            }
            SubqueryKind::NotExists => {
                self.sql.push_str("NOT EXISTS ");
                None
            }
            SubqueryKind::Scalar(_) => None,
            SubqueryKind::In(tested) => self.in_query_operator(tested, Membership::Among)?,
            SubqueryKind::NotIn(tested) => self.in_query_operator(tested, Membership::Outside)?,
        };

        let frame = self.enter_subquery();
        let target = self.write_target;

        self.sql.push('(');
        let written = match materialized {
            Some(alias) => {
                self.write_target = None;
                self.sql.push_str("SELECT * FROM (");

                let written = self.nested(subquery, compared);

                self.sql.push_str(") AS ");
                self.alias_ident(alias, SourceId(0));
                written
            }
            None => self.nested(subquery, compared),
        };
        self.sql.push(')');
        self.write_target = target;
        self.leave_subquery(frame);

        written
    }

    /// The alias of the derived table `subquery` is written in, when the
    /// dialect refuses it as written but runs the same query materialized:
    /// on MySQL, an `IN` subquery with a `LIMIT` (error 1235), and an
    /// update's or delete's subquery that reads the target table (error
    /// 1093). A correlated subquery reading the target has no such form (a
    /// derived table reading the target and the enclosing row yields wrong
    /// rows) and is refused.
    fn materialized(&mut self, subquery: &Subquery) -> Result<Option<u16>, RenderError> {
        let Statement::Select(s) = subquery.query() else {
            return Ok(None);
        };
        let tested = subquery.kind().tested().is_some();
        let paged = s.limit.is_some() || s.offset.is_some();
        let limited = tested && paged && !self.syntax.limits_in_subqueries();
        let target = self.write_target.filter(|target| reads(s, *target));

        if let Some(table) = target
            && subquery.is_correlated()
        {
            return Err(RenderError::Subquery {
                dialect: self.dialect.id(),
                refusal: SubqueryRefusal::CorrelatedWriteTarget { table },
            });
        }

        match limited || target.is_some() {
            true => self.take_aliases(1).map(Some),
            false => Ok(None),
        }
    }

    /// The nested statement; a select's columns cast to `compared`, the
    /// named type an `IN` compares them as.
    fn nested(
        &mut self,
        subquery: &Subquery,
        compared: Option<&'static CustomType>,
    ) -> Result<(), RenderError> {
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

                self.select_as(s, compared)
            }
            Statement::Raw(raw) => {
                self.raw(raw)?;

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

    /// Fragments as they are, names quoted, parameters as placeholders.
    pub(super) fn raw(&mut self, raw: &RawSql) -> Result<(), RenderError> {
        for part in &raw.parts {
            match part {
                RawPart::Sql(s) => self.sql.push_str(s),
                RawPart::Ident(name) => self.run_time_ident(name)?,
                RawPart::Unchecked(text) => {
                    self.keep = Keep::Once;
                    self.sql.push_str(text);
                }
                RawPart::Value(v) => self.param(v),
                RawPart::Param(slot) => self.slot(*slot)?,
            }
        }

        Ok(())
    }

    /// A name chosen at run time, quoted. A quoted name can be neither empty
    /// nor hold NUL on any dialect.
    fn run_time_ident(&mut self, name: &str) -> Result<(), RenderError> {
        if name.is_empty() || name.contains('\0') {
            return Err(RenderError::InvalidIdentifier(name.to_owned()));
        }

        self.keep = Keep::Once;
        self.syntax.quote_run_time_ident(name, &mut self.sql);

        Ok(())
    }
}

/// Whether `s` reads `table`, as its base table or a joined one.
fn reads(s: &Select, table: TableRef) -> bool {
    let same = |other: &TableRef| other.schema == table.schema && other.name == table.name;

    match &s.from {
        FromClause::Table(base) => same(base),
        FromClause::Join { base, joins } => {
            same(base) || joins.iter().any(|join| same(&join.table))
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
    let limited = matches!(
        &s.limit,
        Some(ExprNode::Value(Value::I64(0 | 1)) | ExprNode::Const(Value::I64(0 | 1)))
    );

    one_group || limited || keyed(s)
}

/// Whether the filter of `s`, a select of one table, pins every column of
/// that table's primary key to a value with `=` in its top-level `AND`: a
/// bound value, or a column of an enclosing statement, which is one value
/// each time the subquery runs.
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
            (ExprNode::Column(c), value) | (value, ExprNode::Column(c))
                if c.source.0 == 0 && c.depth == 0 && is_value(value) =>
            {
                pinned.push(c.name);
            }
            _ => {}
        },
        _ => {}
    }
}

/// Whether `node` is one value each time its statement runs: a bound
/// value, a slot bound per call, a constant, or a column of an enclosing
/// statement.
fn is_value(node: &ExprNode) -> bool {
    match node {
        ExprNode::Param(_) | ExprNode::Value(_) | ExprNode::Const(_) => true,
        ExprNode::Column(c) => c.depth > 0,
        _ => false,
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
