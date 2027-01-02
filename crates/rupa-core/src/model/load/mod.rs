//! `#[loaded]` fields: a model's to-many (`Vec<C>`) and reverse to-one
//! (`Option<C>`) relations, each read with one more statement per nesting
//! level after the rows that hold them.
//!
//! The rows' query projects each loaded field's parent-side link columns
//! after the model's own, and records their values as it decodes. Then
//! every field, in declaration order, selects its children with
//! `link IN (..)` over the distinct parent keys (a row-value `IN` for a
//! composite key), in chunks that stay under every dialect's parameter
//! limit. The children come back ordered by link, then by the field's
//! `order_by`, then by their own key; their own `#[loaded]` fields load
//! next, before they are handed to their parents.

mod field;
mod key;
mod level;
#[cfg(test)]
mod tests;

use crate::column::column_named;
use crate::entity::Relation;
use crate::error::ResultError;
use crate::ir::{BinOp, ColumnRef, ExprNode, Select, SourceId, Statement};
use crate::join::{Fwd, JoinTo, Rel};
use crate::query::Query;
use crate::value::SqlType;

use super::traits::Part;

pub(crate) use field::{chunk_len, params};
pub(crate) use key::{Key, one_of, same_key};
pub(crate) use level::{Chain, Hook, StreamLoads};
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) use level::{RowsOrPage, read_link};

pub use level::{BatchLoads, Level};

/// The source the child is in an `on` condition [`link`] reads.
const CHILD: SourceId = SourceId(1);

/// A `#[loaded]` field that can't load.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LoadError {
    /// The rows were streamed through a cursor that can't run the
    /// statements loading their `#[loaded]` fields beside its rows
    /// ([`RowCursor::run_beside`](crate::row::RowCursor::run_beside)): a
    /// third-party driver's that doesn't implement it. Every driver rupa
    /// ships can.
    #[error(
        "this driver's cursor can't run the statements loading `#[loaded]` fields; read the rows with `all`"
    )]
    Beside,
    /// The rows were decoded with [`Query::decode`], which runs no other
    /// statement: run the query with `execute`, or finish it with
    /// [`Query::finish`].
    #[error("loading `#[loaded]` fields needs more statements; run the query with `execute`")]
    Unloaded,
    /// An `Option` field found more than one child for a parent.
    #[error("a `#[loaded]` `Option` field found more than one row for one parent")]
    TooManyChildren,
}

/// One `#[loaded]` field of the model `P`, as `#[derive(Model)]` declares
/// it in [`Part::LOADS`]. Generated code's; not public API.
#[doc(hidden)]
pub trait LoadField<P>: Sync {
    /// The relation's columns, paired: the parent's first, the child's
    /// second.
    fn link(&self) -> Vec<(&'static str, &'static str)>;

    /// The select of the children of every parent, with the field's filter.
    fn children(&self) -> Select;

    /// Starts loading the field of `parents` parents, whose link values
    /// are `keys`; `None` when no parent has a key to load.
    fn begin(&'static self, keys: Keys<'_>) -> Result<Option<Box<dyn Level<P>>>, ResultError>;
}

/// The link values of a model's rows, as the rows' query recorded them:
/// one run of `stride` values per row, of which a field reads `len` from
/// `offset` on; and how many parameters one statement may bind.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct Keys<'a> {
    values: &'a [crate::value::Value],
    stride: usize,
    offset: usize,
    len: usize,
    max_params: usize,
}

impl<'a> Keys<'a> {
    /// The number of rows.
    fn rows(&self) -> usize {
        self.values.len().checked_div(self.stride).unwrap_or(0)
    }

    /// Row `row`'s key.
    fn of(&self, row: usize) -> &'a [crate::value::Value] {
        let at = row * self.stride + self.offset;

        &self.values[at..at + self.len]
    }
}

/// A `#[loaded]` field of `P` holding `C` rows: the relation that links
/// them, the select of the children, how many each parent keeps and where
/// they go. Generated code's; not public API.
#[doc(hidden)]
pub struct Loaded<P, C> {
    link: fn() -> ExprNode,
    select: fn() -> Query<Vec<C>>,
    limit: Option<u64>,
    place: fn(&mut P, Vec<C>) -> Result<(), ResultError>,
}

impl<P, C> Loaded<P, C> {
    /// The field linked by the `on` condition `link` returns (the child as
    /// source 1, the parent as source 0), whose children `select` reads,
    /// at most `limit` of them per parent, given to a parent by `place`.
    pub const fn new(
        link: fn() -> ExprNode,
        select: fn() -> Query<Vec<C>>,
        limit: Option<u64>,
        place: fn(&mut P, Vec<C>) -> Result<(), ResultError>,
    ) -> Self {
        Self {
            link,
            select,
            limit,
            place,
        }
    }
}

impl<P, C> LoadField<P> for Loaded<P, C>
where
    P: 'static,
    C: Part + Send,
{
    fn link(&self) -> Vec<(&'static str, &'static str)> {
        let mut pairs = Vec::new();

        link_pairs(&(self.link)(), &mut pairs);

        pairs
    }

    fn children(&self) -> Select {
        child_select((self.select)()).0
    }

    fn begin(&'static self, keys: Keys<'_>) -> Result<Option<Box<dyn Level<P>>>, ResultError> {
        let level = field::Field::begin(self, keys)?;

        Ok(level.map(|level| Box::new(level) as Box<dyn Level<P>>))
    }
}

/// The `on` condition of the declared relation by which `C` rows belong
/// to a `P` row: `C` holds the reference. Generated code's; not public
/// API.
#[doc(hidden)]
pub fn link<C, P, R>() -> ExprNode
where
    C: JoinTo<P, Fwd, R>,
{
    C::on(CHILD, SourceId(0))
}

/// [`link`] through the relation `rel` names. Generated code's; not
/// public API.
#[doc(hidden)]
pub fn link_via<C, P, R>(rel: Rel<R>) -> ExprNode
where
    C: JoinTo<P, Fwd, R>,
{
    let _ = rel;

    C::on(CHILD, SourceId(0))
}

/// The children of a reverse to-one `#[loaded]` field: none or one.
/// Generated code's; not public API.
#[doc(hidden)]
pub fn one_child<C>(children: Vec<C>) -> Result<Option<C>, ResultError> {
    let mut children = children.into_iter();
    let first = children.next();

    match children.next() {
        Some(_) => Err(LoadError::TooManyChildren.into()),
        None => Ok(first),
    }
}

/// The pairs of columns an `on` condition of a declared relation equates,
/// the parent's first.
fn link_pairs(on: &ExprNode, out: &mut Vec<(&'static str, &'static str)>) {
    let ExprNode::Binary(op, left, right) = on else {
        panic!("a declared relation joins on column equalities");
    };

    match (op, unmarked(left), unmarked(right)) {
        (BinOp::And, _, _) => {
            link_pairs(left, out);
            link_pairs(right, out);
        }
        (BinOp::Eq, ExprNode::Column(a), ExprNode::Column(b)) if a.source == CHILD => {
            out.push((b.name, a.name));
        }
        (BinOp::Eq, ExprNode::Column(a), ExprNode::Column(b)) => out.push((a.name, b.name)),
        _ => panic!("a declared relation joins on column equalities"),
    }
}

/// `node` without the marks of the type of one's own it is compared as.
fn unmarked(node: &ExprNode) -> &ExprNode {
    match node {
        ExprNode::OfType(inner, _) => unmarked(inner),
        _ => node,
    }
}

/// The type of `R`'s column `name`.
pub(super) fn column_type<R: Relation>(name: &str) -> SqlType {
    column_named(R::COLUMNS, name)
        .map(|column| column.sql_type)
        .expect("a declared relation's columns are columns of its tables")
}

/// Projects the parent-side link columns of `M`'s `#[loaded]` fields after
/// what `select` projects (grouping by them too when it is grouped), and
/// returns where they start; `None` when `M` has no `#[loaded]` field.
pub(crate) fn prepare<M: Part>(select: &mut Select) -> Option<usize> {
    if M::LOADS.is_empty() {
        return None;
    }

    let at = select.projection.len();

    for field in M::LOADS {
        for (parent, _) in field.link() {
            let column = ExprNode::Column(ColumnRef::of(SourceId(0), parent));

            if !select.group_by.is_empty() {
                select.group_by.push(column.clone());
            }

            select.projection.push(column);
        }
    }

    Some(at)
}

/// The types of the link columns [`prepare`] projects for `M`.
fn link_types<M: Part>() -> Vec<SqlType> {
    M::LOADS
        .iter()
        .flat_map(|field| field.link())
        .map(|(parent, _)| column_type::<M::Base>(parent))
        .collect()
}

/// The select of a loaded field's children: what `#[derive(Model)]`
/// builds for it as for a `#[query]`.
fn child_select<C>(query: Query<Vec<C>>) -> (Select, Option<usize>) {
    let at = query.loads().map(|hook| hook.at());
    let Statement::Select(select) = query.into_statement() else {
        unreachable!("a model's rows are read with a select");
    };

    (select, at)
}
