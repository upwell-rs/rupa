//! Comparisons of a named type of one's own, whose operators PostgreSQL
//! takes from `pg_catalog` by name: its enum operators take any enum, so an
//! exact operator for the type declared on the search path would otherwise
//! be chosen, and run as the role that queries.
//!
//! Each operand that is no value is cast to the compared type: PostgreSQL
//! takes no domain for its operators' `anyenum`, so a column of a domain
//! over the type has no operator without it. A cast of a column of the type
//! itself is no cast at all to PostgreSQL, so the column's index still
//! serves, and one of a domain is matched to an index on its column too.
//!
//! A composite's operators take any `record`, so the same holds for it, and
//! its values are cast too: without the cast PostgreSQL sees a parameter of
//! the anonymous type `record`, which no driver can send.

#[cfg(test)]
mod tests;

use std::iter;

use rupa_core::SqlType;
use rupa_core::custom::CustomType;
use rupa_core::ir::{BinOp, ExprNode, UnOp};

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

    /// Writes `node`, an operand of a comparison of the named type `ty`,
    /// as [`expr`](Self::expr) does with `min`, cast to `ty` unless it is
    /// already cast to a type of one's own, or a value of an enum.
    pub(super) fn typed_operand(
        &mut self,
        node: &ExprNode,
        ty: Option<&'static CustomType>,
        min: u8,
    ) -> Result<(), RenderError> {
        match ty {
            Some(ty) if !typed_as_is(node, ty) => {
                self.cast(SqlType::Custom(ty), |w| w.expr(node, prec::ANY))
            }
            _ => self.expr(node, min),
        }
    }

    /// `(a, b)` of a row comparison, each item an operand of the comparison
    /// of the type at its position in `types`.
    fn typed_row(
        &mut self,
        items: &[ExprNode],
        types: &[Option<&'static CustomType>],
    ) -> Result<(), RenderError> {
        self.sql.push('(');

        for (n, item) in items.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(", ");
            }

            self.typed_operand(item, types.get(n).copied().flatten(), prec::ANY)?;
        }

        self.sql.push(')');

        Ok(())
    }

    /// Whether `node` is of a composite type on a dialect that has them.
    pub(super) fn is_composite(&self, node: &ExprNode) -> bool {
        self.syntax.qualifies_custom_operators()
            && node.custom_type().is_some_and(CustomType::is_composite)
    }

    /// `x IS NOT DISTINCT FROM NULL` for `IS NULL` of a composite, and
    /// `x IS DISTINCT FROM NULL` for `IS NOT NULL`: PostgreSQL's own tests
    /// look into the fields, and call a composite whose fields are all
    /// `NULL` null, and one with some `NULL` fields not "not null". `test`
    /// is `IS NULL` or `IS NOT NULL`.
    pub(super) fn composite_null_test(
        &mut self,
        test: UnOp,
        node: &ExprNode,
    ) -> Result<(), RenderError> {
        self.expr(node, prec::ABOVE_CMP)?;
        self.sql.push_str(match test {
            UnOp::IsNull => " IS NOT DISTINCT FROM NULL",
            _ => " IS DISTINCT FROM NULL",
        });

        Ok(())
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
        self.compare_as(op, l, r, compared_type([l, r]))
    }

    /// `l OPERATOR(pg_catalog.op) r`, comparing as `ty`.
    fn compare_as(
        &mut self,
        op: BinOp,
        l: &ExprNode,
        r: &ExprNode,
        ty: Option<&'static CustomType>,
    ) -> Result<(), RenderError> {
        self.typed_operand(l, ty, prec::ATOM)?;
        self.qualified_operator(op);

        self.typed_operand(r, ty, prec::ATOM)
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
        let ty = compared_type(list.iter().chain([expr]));

        self.sql.push('(');

        for (n, item) in list.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(join);
            }

            self.compare_as(op, expr, item, ty)?;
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
        let types = row_types(left, rows.iter().map(Vec::as_slice));

        self.sql.push('(');

        for (n, row) in rows.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(" OR ");
            }

            self.typed_row(left, &types)?;
            self.qualified_operator(BinOp::Eq);
            self.typed_row(row, &types)?;
        }

        self.sql.push(')');

        Ok(())
    }

    /// `(a, b) OPERATOR(pg_catalog.op) (x, y)`.
    pub(super) fn qualified_row_compare(
        &mut self,
        op: BinOp,
        left: &[ExprNode],
        right: &[ExprNode],
    ) -> Result<(), RenderError> {
        let types = row_types(left, [right]);

        self.typed_row(left, &types)?;
        self.qualified_operator(op);

        self.typed_row(right, &types)
    }

    /// The operator of `x IN (query)` or `x NOT IN (query)`, written before
    /// the query: ` IN `, or ` OPERATOR(pg_catalog.=) ANY ` and
    /// ` OPERATOR(pg_catalog.<>) ALL ` when the comparison qualifies. The
    /// type compared, then: what the query's column is cast to.
    pub(super) fn in_query_operator(
        &mut self,
        tested: &ExprNode,
        membership: Membership,
    ) -> Result<Option<&'static CustomType>, RenderError> {
        if !self.qualifies([tested]) {
            self.expr(tested, prec::ABOVE_CMP)?;
            self.sql.push_str(membership.keyword());

            return Ok(None);
        }

        let ty = compared_type([tested]);

        self.typed_operand(tested, ty, prec::ATOM)?;
        self.qualified_operator(membership.operator());
        self.sql.push_str(membership.quantifier());

        Ok(ty)
    }
}

/// The named type of one's own a comparison of `operands` is of.
fn compared_type<'n>(
    operands: impl IntoIterator<Item = &'n ExprNode>,
) -> Option<&'static CustomType> {
    operands
        .into_iter()
        .filter_map(ExprNode::custom_type)
        .find(|ty| ty.name.is_some())
}

/// The compared type at each position of a row comparison of `left` with
/// each of `rows`.
fn row_types<'n>(
    left: &'n [ExprNode],
    rows: impl IntoIterator<Item = &'n [ExprNode]> + Clone,
) -> Vec<Option<&'static CustomType>> {
    left.iter()
        .enumerate()
        .map(|(n, l)| {
            compared_type(
                iter::once(l).chain(rows.clone().into_iter().filter_map(|row| row.get(n))),
            )
        })
        .collect()
}

/// Whether `node` is of the compared type `ty` as it is written: a cast to
/// a type of one's own, or a value, bound or written in, of an enum, whose
/// type the comparison gives it. A composite value would be a `record`.
fn typed_as_is(node: &ExprNode, ty: &CustomType) -> bool {
    match node {
        ExprNode::OfType(inner, _) => typed_as_is(inner, ty),
        ExprNode::Cast(_, SqlType::Custom(_)) => true,
        ExprNode::Param(_) | ExprNode::Value(_) | ExprNode::Const(_) => !ty.is_composite(),
        _ => false,
    }
}
