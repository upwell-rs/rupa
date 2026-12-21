//! Canonical records for expressions of schema objects: the tree of the
//! expression IR, each node behind a tag naming its variant. Only what the
//! rendering depends on is recorded.

use rupa_core::Dialect;
use rupa_core::ir::{AggregateArg, BinOp, ColumnRef, DslCall, ExprNode, PathSeg, UnOp};
use rupa_core::schema::{DdlExpr, Index, IndexPart};
use rupa_sql::MAX_LOWERING_DEPTH;

use super::Encoder;

impl Encoder<'_> {
    /// What an index adds to the record of its columns: where its
    /// expressions sit and what they are, then its predicate. A column-only,
    /// unfiltered index adds nothing, so it encodes as it did before
    /// expressions existed.
    pub(super) fn index_expressions(&mut self, index: &Index) {
        let expressions: Vec<_> = index
            .parts
            .iter()
            .enumerate()
            .filter_map(|(position, part)| match part {
                IndexPart::Expr(part) => Some((position, &part.expr)),
                IndexPart::Column(_) => None,
            })
            .collect();

        if !expressions.is_empty() {
            self.str("expression-parts");
            self.len(expressions.len());

            for (position, expr) in expressions {
                self.len(position);
                self.ddl_expr(expr);
            }
        }

        if !index.predicates.is_empty() {
            self.str("predicate");
            self.conjunction(&index.predicates);
        }
    }

    pub(super) fn ddl_expr(&mut self, expr: &DdlExpr) {
        self.node(&expr.node, 0);
    }

    /// Conditions ANDed in order, recorded as the left-nested `AND` of their
    /// nodes, so filtering twice records what one filter of both does.
    fn conjunction(&mut self, conditions: &[DdlExpr]) {
        for _ in 1..conditions.len() {
            self.str("binary");
            self.str(binary_name(BinOp::And));
        }

        for condition in conditions {
            self.ddl_expr(condition);
        }
    }

    /// `depth` counts the DSL lowerings `node` sits inside.
    fn node(&mut self, node: &ExprNode, depth: usize) {
        match node {
            ExprNode::Column(column) => {
                self.str("column");
                self.column_ref(*column);
            }
            ExprNode::Param(slot) => {
                self.str("slot");
                self.len(slot.index());
            }
            ExprNode::Value(value) | ExprNode::Const(value) => {
                self.str("param");

                match value {
                    rupa_core::Value::Null(ty) => {
                        self.str("null");
                        self.sql_type(*ty);
                    }
                    value => self.value(value),
                }
            }
            ExprNode::Unary(op, operand) => {
                self.str("unary");
                self.str(match op {
                    UnOp::Not => "not",
                    UnOp::IsNull => "is-null",
                    UnOp::IsNotNull => "is-not-null",
                });
                self.node(operand, depth);
            }
            ExprNode::Binary(op, lhs, rhs) => {
                self.str("binary");
                self.str(binary_name(*op));
                self.node(lhs, depth);
                self.node(rhs, depth);
            }
            ExprNode::In {
                expr,
                list,
                negated,
            } => {
                self.str("in");
                self.flag(*negated);
                self.node(expr, depth);
                self.nodes(list, depth);
            }
            ExprNode::RowCompare { op, left, right } => {
                self.str("row-compare");
                self.str(binary_name(*op));
                self.nodes(left, depth);
                self.nodes(right, depth);
            }
            ExprNode::RowIn { left, rows } => {
                self.str("row-in");
                self.nodes(left, depth);
                self.len(rows.len());

                for row in rows {
                    self.nodes(row, depth);
                }
            }
            ExprNode::JsonPath {
                column,
                path,
                as_text,
            } => {
                self.str("json-path");
                self.column_ref(*column);
                self.flag(*as_text);
                self.len(path.len());

                for segment in path {
                    match segment {
                        PathSeg::Key(key) => {
                            self.str("key");
                            self.str(key);
                        }
                        PathSeg::Index(index) => {
                            self.str("index");
                            self.len(*index as usize);
                        }
                    }
                }
            }
            ExprNode::OfType(operand, _) => self.node(operand, depth),
            ExprNode::Cast(operand, ty) => {
                self.str("cast");
                self.sql_type(*ty);
                self.node(operand, depth);
            }
            ExprNode::VarCharCast(operand, len) => {
                self.str("varchar-cast");
                self.len(*len as usize);
                self.node(operand, depth);
            }
            ExprNode::Dsl(call) => {
                self.str("dsl");
                self.dsl = true;

                if let Some(target) = self.target {
                    self.lowered(call, target, depth);
                }
            }
            ExprNode::RawOp(op, lhs, rhs) => {
                self.str("raw-op");
                self.str(op);
                self.node(lhs, depth);
                self.node(rhs, depth);
            }
            ExprNode::Call(name, args) => {
                self.str("call");
                self.str(name);
                self.nodes(args, depth);
            }
            ExprNode::Excluded(column) => {
                self.str("excluded");
                self.str(column);
            }
            ExprNode::Aggregate(aggregate) => {
                self.str("aggregate");
                self.str(aggregate.function.name());
                self.sql_type(aggregate.ty);

                match &aggregate.arg {
                    AggregateArg::Rows => self.str("rows"),
                    AggregateArg::Value(arg) => {
                        self.str("value");
                        self.node(arg, depth);
                    }
                    AggregateArg::Distinct(arg) => {
                        self.str("distinct");
                        self.node(arg, depth);
                    }
                }

                match aggregate.window {
                    None => self.str("no-window"),
                    Some(window) => self.str(window.sql()),
                }
            }
            ExprNode::Subquery(_) => self.str("subquery"),
        }
    }

    fn nodes(&mut self, nodes: &[ExprNode], depth: usize) {
        self.len(nodes.len());

        for node in nodes {
            self.node(node, depth);
        }
    }

    /// A DSL call is identified by what it renders as on the target: its
    /// lowering for `dialect`, which includes its arguments. Other dialects'
    /// lowerings are never consulted. A function without a lowering for the
    /// target (or whose lowering fails) is a record of its own, without the
    /// error's text.
    fn lowered(&mut self, call: &DslCall, dialect: &dyn Dialect, depth: usize) {
        match call.lower(dialect) {
            Ok(node) if depth < MAX_LOWERING_DEPTH => self.node(&node, depth + 1),
            _ => self.str("lowering-unavailable"),
        }
    }

    fn column_ref(&mut self, column: ColumnRef) {
        self.len(usize::from(column.source.0));
        self.str(column.name);
    }
}

fn binary_name(op: BinOp) -> &'static str {
    match op {
        BinOp::Eq => "eq",
        BinOp::Ne => "ne",
        BinOp::Lt => "lt",
        BinOp::Le => "le",
        BinOp::Gt => "gt",
        BinOp::Ge => "ge",
        BinOp::And => "and",
        BinOp::Or => "or",
        BinOp::Like => "like",
    }
}
