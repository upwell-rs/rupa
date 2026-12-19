//! The token stream that identifies a statement's shape.

use rupa_core::Value;
use rupa_core::dialect::{Capability, Dialect};
use rupa_core::ir::{
    AggregateArg, ColumnRef, ConflictAction, ConflictReport, ConflictTarget, ExprNode, FromClause,
    OnConflict, OrderBy, PathSeg, RawPart, Select, Slot, Statement, Subquery, SubqueryKind,
    TableRef,
};

use crate::writer::single_row;

/// Builds the token stream of a statement into a borrowed buffer, cloning
/// its parameter values in token order (a hit binds exactly those).
pub(super) struct Shape<'a, 'b> {
    tokens: &'b mut Vec<u64>,
    pub(super) values: Vec<Value>,
    /// The parameters themselves, when recording a binding plan.
    pub(super) refs: Vec<&'a Value>,
    recording: bool,
    /// Whether the statement still contains a DSL call.
    pub(super) saw_dsl: bool,
    /// Whether raw SQL in the statement holds text made at run time.
    pub(super) run_time_text: bool,
}

/// Token tags. Each tag is followed by its node's fields; lists are prefixed
/// with their length, so the stream is unambiguous.
mod tag {
    pub const SELECT: u64 = 1;
    pub const EXISTS: u64 = 2;
    pub const INSERT: u64 = 3;
    pub const UPDATE: u64 = 4;
    pub const DELETE: u64 = 5;
    pub const RAW: u64 = 6;
    pub const SECURITY: u64 = 7;
    pub const LOCK: u64 = 8;
    pub const COUNT: u64 = 9;
    pub const NONE: u64 = 10;
    pub const SOME: u64 = 11;
    pub const RAW_SQL: u64 = 12;
    /// Text made at run time. The text is not a token: such a statement is
    /// never looked up or stored.
    pub const RAW_RUN_TIME: u64 = 13;
    pub const PARAM: u64 = 20;
    pub const COLUMN: u64 = 21;
    pub const UNARY: u64 = 22;
    pub const BINARY: u64 = 23;
    pub const IN: u64 = 24;
    pub const JSON_PATH: u64 = 25;
    pub const CAST: u64 = 26;
    pub const RAW_OP: u64 = 27;
    pub const CALL: u64 = 28;
    pub const DSL: u64 = 29;
    pub const KEY: u64 = 30;
    pub const INDEX: u64 = 31;
    pub const VARCHAR_CAST: u64 = 32;
    pub const ROW_COMPARE: u64 = 33;
    pub const AGGREGATE: u64 = 34;
    pub const ROWS: u64 = 35;
    pub const VALUE: u64 = 36;
    pub const DISTINCT: u64 = 37;
    pub const ROW_IN: u64 = 38;
    pub const SLOT: u64 = 39;
    /// Starts a join's sources; a single table starts with its schema token
    /// (`NONE`/`SOME`) instead, so the two never share a shape.
    pub const JOIN: u64 = 40;
    pub const CONFLICT: u64 = 50;
    pub const CONFLICT_COLUMNS: u64 = 51;
    pub const CONFLICT_CONSTRAINT: u64 = 52;
    pub const DO_NOTHING: u64 = 53;
    pub const DO_UPDATE: u64 = 54;
    pub const EXCLUDED: u64 = 55;
    pub const SUBQUERY: u64 = 60;
}

const CAPABILITIES: [Capability; 7] = [
    Capability::Ilike,
    Capability::JsonPath,
    Capability::JsonContainment,
    Capability::Returning,
    Capability::Savepoints,
    Capability::NativeRls,
    Capability::ReadOnlyTransactions,
];

impl<'a, 'b> Shape<'a, 'b> {
    /// Starts a shape with the dialect: its id picks the SQL syntax, and its
    /// capabilities decide what renders at all.
    pub(super) fn new(dialect: &dyn Dialect, tokens: &'b mut Vec<u64>, recording: bool) -> Self {
        let caps = CAPABILITIES
            .iter()
            .enumerate()
            .filter(|(_, c)| dialect.supports(**c))
            .fold(0u64, |mask, (i, _)| mask | (1 << i));
        tokens.clear();
        tokens.push(dialect.id() as u64);
        tokens.push(caps);
        Self {
            tokens,
            values: Vec::new(),
            refs: Vec::new(),
            recording,
            saw_dsl: false,
            run_time_text: false,
        }
    }

    fn push(&mut self, token: u64) {
        self.tokens.push(token);
    }

    fn len(&mut self, n: usize) {
        self.push(n as u64);
    }

    /// A static string, by address and length: equal tokens mean the same
    /// string (identical text at two addresses only costs a duplicate entry).
    fn text(&mut self, s: &'static str) {
        self.push(s.as_ptr() as u64);
        self.len(s.len());
    }

    fn param(&mut self, v: &'a Value) {
        self.push(tag::PARAM);
        if self.recording {
            self.refs.push(v);
        } else {
            self.values.push(v.clone());
        }
    }

    /// A slot, which a statement rendered through the cache has no value
    /// for: rendering it fails, and errors aren't cached.
    fn slot(&mut self, slot: Slot) {
        self.push(tag::SLOT);
        self.push(u64::from(slot.0));
    }

    /// Never cached (see the module docs); a tag keeps this total.
    pub(super) fn statement(&mut self, statement: &'a Statement) {
        match statement {
            Statement::Select(s) => {
                self.push(tag::SELECT);
                self.select(s);
            }
            Statement::Exists(s) => {
                self.push(tag::EXISTS);
                self.select(s);
            }
            Statement::Count(s) => {
                self.push(tag::COUNT);
                self.select(s);
            }
            Statement::Insert(i) => {
                self.push(tag::INSERT);
                self.table(i.table);
                self.len(i.columns.len());
                for c in &i.columns {
                    self.text(c);
                }

                self.len(i.rows.len());
                for row in &i.rows {
                    self.exprs(row);
                }

                self.conflict(i.on_conflict.as_ref(), i.sole_key());

                match &i.returning {
                    None => self.push(tag::NONE),
                    Some(cols) => {
                        self.push(tag::SOME);
                        self.columns(cols);
                    }
                }
            }
            Statement::Update(u) => {
                self.push(tag::UPDATE);
                self.table(u.table);
                self.len(u.set.len());
                for (column, value) in &u.set {
                    self.text(column);
                    self.expr(value);
                }

                self.opt_expr(u.filter.as_ref());
            }
            Statement::Delete(d) => {
                self.push(tag::DELETE);
                self.table(d.table);
                self.opt_expr(d.filter.as_ref());
            }
            Statement::Raw(raw) => {
                self.push(tag::RAW);
                self.len(raw.parts.len());
                for part in &raw.parts {
                    match part {
                        RawPart::Sql(s) => {
                            self.push(tag::RAW_SQL);
                            self.text(s);
                        }
                        RawPart::Ident(_) | RawPart::Unchecked(_) => {
                            self.run_time_text = true;
                            self.push(tag::RAW_RUN_TIME);
                        }
                        RawPart::Value(v) => self.param(v),
                        RawPart::Param(slot) => self.slot(*slot),
                    }
                }
            }
            Statement::ApplySecurity(_) => self.push(tag::SECURITY),
            Statement::Lock(_) => self.push(tag::LOCK),
        }
    }

    /// Every part of the clause changes the SQL, or whether it renders at all
    /// (`sole_key`, the insert's, on MySQL), so every part is a token.
    fn conflict(&mut self, conflict: Option<&'a OnConflict>, sole_key: bool) {
        let Some(conflict) = conflict else {
            self.push(tag::NONE);

            return;
        };

        self.push(tag::CONFLICT);
        match &conflict.target {
            ConflictTarget::Columns(columns) => {
                self.push(tag::CONFLICT_COLUMNS);
                self.len(columns.len());
                for c in columns {
                    self.text(c);
                }
            }
            ConflictTarget::Constraint(name) => {
                self.push(tag::CONFLICT_CONSTRAINT);
                self.text(name);
            }
        }

        match &conflict.action {
            ConflictAction::Nothing => self.push(tag::DO_NOTHING),
            ConflictAction::Update(set) => {
                self.push(tag::DO_UPDATE);
                self.len(set.len());
                for (column, value) in set {
                    self.text(column);
                    self.expr(value);
                }
            }
        }

        self.push(u64::from(sole_key));
        self.push(match conflict.report {
            ConflictReport::Count => 0,
            ConflictReport::Written => 1,
            ConflictReport::Outcome => 2,
            _ => 3,
        });
    }

    fn select(&mut self, s: &'a Select) {
        match &s.from {
            FromClause::Table(t) => self.table(*t),
            FromClause::Join { base, joins } => {
                self.push(tag::JOIN);
                self.table(*base);
                self.len(joins.len());
                for join in joins {
                    self.push(join.kind as u64);
                    self.table(join.table);
                    self.expr(&join.on);
                }
            }
        }

        self.exprs(&s.projection);
        self.opt_expr(s.filter.as_ref());
        self.exprs(&s.group_by);
        self.opt_expr(s.having.as_ref());
        self.len(s.order_by.len());
        for OrderBy { expr, direction } in &s.order_by {
            self.push(*direction as u64);
            self.expr(expr);
        }

        self.opt_expr(s.limit.as_ref());
        self.opt_expr(s.offset.as_ref());
    }

    fn table(&mut self, t: TableRef) {
        match t.schema {
            None => self.push(tag::NONE),
            Some(schema) => {
                self.push(tag::SOME);
                self.text(schema);
            }
        }

        self.text(t.name);
    }

    fn column(&mut self, c: ColumnRef) {
        self.push(u64::from(c.source.0) | (u64::from(c.depth) << 16));
        self.text(c.name);
    }

    fn columns(&mut self, cols: &[ColumnRef]) {
        self.len(cols.len());
        for c in cols {
            self.column(*c);
        }
    }

    fn opt_expr(&mut self, e: Option<&'a ExprNode>) {
        match e {
            None => self.push(tag::NONE),
            Some(e) => {
                self.push(tag::SOME);
                self.expr(e);
            }
        }
    }

    fn exprs(&mut self, list: &'a [ExprNode]) {
        self.len(list.len());
        for e in list {
            self.expr(e);
        }
    }

    /// The caller lowers DSL calls and shapes again; the tokens still
    /// keep this shape distinct.
    fn expr(&mut self, node: &'a ExprNode) {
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
            ExprNode::Cast(e, ty) => {
                self.push(tag::CAST);
                self.push(*ty as u64);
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
                self.push(aggregate.ty as u64);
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
