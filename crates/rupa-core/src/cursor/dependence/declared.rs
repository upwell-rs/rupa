//! What compile time knows of what `#[query]` declares: the relation a
//! join follows, found among its sources' foreign keys, and the grouping
//! keys of a `#[derive(Aggregate)]` struct.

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

/// A field of a `#[derive(Aggregate)]` struct as a cursor sees it: its
/// name, and the column it reads unless it is an aggregate. Generated
/// code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct GroupField {
    field: &'static str,
    key: bool,
    column: Option<GroupColumn>,
}

/// The column a field of a `#[derive(Aggregate)]` struct reads.
#[derive(Debug, Clone, Copy)]
struct GroupColumn {
    table: TableRef,
    name: &'static str,
    /// `source = N`, when the table is a source twice.
    source: Option<u16>,
}

impl GroupField {
    /// `#[group_by(..)]`: a grouping key, column `name` of `table`.
    pub const fn grouped(
        field: &'static str,
        table: TableRef,
        name: &'static str,
        source: Option<u16>,
    ) -> Self {
        Self {
            field,
            key: true,
            column: Some(GroupColumn {
                table,
                name,
                source,
            }),
        }
    }

    /// `#[from(..)]`: column `name` of `table`, which a grouped primary key
    /// determines.
    pub const fn determined(
        field: &'static str,
        table: TableRef,
        name: &'static str,
        source: Option<u16>,
    ) -> Self {
        Self {
            field,
            key: false,
            column: Some(GroupColumn {
                table,
                name,
                source,
            }),
        }
    }

    /// An aggregate.
    pub const fn aggregate(field: &'static str) -> Self {
        Self {
            field,
            key: false,
            column: None,
        }
    }

    /// Whether the field is a grouping key.
    pub(super) const fn is_key(&self) -> bool {
        self.key
    }

    /// The column the field reads among `sources`: of the source its
    /// `source = N` names, or of the one source with its table. `Err` when
    /// that is not one source; `Ok(None)` for an aggregate.
    pub(super) const fn source_column(
        &self,
        sources: &[SourceKeys],
    ) -> Result<Option<SourceColumn<'static>>, ()> {
        let Some(column) = self.column else {
            return Ok(None);
        };

        if let Some(n) = column.source {
            return match (n as usize) < sources.len() {
                true => Ok(Some(SourceColumn::new(n, column.name))),
                false => Err(()),
            };
        }

        let mut found = None;
        let mut s = 0;

        while s < sources.len() {
            if same_table(sources[s].table, column.table) {
                if found.is_some() {
                    return Err(());
                }

                found = Some(SourceColumn::new(s as u16, column.name));
            }

            s += 1;
        }

        match found {
            Some(column) => Ok(Some(column)),
            None => Err(()),
        }
    }
}

/// A sort key of a grouped `#[query]`: a field of its struct, a column it
/// names, or an aggregate it calls. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum GroupKey<'a> {
    /// A field, by name.
    Field(&'a str),
    /// A column of a source.
    Column(SourceColumn<'a>),
    /// An aggregate, which fixes no column.
    Aggregate,
}

impl<'a> GroupKey<'a> {
    /// The column the key fixes among `sources`, whose struct has
    /// `fields`; `Err` when compile time cannot tell.
    pub(super) const fn column(
        &self,
        sources: &[SourceKeys],
        fields: &[GroupField],
    ) -> Result<Option<SourceColumn<'a>>, ()> {
        match *self {
            GroupKey::Column(column) => Ok(Some(column)),
            GroupKey::Aggregate => Ok(None),
            GroupKey::Field(name) => {
                let mut f = 0;

                while f < fields.len() {
                    if same(fields[f].field, name) {
                        return fields[f].source_column(sources);
                    }

                    f += 1;
                }

                Err(())
            }
        }
    }
}
