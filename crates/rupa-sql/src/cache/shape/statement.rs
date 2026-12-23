//! The walk over a statement: its clauses in order.

use rupa_core::ir::{
    ConflictAction, ConflictReport, ConflictTarget, FromClause, OnConflict, OrderBy, RawPart,
    Select, Statement,
};

use super::Shape;
use crate::cache::tag;

impl<'a, 'b> Shape<'a, 'b> {
    /// Never cached (see the module docs); a tag keeps this total.
    pub(in crate::cache) fn statement(&mut self, statement: &'a Statement) {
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
}
