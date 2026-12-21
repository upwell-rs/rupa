//! The run-time source check: no statement names a column of a table it
//! does not read.

use super::correlation::nested_columns;
use super::grouping::no_aggregate_in_write;
use super::{
    ColumnRef, ConflictAction, ExprNode, FromClause, Insert, OnConflict, Select, SourceId,
    Statement, TableRef,
};
use crate::error::SourceError;

#[cfg(test)]
mod tests;

impl Statement {
    /// Refuses a column whose recorded table is not the table of the row
    /// source it names, the same way for every backend: rendered, it would
    /// name a same-named column of the wrong table (`select::<User>()
    /// .filter(Post::ID.eq(5))` matching `users.id`).
    ///
    /// Every expression is checked: a select's projection, join conditions,
    /// filter, ordering and paging; the values, conflict assignments and
    /// `RETURNING` list of an insert; an update's assignments and filter; a
    /// delete's filter. An insert, update or delete has one source, its
    /// target table. A join's sources are its base table and each joined
    /// table, so a column taken through a source handle
    /// ([`Src::col`](crate::join::Src::col)) passes, while a plain handle of
    /// a joined entity names the first source and is refused.
    ///
    /// A column that records no table (the builders' own columns,
    /// [`ColumnRef::new`] by hand) is taken to belong to its source and
    /// passes; so does a column naming a source the statement lacks, which
    /// rendering and evaluation refuse themselves. `excluded(..)` names a
    /// column of the insert's own row and records no table. Raw SQL,
    /// security and lock statements name no columns of the IR and pass.
    ///
    /// Aggregates are checked in the same walk: none in a condition on rows
    /// (`WHERE`, `ON`), a `GROUP BY` key, paging, another aggregate or a
    /// write ([`SourceError::MisplacedAggregate`]), and a grouped select
    /// ([`Select::is_grouped`]) reads a column only through a `GROUP BY` key
    /// or an aggregate ([`SourceError::UngroupedColumn`]).
    ///
    /// A subquery is checked against its own sources, and a column of an
    /// enclosing statement ([`ColumnRef::depth`]) against that statement's:
    /// one naming a source of another table is refused the same way
    /// ([`SourceError::ForeignColumn`]), one with no such statement
    /// ([`SourceError::NoEnclosingStatement`]), and one reading an insert
    /// ([`SourceError::InsertCorrelation`]).
    ///
    /// Allocates nothing unless it fails.
    pub fn check_sources(&self) -> Result<(), SourceError> {
        self.check_level(0)
    }

    /// [`check_sources`](Self::check_sources) of a statement nested `level`
    /// statements deep.
    fn check_level(&self, level: u8) -> Result<(), SourceError> {
        match self {
            Statement::Select(select) | Statement::Exists(select) | Statement::Count(select) => {
                select.check_sources(level)
            }
            Statement::Insert(insert) => insert.check_sources(level),
            Statement::Update(update) => {
                let sources = Sources::new(Kind::Target(&update.table), level);

                no_aggregate_in_write(update.set.iter().map(|(_, value)| value))?;
                no_aggregate_in_write(&update.filter)?;
                for (_, value) in &update.set {
                    sources.expr(value)?;
                }

                sources.optional(update.filter.as_ref())
            }
            Statement::Delete(delete) => {
                no_aggregate_in_write(&delete.filter)?;
                Sources::new(Kind::Target(&delete.table), level).optional(delete.filter.as_ref())
            }
            Statement::Raw(_) | Statement::ApplySecurity(_) | Statement::Lock(_) => Ok(()),
        }
    }
}

impl Select {
    fn check_sources(&self, level: u8) -> Result<(), SourceError> {
        let sources = Sources::new(Kind::From(&self.from), level);

        for node in &self.projection {
            sources.expr(node)?;
        }

        if let FromClause::Join { joins, .. } = &self.from {
            for join in joins {
                sources.expr(&join.on)?;
            }
        }

        sources.optional(self.filter.as_ref())?;

        for key in &self.group_by {
            sources.expr(key)?;
        }

        sources.optional(self.having.as_ref())?;
        for order in &self.order_by {
            sources.expr(&order.expr)?;
        }

        sources.optional(self.limit.as_ref())?;
        sources.optional(self.offset.as_ref())?;
        self.check_grouping()
    }
}

impl Insert {
    fn check_sources(&self, level: u8) -> Result<(), SourceError> {
        let sources = Sources::new(Kind::Insert(&self.table), level);

        no_aggregate_in_write(self.rows.iter().flatten())?;
        if let Some(OnConflict {
            action: ConflictAction::Update(set),
            ..
        }) = &self.on_conflict
        {
            no_aggregate_in_write(set.iter().map(|(_, value)| value))?;
        }

        for value in self.rows.iter().flatten() {
            sources.expr(value)?;
        }

        if let Some(OnConflict {
            action: ConflictAction::Update(set),
            ..
        }) = &self.on_conflict
        {
            for (_, value) in set {
                sources.expr(value)?;
            }
        }

        for column in self.returning.iter().flatten() {
            sources.column(*column)?;
        }

        Ok(())
    }
}

/// The row sources of one statement, borrowed from it, and how deep it is
/// nested.
#[derive(Clone, Copy)]
struct Sources<'statement> {
    kind: Kind<'statement>,
    level: u8,
}

/// The kind of statement whose row sources [`Sources`] holds.
#[derive(Clone, Copy)]
enum Kind<'statement> {
    /// The target table of an update or delete: source 0.
    Target(&'statement TableRef),
    /// The target table of an insert: source 0, which a subquery cannot
    /// read.
    Insert(&'statement TableRef),
    /// A select's sources.
    From(&'statement FromClause),
}

impl<'statement> Sources<'statement> {
    fn new(kind: Kind<'statement>, level: u8) -> Self {
        Self { kind, level }
    }

    fn table(self, id: SourceId) -> Option<TableRef> {
        match self.kind {
            Kind::Target(table) | Kind::Insert(table) => (id.0 == 0).then_some(*table),
            Kind::From(from) => from.source(id),
        }
    }

    /// Every source's table, in order; built only for the error.
    fn tables(self) -> Box<[TableRef]> {
        match self.kind {
            Kind::Target(table) | Kind::Insert(table) => Box::new([*table]),
            Kind::From(FromClause::Table(table)) => Box::new([*table]),
            Kind::From(FromClause::Join { base, joins }) => std::iter::once(*base)
                .chain(joins.iter().map(|join| join.table))
                .collect(),
        }
    }

    /// Checks a column of this statement's own: one reading a statement
    /// further out is checked by that statement
    /// ([`nested`](Self::nested)), or refused when there is none.
    fn own(self, column: ColumnRef) -> Result<(), SourceError> {
        match column.depth {
            0 => self.column(column),
            depth if depth > self.level => Err(SourceError::NoEnclosingStatement {
                column: column.name,
                depth,
            }),
            _ => Ok(()),
        }
    }

    /// Checks the columns of `query`, a subquery's statement, that read
    /// this statement: against this statement's sources.
    fn nested(self, query: &Statement) -> Result<(), SourceError> {
        query.try_exprs(|node| {
            nested_columns(node, 1, &mut |column, level| {
                if column.depth != level {
                    return Ok(());
                }

                match self.kind {
                    Kind::Insert(_) => Err(SourceError::InsertCorrelation {
                        column: column.name,
                    }),
                    Kind::Target(_) | Kind::From(_) => self.column(column),
                }
            })
        })
    }

    fn column(self, column: ColumnRef) -> Result<(), SourceError> {
        let Some(table) = column.table else {
            return Ok(());
        };

        match self.table(column.source) {
            Some(source) if source != table => Err(SourceError::ForeignColumn {
                column: column.name,
                table,
                row_source: column.source,
                sources: self.tables(),
            }),
            Some(_) | None => Ok(()),
        }
    }

    fn optional(self, node: Option<&ExprNode>) -> Result<(), SourceError> {
        node.map_or(Ok(()), |node| self.expr(node))
    }

    fn expr(self, node: &ExprNode) -> Result<(), SourceError> {
        match node {
            ExprNode::Column(column) | ExprNode::JsonPath { column, .. } => self.own(*column),
            ExprNode::Param(_)
            | ExprNode::Value(_)
            | ExprNode::Const(_)
            | ExprNode::Excluded(_) => Ok(()),
            ExprNode::Unary(_, inner)
            | ExprNode::OfType(inner, _)
            | ExprNode::Cast(inner, _)
            | ExprNode::VarCharCast(inner, _) => self.expr(inner),
            ExprNode::Binary(_, left, right) | ExprNode::RawOp(_, left, right) => {
                self.expr(left)?;
                self.expr(right)
            }
            ExprNode::In { expr, list, .. } => {
                self.expr(expr)?;
                list.iter().try_for_each(|item| self.expr(item))
            }
            ExprNode::RowCompare { left, right, .. } => left
                .iter()
                .chain(right)
                .try_for_each(|item| self.expr(item)),
            ExprNode::RowIn { left, rows } => left
                .iter()
                .chain(rows.iter().flatten())
                .try_for_each(|item| self.expr(item)),
            ExprNode::Call(_, args) => args.iter().try_for_each(|arg| self.expr(arg)),
            ExprNode::Dsl(call) => call.args.iter().try_for_each(|arg| self.expr(arg)),
            ExprNode::Aggregate(aggregate) => self.optional(aggregate.arg.expr()),
            ExprNode::Subquery(subquery) => {
                self.optional(subquery.kind().tested())?;
                self.nested(subquery.query())?;
                subquery.query().check_level(self.level.saturating_add(1))
            }
        }
    }
}
