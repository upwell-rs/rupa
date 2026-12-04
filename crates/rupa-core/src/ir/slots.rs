//! Parameter slots of a statement: binding values to them, and the number a
//! statement takes.

use std::convert::Infallible;

use super::{ConflictAction, ExprNode, FromClause, OnConflict, RawPart, Select, Slot, Statement};
use crate::value::{Value, ValueRef};

#[cfg(test)]
mod tests;

/// A slot of a statement with no value to bind to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("parameter slot {} has no value bound to it; {bound} were given", .slot.0)]
pub struct UnboundSlot {
    /// The slot.
    pub slot: Slot,
    /// The number of values given.
    pub bound: usize,
}

impl Statement {
    /// The number of values the statement's slots take: one past its highest
    /// [`ExprNode::Param`] slot, `0` with none.
    pub fn slot_count(&self) -> usize {
        let mut count = 0;

        self.visit(&mut |node| {
            if let Some(slot) = node.slot() {
                count = count.max(slot.index() + 1);
            }
        });

        count
    }

    /// The statement with `values` bound to its slots: each
    /// [`ExprNode::Param`] slot `n` becomes the [`ExprNode::Value`] of
    /// `values[n]`, so the statement runs where slots aren't bound
    /// separately.
    pub fn bind_slots(&self, values: &[ValueRef<'_>]) -> Result<Statement, UnboundSlot> {
        let mut statement = self.clone();
        let mut unbound = None;
        let mut value = |slot: Slot| match values.get(slot.index()) {
            Some(value) => Some(value.to_value()),
            None => {
                unbound.get_or_insert(UnboundSlot {
                    slot,
                    bound: values.len(),
                });

                None
            }
        };

        statement.visit_mut(&mut |node| match node {
            Node::Expr(node) => {
                if let ExprNode::Param(slot) = node
                    && let Some(value) = value(*slot)
                {
                    *node = ExprNode::Value(value);
                }
            }
            Node::Raw(part) => {
                if let RawPart::Param(slot) = part
                    && let Some(value) = value(*slot)
                {
                    *part = RawPart::Value(value);
                }
            }
        });

        match unbound {
            None => Ok(statement),
            Some(error) => Err(error),
        }
    }

    /// Calls `f` with every expression node and raw part, nested ones too.
    fn visit(&self, f: &mut impl FnMut(Leaf<'_>)) {
        fn expr(node: &ExprNode, f: &mut impl FnMut(Leaf<'_>)) {
            f(Leaf::Expr(node));

            let Ok(()) = node.try_children(|child| {
                expr(child, f);

                Ok::<(), Infallible>(())
            });
        }

        let mut each = |node: &ExprNode| expr(node, f);

        match self {
            Statement::Select(s) | Statement::Exists(s) | Statement::Count(s) => {
                select_nodes(s, &mut each);
            }
            Statement::Insert(insert) => {
                insert.rows.iter().flatten().for_each(&mut each);

                if let Some(OnConflict {
                    action: ConflictAction::Update(set),
                    ..
                }) = &insert.on_conflict
                {
                    set.iter().for_each(|(_, value)| each(value));
                }
            }
            Statement::Update(update) => {
                update.set.iter().for_each(|(_, value)| each(value));
                update.filter.iter().for_each(&mut each);
            }
            Statement::Delete(delete) => delete.filter.iter().for_each(&mut each),
            Statement::Raw(raw) => raw.parts.iter().for_each(|part| f(Leaf::Raw(part))),
            Statement::ApplySecurity(_) | Statement::Lock(_) => {}
        }
    }

    /// [`visit`](Self::visit), mutably.
    fn visit_mut(&mut self, f: &mut impl FnMut(Node<'_>)) {
        fn expr(node: &mut ExprNode, f: &mut impl FnMut(Node<'_>)) {
            f(Node::Expr(node));
            node.children_mut(|child| expr(child, f));
        }

        let mut each = |node: &mut ExprNode| expr(node, f);

        match self {
            Statement::Select(s) | Statement::Exists(s) | Statement::Count(s) => {
                select_nodes_mut(s, &mut each);
            }
            Statement::Insert(insert) => {
                insert.rows.iter_mut().flatten().for_each(&mut each);

                if let Some(OnConflict {
                    action: ConflictAction::Update(set),
                    ..
                }) = &mut insert.on_conflict
                {
                    set.iter_mut().for_each(|(_, value)| each(value));
                }
            }
            Statement::Update(update) => {
                update.set.iter_mut().for_each(|(_, value)| each(value));
                update.filter.iter_mut().for_each(&mut each);
            }
            Statement::Delete(delete) => delete.filter.iter_mut().for_each(&mut each),
            Statement::Raw(raw) => raw.parts.iter_mut().for_each(|part| f(Node::Raw(part))),
            Statement::ApplySecurity(_) | Statement::Lock(_) => {}
        }
    }
}

impl ExprNode {
    /// The slot, if this is a [`ExprNode::Param`].
    fn slot(&self) -> Option<Slot> {
        match self {
            ExprNode::Param(slot) => Some(*slot),
            _ => None,
        }
    }
}

impl Leaf<'_> {
    /// The slot, if this is a slot.
    fn slot(&self) -> Option<Slot> {
        match self {
            Leaf::Expr(node) => node.slot(),
            Leaf::Raw(RawPart::Param(slot)) => Some(*slot),
            Leaf::Raw(_) => None,
        }
    }
}

/// A node of a statement, for [`Statement::visit`].
enum Leaf<'a> {
    Expr(&'a ExprNode),
    Raw(&'a RawPart),
}

/// A node of a statement, for [`Statement::visit_mut`].
enum Node<'a> {
    Expr(&'a mut ExprNode),
    Raw(&'a mut RawPart),
}

/// Every top-level expression of `select`.
fn select_nodes(select: &Select, each: &mut impl FnMut(&ExprNode)) {
    select.projection.iter().for_each(&mut *each);

    if let FromClause::Join { joins, .. } = &select.from {
        joins.iter().for_each(|join| each(&join.on));
    }

    select.filter.iter().for_each(&mut *each);
    select.group_by.iter().for_each(&mut *each);
    select.having.iter().for_each(&mut *each);
    select.order_by.iter().for_each(|order| each(&order.expr));
    select.limit.iter().for_each(&mut *each);
    select.offset.iter().for_each(each);
}

/// [`select_nodes`], mutably.
fn select_nodes_mut(select: &mut Select, each: &mut impl FnMut(&mut ExprNode)) {
    select.projection.iter_mut().for_each(&mut *each);

    if let FromClause::Join { joins, .. } = &mut select.from {
        joins.iter_mut().for_each(|join| each(&mut join.on));
    }

    select.filter.iter_mut().for_each(&mut *each);
    select.group_by.iter_mut().for_each(&mut *each);
    select.having.iter_mut().for_each(&mut *each);
    select
        .order_by
        .iter_mut()
        .for_each(|order| each(&mut order.expr));
    select.limit.iter_mut().for_each(&mut *each);
    select.offset.iter_mut().for_each(each);
}

/// A value bound to a slot when a statement is rendered once for many calls:
/// the call's value for a slot, or a value of the statement itself (a
/// constant, or a value written in the statement).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Binding {
    /// The call's value for this slot.
    Slot(Slot),
    /// A value of the statement.
    Value(Value),
}

impl Binding {
    /// The value bound for a call with `values`, borrowed from them or
    /// from the statement.
    pub fn bind<'a>(&'a self, values: &'a [ValueRef<'_>]) -> Result<ValueRef<'a>, UnboundSlot> {
        match self {
            Binding::Slot(slot) => {
                values
                    .get(slot.index())
                    .map(ValueRef::reborrow)
                    .ok_or(UnboundSlot {
                        slot: *slot,
                        bound: values.len(),
                    })
            }
            Binding::Value(value) => Ok(value.as_value_ref()),
        }
    }
}
