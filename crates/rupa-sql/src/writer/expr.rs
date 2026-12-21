//! Expressions: operator precedence and rendering.

use rupa_core::SqlType;
use rupa_core::ir::{Aggregate, AggregateArg, AggregateFn, BinOp, ExprNode, SubqueryKind, UnOp};

use crate::RenderError;

use super::qualified::Membership;
use super::{MAX_LOWERING_DEPTH, Writer};

/// Binding strength, loosest first. An operand is parenthesized when its
/// precedence is below the minimum its context requires.
pub(super) mod prec {
    pub const ANY: u8 = 0;
    pub const OR: u8 = 1;
    pub const AND: u8 = 2;
    pub const NOT: u8 = 3;
    pub const CMP: u8 = 4;
    /// Operands of comparisons and NOT: anything looser than an atom-like
    /// expression is wrapped (comparisons don't chain).
    pub const ABOVE_CMP: u8 = 5;
    /// JSON path operators (`->`, `->>`): bind tighter than comparisons and
    /// `IS`, but share a level with other symbolic operators such as `@>`.
    pub const JSON_OP: u8 = 9;
    pub const ATOM: u8 = 10;
}

fn precedence(node: &ExprNode) -> u8 {
    match node {
        ExprNode::Binary(BinOp::Or, ..) => prec::OR,
        ExprNode::Binary(BinOp::And, ..) => prec::AND,
        ExprNode::Unary(UnOp::Not, _) => prec::NOT,
        ExprNode::Subquery(subquery) => match subquery.kind() {
            SubqueryKind::NotExists => prec::NOT,
            SubqueryKind::In(_) | SubqueryKind::NotIn(_) => prec::CMP,
            SubqueryKind::Exists | SubqueryKind::Scalar(_) => prec::ATOM,
        },
        ExprNode::In { list, .. } if list.is_empty() => prec::ATOM,
        ExprNode::RowIn { rows, .. } if rows.is_empty() => prec::ATOM,
        ExprNode::Binary(..)
        | ExprNode::Unary(..)
        | ExprNode::In { .. }
        | ExprNode::RowCompare { .. }
        | ExprNode::RowIn { .. }
        | ExprNode::RawOp(..) => prec::CMP,
        ExprNode::JsonPath { .. } => prec::JSON_OP,
        ExprNode::OfType(inner, _) => precedence(inner),
        ExprNode::Column(_)
        | ExprNode::Param(_)
        | ExprNode::Value(_)
        | ExprNode::Const(_)
        | ExprNode::Cast(..)
        | ExprNode::VarCharCast(..)
        | ExprNode::Call(..)
        | ExprNode::Excluded(_)
        | ExprNode::Aggregate(_)
        | ExprNode::Dsl(_) => prec::ATOM,
    }
}

pub(super) fn binop(op: BinOp) -> &'static str {
    match op {
        BinOp::Eq => "=",
        BinOp::Ne => "<>",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "AND",
        BinOp::Or => "OR",
        BinOp::Like => "LIKE",
    }
}

fn binop_prec(op: BinOp) -> u8 {
    match op {
        BinOp::Or => prec::OR,
        BinOp::And => prec::AND,
        _ => prec::ABOVE_CMP,
    }
}

/// `name` or `schema.name`, each part an identifier.
pub(super) fn valid_function_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('.').all(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// Either a keyword operator (`ILIKE`, `IS DISTINCT FROM`) or a symbolic one
/// (`@>`, `->>`), never containing comment starters.
pub(super) fn valid_operator(op: &str) -> bool {
    let keyword = op
        .split(' ')
        .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphabetic()));
    let symbolic = !op.is_empty()
        && op.chars().all(|c| "+-*/<>=~!@#%^&|?".contains(c))
        && !op.contains("--")
        && !op.contains("/*");
    keyword || symbolic
}

impl Writer<'_> {
    pub(super) fn list(&mut self, items: &[ExprNode]) -> Result<(), RenderError> {
        self.sql.push('(');
        for (n, e) in items.iter().enumerate() {
            if n > 0 {
                self.sql.push_str(", ");
            }

            self.expr(e, prec::ANY)?;
        }

        self.sql.push(')');
        Ok(())
    }

    /// Renders `node`, parenthesized if it binds looser than `min`.
    ///
    /// `x IN ()` is invalid SQL; an empty list matches nothing.
    ///
    /// Render the operand on its own (parameters still number in
    /// order), then let the dialect wrap it.
    pub(super) fn expr(&mut self, node: &ExprNode, min: u8) -> Result<(), RenderError> {
        if let ExprNode::Dsl(call) = node {
            if self.lowering_depth >= MAX_LOWERING_DEPTH {
                return Err(RenderError::TooDeep);
            }

            let lowered = call.lower(self.dialect)?;
            self.lowering_depth += 1;
            let r = self.expr(&lowered, min);
            self.lowering_depth -= 1;
            return r;
        }

        let wrap = precedence(node) < min;
        if wrap {
            self.sql.push('(');
        }

        match node {
            ExprNode::OfType(inner, _) => self.expr(inner, min)?,
            ExprNode::Binary(
                op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge),
                l,
                r,
            ) if self.qualifies([&**l, &**r]) => {
                self.qualified_compare(*op, l, r)?;
            }
            ExprNode::In {
                expr,
                list,
                negated,
            } if !list.is_empty() && self.qualifies(list.iter().chain([&**expr])) => {
                self.qualified_in(expr, list, Membership::of(*negated))?;
            }
            ExprNode::RowIn { left, rows }
                if !rows.is_empty() && self.qualifies(left.iter().chain(rows.iter().flatten())) =>
            {
                self.qualified_row_in(left, rows)?;
            }
            ExprNode::RowCompare { op, left, right }
                if self.qualifies(left.iter().chain(right)) =>
            {
                self.qualified_row_compare(*op, left, right)?;
            }
            ExprNode::Column(c) => self.column(*c)?,
            ExprNode::Value(v) | ExprNode::Const(v) => self.value(v)?,
            ExprNode::Param(slot) => self.slot(*slot)?,
            ExprNode::Unary(UnOp::Not, e) => {
                self.sql.push_str("NOT ");
                self.expr(e, prec::ABOVE_CMP)?;
            }
            ExprNode::Unary(op @ (UnOp::IsNull | UnOp::IsNotNull), e) if self.is_composite(e) => {
                self.composite_null_test(*op == UnOp::IsNull, e)?;
            }
            ExprNode::Unary(op @ (UnOp::IsNull | UnOp::IsNotNull), e) => {
                self.expr(e, prec::ABOVE_CMP)?;
                self.sql.push_str(if *op == UnOp::IsNull {
                    " IS NULL"
                } else {
                    " IS NOT NULL"
                });
            }
            ExprNode::Binary(op, l, r) => {
                let p = binop_prec(*op);
                self.expr(l, p)?;
                self.sql.push(' ');
                self.sql.push_str(binop(*op));
                self.sql.push(' ');
                self.expr(r, p)?;
                if *op == BinOp::Like {
                    self.sql.push_str(self.syntax.like_escape());
                }
            }
            ExprNode::In { list, negated, .. } if list.is_empty() => {
                self.sql.push_str(if *negated { "TRUE" } else { "FALSE" });
            }
            ExprNode::In {
                expr,
                list,
                negated,
            } => {
                self.expr(expr, prec::ABOVE_CMP)?;
                self.sql
                    .push_str(if *negated { " NOT IN " } else { " IN " });
                self.list(list)?;
            }
            ExprNode::RowIn { rows, .. } if rows.is_empty() => self.sql.push_str("FALSE"),
            ExprNode::RowIn { left, rows } => {
                self.list(left)?;
                self.sql.push_str(" IN (");
                self.syntax.row_list_open(&mut self.sql);

                for (n, row) in rows.iter().enumerate() {
                    if n > 0 {
                        self.sql.push_str(", ");
                    }

                    self.list(row)?;
                }

                self.sql.push(')');
            }
            ExprNode::RowCompare { op, left, right } => {
                self.list(left)?;
                self.sql.push(' ');
                self.sql.push_str(binop(*op));
                self.sql.push(' ');
                self.list(right)?;
            }
            ExprNode::JsonPath {
                column,
                path,
                as_text,
            } => {
                let mut col = String::new();
                self.write_column(*column, &mut col)?;
                self.syntax.json_path(&col, path, *as_text, &mut self.sql)?;
            }
            ExprNode::Cast(e, ty) => self.cast(*ty, |w| w.expr(e, prec::ANY))?,
            ExprNode::VarCharCast(e, len) => {
                self.syntax.varchar_cast_open(&mut self.sql);
                self.expr(e, prec::ANY)?;
                self.syntax.varchar_cast_close(*len, &mut self.sql);
            }
            ExprNode::RawOp(op, l, r) => {
                if !valid_operator(op) {
                    return Err(RenderError::InvalidToken(op));
                }

                self.expr(l, prec::ATOM)?;
                self.sql.push(' ');
                self.sql.push_str(op);
                self.sql.push(' ');
                self.expr(r, prec::ATOM)?;
            }
            ExprNode::Call(name, args) => {
                if !valid_function_name(name) {
                    return Err(RenderError::InvalidToken(name));
                }

                self.check_function(name, args.len())?;

                self.sql.push_str(name);
                self.list(args)?;
            }
            ExprNode::Excluded(column) => self.excluded(column)?,
            ExprNode::Aggregate(aggregate) => self.aggregate(aggregate)?,
            ExprNode::Subquery(subquery) => self.subquery(subquery)?,
            ExprNode::Dsl(_) => unreachable!("lowered above"),
        }

        if wrap {
            self.sql.push(')');
        }

        Ok(())
    }

    /// `operand` as rendered by `render`, cast to `ty` the dialect's way.
    pub(super) fn cast(
        &mut self,
        ty: SqlType,
        render: impl FnOnce(&mut Self) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        let outer = std::mem::take(&mut self.sql);
        let inner = render(self).map(|()| std::mem::replace(&mut self.sql, outer))?;
        let cast = self.syntax.cast(&inner, ty)?;
        self.sql.push_str(&cast);

        Ok(())
    }

    /// `COUNT(*)`, `SUM(x)`, `AVG(CAST(x AS double))`, .., then
    /// `OVER ()` for a window aggregate. An integer sum is cast back to a
    /// `bigint` where the dialect widens it ([`Syntax::casts_integer_sum`]);
    /// an average reads its values as doubles, so every dialect divides
    /// in floating point (MySQL's `AVG` of integers is a `DECIMAL` with
    /// four more digits). DDL holds no aggregate.
    ///
    /// [`Syntax::casts_integer_sum`]: super::Syntax::casts_integer_sum
    fn aggregate(&mut self, aggregate: &Aggregate) -> Result<(), RenderError> {
        self.check_aggregate(aggregate.function)?;

        let outer = std::mem::take(&mut self.determined);
        let called = if aggregate.is_integer_sum() && self.syntax.casts_integer_sum() {
            self.cast(SqlType::I64, |w| w.aggregate_call(aggregate))
        } else {
            self.aggregate_call(aggregate)
        };

        self.determined = outer;
        called?;

        if let Some(window) = aggregate.window {
            self.sql.push(' ');
            self.sql.push_str(window.sql());
        }

        Ok(())
    }

    fn aggregate_call(&mut self, aggregate: &Aggregate) -> Result<(), RenderError> {
        self.sql.push_str(aggregate.function.name());
        self.sql.push('(');
        match &aggregate.arg {
            AggregateArg::Rows => self.sql.push('*'),
            AggregateArg::Value(x) if aggregate.function == AggregateFn::Avg => {
                self.cast(SqlType::F64, |w| w.expr(x, prec::ANY))?;
            }
            AggregateArg::Value(x) => self.expr(x, prec::ANY)?,
            AggregateArg::Distinct(x) => {
                self.sql.push_str("DISTINCT ");
                self.expr(x, prec::ANY)?;
            }
        }

        self.sql.push(')');

        Ok(())
    }
}
