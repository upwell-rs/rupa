//! Comparisons of a named type of one's own, whose operators PostgreSQL
//! takes from `pg_catalog` by name: its enum operators take any enum, so an
//! exact operator for the type declared on the search path would otherwise
//! be chosen, and run as the role that queries.

use rupa_core::ir::{BinOp, ExprNode};

use crate::RenderError;

use super::Writer;
use super::expr::{binop, prec};

/// Whether `IN` tests a value to be among the candidates or outside them.
#[derive(Debug, Clone, Copy)]
pub(super) enum Membership {
    /// `IN`.
    Among,
    /// `NOT IN`.
    Outside,
}

impl Membership {
    /// The membership an `IN` node's `negated` flag stands for.
    pub(super) fn of(negated: bool) -> Self {
        match negated {
            true => Self::Outside,
            false => Self::Among,
        }
    }

    /// The bare keyword, with spaces around it.
    fn keyword(self) -> &'static str {
        match self {
            Self::Among => " IN ",
            Self::Outside => " NOT IN ",
        }
    }

    /// The comparison each candidate gets.
    fn operator(self) -> BinOp {
        match self {
            Self::Among => BinOp::Eq,
            Self::Outside => BinOp::Ne,
        }
    }

    /// What joins the comparisons of a list.
    fn join(self) -> &'static str {
        match self {
            Self::Among => " OR ",
            Self::Outside => " AND ",
        }
    }

    /// The quantifier over a query's rows.
    fn quantifier(self) -> &'static str {
        match self {
            Self::Among => "ANY ",
            Self::Outside => "ALL ",
        }
    }
}

impl Writer<'_> {
    /// Whether a comparison of `operands` names its operator in
    /// `pg_catalog`: the dialect asks for it and an operand is of a named
    /// type of one's own.
    pub(super) fn qualifies<'n>(&self, operands: impl IntoIterator<Item = &'n ExprNode>) -> bool {
        self.syntax.qualifies_custom_operators()
            && operands
                .into_iter()
                .any(|operand| operand.custom_type().is_some_and(|ty| ty.name.is_some()))
    }

    /// ` OPERATOR(pg_catalog.op) `.
    pub(super) fn qualified_operator(&mut self, op: BinOp) {
        self.sql.push_str(" OPERATOR(pg_catalog.");
        self.sql.push_str(binop(op));
        self.sql.push_str(") ");
    }

    /// `l OPERATOR(pg_catalog.op) r`, each operand an atom: a qualified
    /// operator binds tighter than a bare comparison.
    pub(super) fn qualified_compare(
        &mut self,
        op: BinOp,
        l: &ExprNode,
        r: &ExprNode,
    ) -> Result<(), RenderError> {
        self.expr(l, prec::ATOM)?;
        self.qualified_operator(op);

        self.expr(r, prec::ATOM)
    }

    /// `x IN (a, b)` as `(x = a OR x = b)`, and `NOT IN` as
    /// `(x <> a AND x <> b)`, with qualified operators. Both keep `IN`'s
    /// answer for a `NULL` item.
    pub(super) fn qualified_in(
        &mut self,
        expr: &ExprNode,
        list: &[ExprNode],
        membership: Membership,
    ) -> Result<(), RenderError> {
        let (op, join) = (membership.operator(), membership.join());

        self.sql.push('(');

        for (n, item) in list.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(join);
            }

            self.qualified_compare(op, expr, item)?;
        }

        self.sql.push(')');

        Ok(())
    }

    /// `(a, b) IN ((x, y), ..)` as `((a, b) = (x, y) OR ..)` with qualified
    /// row comparisons.
    pub(super) fn qualified_row_in(
        &mut self,
        left: &[ExprNode],
        rows: &[Vec<ExprNode>],
    ) -> Result<(), RenderError> {
        self.sql.push('(');

        for (n, row) in rows.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(" OR ");
            }

            self.list(left)?;
            self.qualified_operator(BinOp::Eq);
            self.list(row)?;
        }

        self.sql.push(')');

        Ok(())
    }

    /// The operator of `x IN (query)` or `x NOT IN (query)`, written before
    /// the query: ` IN `, or ` OPERATOR(pg_catalog.=) ANY ` and
    /// ` OPERATOR(pg_catalog.<>) ALL ` when the comparison qualifies.
    pub(super) fn in_query_operator(
        &mut self,
        tested: &ExprNode,
        membership: Membership,
    ) -> Result<(), RenderError> {
        if !self.qualifies([tested]) {
            self.expr(tested, prec::ABOVE_CMP)?;
            self.sql.push_str(membership.keyword());

            return Ok(());
        }

        self.expr(tested, prec::ATOM)?;
        self.qualified_operator(membership.operator());
        self.sql.push_str(membership.quantifier());

        Ok(())
    }
}
