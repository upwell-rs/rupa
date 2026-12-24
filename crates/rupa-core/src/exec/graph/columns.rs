//! Columns with the values a statement of a graph gives them.

use crate::builder::columns_equal;
use crate::ir::{ExprNode, FromClause, Select, TableRef};
use crate::value::ValueRef;

use super::keys::{Input, Link};
use super::op::{Step, resolve};

/// Columns with the value each is set or compared to.
pub(super) type Columns = Vec<(&'static str, Input)>;

/// `columns` with their values, for a statement.
pub(super) fn resolve_all(columns: Columns, earlier: &[Step]) -> Vec<(&'static str, ExprNode)> {
    columns
        .into_iter()
        .map(|(column, value)| (column, ExprNode::Value(resolve(value, earlier))))
        .collect()
}

/// Each column of `filter` equal to its value.
pub(super) fn all_equal(filter: Vec<(&'static str, ExprNode)>) -> ExprNode {
    let (columns, values): (Vec<_>, Vec<_>) = filter.into_iter().unzip();

    columns_equal(&columns, &[], values.into_iter())
}

/// `values` without the columns `links` supplies.
pub(super) fn unlinked<'v>(
    values: impl IntoIterator<Item = (&'static str, ValueRef<'v>)>,
    links: &[Link],
) -> Columns {
    values
        .into_iter()
        .filter(|(column, _)| !is_linked(links, column))
        .map(|(column, value)| (column, Input::Value(value.into_value())))
        .collect()
}

/// The columns `links` supplies.
pub(super) fn linked(links: &[Link]) -> impl Iterator<Item = (&'static str, Input)> {
    links.iter().map(|link| (link.column, link.value.clone()))
}

/// Whether `links` supplies `column`.
pub(super) fn is_linked(links: &[Link], column: &str) -> bool {
    links.iter().any(|link| link.column == column)
}

/// Reads `projection` of the rows of `table` that `filter` finds.
pub(super) fn select_from(
    table: TableRef,
    projection: Vec<ExprNode>,
    filter: Option<ExprNode>,
) -> Select {
    Select {
        from: FromClause::Table(table),
        projection,
        filter,
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    }
}
