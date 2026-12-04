//! What compile time knows of what `#[query]` declares: the relation a
//! join follows, found among its sources' foreign keys.

use super::shape::{JoinShape, On, SourceColumn, same};
use crate::column::ColumnMeta;
use crate::cursor::SourceKeys;
use crate::ir::TableRef;
use crate::join::Rel;

/// A declared relation: `columns` of `holder` reference `keys` of
/// `target`. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct RelationEdge {
    holder: TableRef,
    columns: &'static [&'static str],
    target: TableRef,
    keys: &'static [&'static str],
}

impl RelationEdge {
    /// `columns` of `holder` referencing `keys` of `target`.
    pub const fn new(
        holder: TableRef,
        columns: &'static [&'static str],
        target: TableRef,
        keys: &'static [&'static str],
    ) -> Self {
        Self {
            holder,
            columns,
            target,
            keys,
        }
    }
}

/// The relation a marker type of `#[column(references = ..)]` or
/// `#[entity(foreign_key(..))]` stands for. Generated code's; not public
/// API.
#[doc(hidden)]
pub trait RelationKey {
    /// The relation.
    const EDGE: RelationEdge;
}

impl JoinShape<'static> {
    /// The join of source `n` of `sources` on the one declared relation
    /// between it and an earlier source, found among their foreign keys;
    /// unknown unless there is exactly one.
    pub const fn declared(sources: &[SourceKeys], n: usize, left: bool) -> Self {
        let mut found = Self::unknown(left);
        let mut count = 0;
        let mut s = 0;

        while s < n && n < sources.len() {
            count += references(&sources[n], n, &sources[s], s, left, &mut found);
            count += references(&sources[s], s, &sources[n], n, left, &mut found);
            s += 1;
        }

        if count == 1 {
            found
        } else {
            Self::unknown(left)
        }
    }

    /// The join of source `n` of `sources` through relation `R`, onto the
    /// one earlier source it fits; unknown unless there is exactly one.
    pub const fn via<R: RelationKey>(
        sources: &[SourceKeys],
        n: usize,
        left: bool,
        _: Rel<R>,
    ) -> Self {
        let edge = R::EDGE;
        let mut found = Self::unknown(left);
        let mut count = 0;
        let mut s = 0;

        while s < n && n < sources.len() {
            let (new, earlier) = (sources[n].table, sources[s].table);

            if same_table(new, edge.holder) && same_table(earlier, edge.target) {
                found = relation(left, n, edge.columns, s, edge.keys);
                count += 1;
            }

            if same_table(earlier, edge.holder) && same_table(new, edge.target) {
                found = relation(left, s, edge.columns, n, edge.keys);
                count += 1;
            }

            s += 1;
        }

        if count == 1 {
            found
        } else {
            Self::unknown(left)
        }
    }
}

/// How many foreign keys of `holder`, source `h`, reference the table of
/// `target`, source `t`; the last of them is written to `found`.
const fn references(
    holder: &SourceKeys,
    h: usize,
    target: &SourceKeys,
    t: usize,
    left: bool,
    found: &mut JoinShape<'static>,
) -> usize {
    let columns: &'static [ColumnMeta] = holder.columns;
    let mut count = 0;
    let mut c = 0;

    while c < columns.len() {
        if let Some(reference) = &columns[c].references
            && same_table(reference.table, target.table)
        {
            let name = core::slice::from_ref(&columns[c].name);

            *found = relation(left, h, name, t, reference.columns);
            count += 1;
        }

        c += 1;
    }

    let mut k = 0;

    while k < holder.references.len() {
        let key = holder.references[k];

        if same_table(key.references.table, target.table) {
            *found = relation(left, h, key.columns, t, key.references.columns);
            count += 1;
        }

        k += 1;
    }

    count
}

const fn relation(
    left: bool,
    holder: usize,
    columns: &'static [&'static str],
    target: usize,
    keys: &'static [&'static str],
) -> JoinShape<'static> {
    JoinShape {
        left,
        on: On::Relation {
            holder: holder as u16,
            columns,
            target: target as u16,
            keys,
        },
    }
}

const fn same_table(a: TableRef, b: TableRef) -> bool {
    let schema = match (a.schema, b.schema) {
        (None, None) => true,
        (Some(a), Some(b)) => same(a, b),
        _ => false,
    };

    schema && same(a.name, b.name)
}

/// A sort key of a `#[query]` cursor page: a column it names, or an
/// aggregate it calls. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum GroupKey<'a> {
    /// A column of a source.
    Column(SourceColumn<'a>),
    /// An aggregate, which fixes no column.
    Aggregate,
}

impl<'a> GroupKey<'a> {
    /// The column the key fixes; `None` for an aggregate.
    pub(super) const fn column(&self) -> Option<SourceColumn<'a>> {
        match *self {
            GroupKey::Column(column) => Some(column),
            GroupKey::Aggregate => None,
        }
    }
}
