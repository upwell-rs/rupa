//! The walk over an expression's nodes.

use rupa_core::SqlType;
use rupa_core::ir::{AggregateArg, ExprNode, PathSeg, Subquery, SubqueryKind};

use super::Shape;
use crate::cache::tag;
use crate::writer::single_row;

impl<'a, 'b> Shape<'a, 'b> {
    pub(super) fn opt_expr(&mut self, e: Option<&'a ExprNode>) {
        match e {
            None => self.push(tag::NONE),
            Some(e) => {
                self.push(tag::SOME);
                self.expr(e);
            }
        }
    }

    pub(super) fn exprs(&mut self, list: &'a [ExprNode]) {
        self.len(list.len());
        for e in list {
            self.expr(e);
        }
    }

    /// The caller lowers DSL calls and shapes again; the tokens still
    /// keep this shape distinct.
    pub(super) fn expr(&mut self, node: &'a ExprNode) {
        match node {
            ExprNode::Column(c) => {
                self.push(tag::COLUMN);
                self.column(*c);
            }
            ExprNode::Value(v) | ExprNode::Const(v) => self.param(v),
            ExprNode::Param(slot) => self.slot(*slot),
            ExprNode::Unary(op, e) => {
                self.push(tag::UNARY);
                self.push(*op as u64);
                self.expr(e);
            }
            ExprNode::Binary(op, l, r) => {
                self.push(tag::BINARY);
                self.push(*op as u64);
                self.expr(l);
                self.expr(r);
            }
            ExprNode::In {
                expr,
                list,
                negated,
            } => {
                self.push(tag::IN);
                self.push(u64::from(*negated));
                self.expr(expr);
                self.exprs(list);
            }
            ExprNode::RowCompare { op, left, right } => {
                self.push(tag::ROW_COMPARE);
                self.push(*op as u64);
                self.exprs(left);
                self.exprs(right);
            }
            ExprNode::RowIn { left, rows } => {
                self.push(tag::ROW_IN);
                self.exprs(left);
                self.len(rows.len());
                for row in rows {
                    self.exprs(row);
                }
            }
            ExprNode::JsonPath {
                column,
                path,
                as_text,
            } => {
                self.push(tag::JSON_PATH);
                self.column(*column);
                self.push(u64::from(*as_text));
                self.len(path.len());
                for seg in path {
                    match seg {
                        PathSeg::Key(k) => {
                            self.push(tag::KEY);
                            self.text(k);
                        }
                        PathSeg::Index(i) => {
                            self.push(tag::INDEX);
                            self.push(u64::from(*i));
                        }
                    }
                }
            }
            ExprNode::OfType(e, ty) => {
                self.push(tag::OF_TYPE);
                self.cast_type(SqlType::Custom(ty));
                self.expr(e);
            }
            ExprNode::Cast(e, ty) => {
                self.push(tag::CAST);
                self.cast_type(*ty);
                self.expr(e);
            }
            ExprNode::VarCharCast(e, len) => {
                self.push(tag::VARCHAR_CAST);
                self.push(u64::from(*len));
                self.expr(e);
            }
            ExprNode::RawOp(op, l, r) => {
                self.push(tag::RAW_OP);
                self.text(op);
                self.expr(l);
                self.expr(r);
            }
            ExprNode::Call(name, args) => {
                self.push(tag::CALL);
                self.text(name);
                self.exprs(args);
            }
            ExprNode::Excluded(column) => {
                self.push(tag::EXCLUDED);
                self.text(column);
            }
            ExprNode::Aggregate(aggregate) => {
                self.push(tag::AGGREGATE);
                self.text(aggregate.function.name());
                self.push(u64::from(aggregate.ty.tag()));
                match &aggregate.arg {
                    AggregateArg::Rows => self.push(tag::ROWS),
                    AggregateArg::Value(e) => {
                        self.push(tag::VALUE);
                        self.expr(e);
                    }
                    AggregateArg::Distinct(e) => {
                        self.push(tag::DISTINCT);
                        self.expr(e);
                    }
                }

                match aggregate.window {
                    None => self.push(tag::NONE),
                    Some(window) => {
                        self.push(tag::SOME);
                        self.text(window.sql());
                    }
                }
            }
            ExprNode::Dsl(call) => {
                self.saw_dsl = true;
                self.push(tag::DSL);
                self.push(std::ptr::from_ref(call.def) as u64);
                self.exprs(&call.args);
            }
            ExprNode::Subquery(subquery) => self.subquery(subquery),
        }
    }

    /// The kind, the tested expression, then the nested statement. A
    /// scalar subquery also records whether its select yields one row at
    /// most by its shape, which decides whether SQLite renders it at all and
    /// may depend on its limit's value.
    fn subquery(&mut self, subquery: &'a Subquery) {
        self.push(tag::SUBQUERY);
        match subquery.kind() {
            SubqueryKind::Exists => self.push(0),
            SubqueryKind::NotExists => self.push(1),
            SubqueryKind::Scalar(_) => {
                self.push(2);
                self.push(u64::from(single_row(subquery.query())));
            }
            SubqueryKind::In(tested) => {
                self.push(3);
                self.expr(tested);
            }
            SubqueryKind::NotIn(tested) => {
                self.push(4);
                self.expr(tested);
            }
        }

        self.statement(subquery.query());
    }
}
