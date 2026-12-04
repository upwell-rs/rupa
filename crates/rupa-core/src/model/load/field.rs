//! One `#[loaded]` field's statements: its children's select, a chunk of
//! keys at a time, and the children read back to their parents.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::mem;
use std::vec;

use crate::entity::Relation;
use crate::error::ResultError;
use crate::exec::Outcome;
use crate::ir::{
    BinOp, ColumnRef, Direction, ExprNode, FromClause, OrderBy, Select, SourceId, Statement,
};
use crate::row::RowCursor;
use crate::value::{SqlType, Value};

use super::key::Key;
use super::level::{Level, Sequence, read_link};
use super::{Keys, Loaded, child_select, column_type, link_types};
use crate::model::traits::Part;

/// Loading one `#[loaded]` field of `P` rows holding `C` rows.
pub(super) struct Field<P: 'static, C: Part + 'static> {
    loaded: &'static Loaded<P, C>,
    link: Vec<(&'static str, &'static str)>,
    select: Select,
    at: usize,
    types: Vec<SqlType>,
    nested: Option<usize>,
    keys: vec::IntoIter<Key>,
    owners: Vec<Vec<usize>>,
    index: HashMap<Key, usize>,
    max_params: usize,
    chunk: usize,
    statement: Statement,
    children: Vec<C>,
    owner: Vec<usize>,
    child_keys: Vec<Value>,
    taken: Vec<u64>,
    loading: Option<Sequence<C>>,
}

impl<P, C> Field<P, C>
where
    P: 'static,
    C: Part + Send,
{
    /// Starts loading `loaded` for the rows whose link values are `keys`;
    /// `None` when none has a key.
    pub(super) fn begin(
        loaded: &'static Loaded<P, C>,
        keys: Keys<'_>,
    ) -> Result<Option<Self>, ResultError> {
        let parents = keys.rows();
        let mut index: HashMap<Key, usize> = HashMap::new();
        let mut distinct = Vec::new();
        let mut owners: Vec<Vec<usize>> = Vec::new();

        for row in 0..parents {
            let values = keys.of(row);

            if Key::has_null(values) {
                continue;
            }

            match index.entry(Key(values.to_vec())) {
                Entry::Occupied(entry) => owners[*entry.get()].push(row),
                Entry::Vacant(entry) => {
                    entry.insert(owners.len());
                    owners.push(vec![row]);
                    distinct.push(Key(values.to_vec()));
                }
            }
        }

        if distinct.is_empty() {
            return Ok(None);
        }

        let link = super::LoadField::link(loaded);
        let (mut select, nested) = child_select((loaded.select)());
        let at = select.projection.len();
        let types = link
            .iter()
            .map(|(_, child)| column_type::<C::Base>(child))
            .collect();

        order::<C::Base>(&mut select, &link);

        let max_params = keys.max_params;
        let chunk = chunk_len(max_params, params(&select), link.len());
        let mut keys = distinct.into_iter();
        let statement = chunk_select(&select, &link, keys.by_ref().take(chunk));

        Ok(Some(Self {
            loaded,
            link,
            select,
            at,
            types,
            nested,
            keys,
            owners,
            index,
            max_params,
            chunk,
            statement,
            children: Vec::new(),
            owner: Vec::new(),
            child_keys: Vec::new(),
            taken: vec![0; parents],
            loading: None,
        }))
    }

    /// The select of the next chunk of keys, which it takes.
    fn chunk_statement(&mut self) -> Statement {
        chunk_select(
            &self.select,
            &self.link,
            self.keys.by_ref().take(self.chunk),
        )
    }

    /// Decodes a chunk's children, each once per parent of its key, up to
    /// the field's limit per parent.
    fn read(&mut self, outcome: Outcome) -> Result<(), ResultError> {
        let Outcome::Rows(mut cursor) = outcome else {
            return Err(ResultError::ShapeMismatch);
        };
        let nested_types = match self.nested {
            Some(_) => link_types::<C>(),
            None => Vec::new(),
        };
        let mut probe = Key::default();

        while let Some(row) = cursor.next_row() {
            let row = row?;

            read_link(row, self.at, &self.types, &mut probe.0)?;

            let found = self.index.get(&probe).copied();

            probe.0.clear();

            let Some(key) = found else {
                continue;
            };

            for &parent in &self.owners[key] {
                if self
                    .loaded
                    .limit
                    .is_some_and(|limit| self.taken[parent] >= limit)
                {
                    continue;
                }

                self.taken[parent] += 1;
                self.children.push(C::from_row(row)?);
                self.owner.push(parent);

                if let Some(at) = self.nested {
                    read_link(row, at, &nested_types, &mut self.child_keys)?;
                }
            }
        }

        Ok(())
    }

    /// Hands every parent its children, in order.
    fn place(&mut self, parents: &mut [P]) -> Result<(), ResultError> {
        let mut each: Vec<Vec<C>> = parents.iter().map(|_| Vec::new()).collect();
        let children = mem::take(&mut self.children);

        for (child, parent) in children.into_iter().zip(&self.owner) {
            each[*parent].push(child);
        }

        for (parent, children) in parents.iter_mut().zip(each) {
            if !children.is_empty() {
                (self.loaded.place)(parent, children)?;
            }
        }

        Ok(())
    }
}

impl<P, C> Level<P> for Field<P, C>
where
    P: 'static,
    C: Part + Send,
{
    fn statement(&self) -> &Statement {
        match &self.loading {
            Some(loading) => loading.level_statement(),
            None => &self.statement,
        }
    }

    fn feed(&mut self, parents: &mut [P], outcome: Outcome) -> Result<bool, ResultError> {
        if let Some(loading) = &mut self.loading {
            if !loading.level_feed(&mut self.children, outcome)? {
                return Ok(false);
            }

            self.loading = None;
            self.place(parents)?;

            return Ok(true);
        }

        self.read(outcome)?;

        if !self.keys.as_slice().is_empty() {
            self.statement = self.chunk_statement();

            return Ok(false);
        }

        if self.nested.is_some() {
            let stride = link_types::<C>().len();

            self.loading =
                Sequence::start(mem::take(&mut self.child_keys), stride, self.max_params)?;

            if self.loading.is_some() {
                return Ok(false);
            }
        }

        self.place(parents)?;

        Ok(true)
    }
}

/// How many keys of `width` values one statement binds, beside the
/// `params` it binds already, under `max_params`; at least one.
pub(super) fn chunk_len(max_params: usize, params: usize, width: usize) -> usize {
    (max_params.saturating_sub(params) / width).max(1)
}

/// `select` over the children of `keys`, whose values it binds.
pub(super) fn chunk_select(
    select: &Select,
    link: &[(&'static str, &'static str)],
    keys: impl Iterator<Item = Key>,
) -> Statement {
    let mut select = select.clone();
    let columns = || {
        link.iter()
            .map(|(_, child)| ExprNode::Column(ColumnRef::of(SourceId(0), child)))
    };
    let filter = match link.len() {
        1 => ExprNode::In {
            expr: Box::new(columns().next().expect("a relation has a column")),
            list: keys
                .flat_map(|Key(values)| values.into_iter().map(ExprNode::Value))
                .collect(),
            negated: false,
        },
        _ => ExprNode::RowIn {
            left: columns().collect(),
            rows: keys
                .map(|Key(values)| values.into_iter().map(ExprNode::Value).collect())
                .collect(),
        },
    };

    select.filter = Some(match select.filter.take() {
        Some(cond) => ExprNode::Binary(BinOp::And, Box::new(cond), Box::new(filter)),
        None => filter,
    });

    Statement::Select(select)
}

/// Orders the children by link, then as the field declares, then by
/// their key (by their groups when grouped), and projects the link after
/// the rest, grouping by it too when grouped.
pub(super) fn order<C: Relation>(select: &mut Select, link: &[(&'static str, &'static str)]) {
    let grouped = !select.group_by.is_empty();
    let columns: Vec<ExprNode> = link
        .iter()
        .map(|(_, child)| ExprNode::Column(ColumnRef::of(SourceId(0), child)))
        .collect();
    let ties: Vec<ExprNode> = match grouped {
        true => select.group_by.clone(),
        false => C::ID_COLUMNS
            .iter()
            .map(|id| ExprNode::Column(ColumnRef::of(SourceId(0), id)))
            .collect(),
    };
    let declared = mem::take(&mut select.order_by);

    select.order_by = columns
        .iter()
        .cloned()
        .map(ascending)
        .chain(declared)
        .collect();

    for tie in ties {
        if !select
            .order_by
            .iter()
            .any(|order| same_column(&order.expr, &tie))
        {
            select.order_by.push(ascending(tie));
        }
    }

    if grouped {
        select.group_by.extend(columns.iter().cloned());
    }

    select.projection.extend(columns);
}

/// Whether `a` and `b` are the same column of the same source, typed or
/// not.
fn same_column(a: &ExprNode, b: &ExprNode) -> bool {
    match (a, b) {
        (ExprNode::Column(a), ExprNode::Column(b)) => a.source == b.source && a.name == b.name,
        _ => a == b,
    }
}

fn ascending(expr: ExprNode) -> OrderBy {
    OrderBy {
        expr,
        direction: Direction::Asc,
    }
}

/// The parameters `select` binds.
pub(super) fn params(select: &Select) -> usize {
    let joins = match &select.from {
        FromClause::Join { joins, .. } => joins.as_slice(),
        FromClause::Table(_) => &[],
    };
    let exprs = select
        .projection
        .iter()
        .chain(&select.filter)
        .chain(&select.group_by)
        .chain(&select.having)
        .chain(select.order_by.iter().map(|order| &order.expr))
        .chain(&select.limit)
        .chain(&select.offset)
        .chain(joins.iter().map(|join| &join.on));

    exprs.map(count_params).sum()
}

/// The parameters `node` binds.
fn count_params(node: &ExprNode) -> usize {
    let mut count = usize::from(matches!(
        node,
        ExprNode::Param(_) | ExprNode::Value(_) | ExprNode::Const(_)
    ));
    let _ = node.try_children(|child| {
        count += count_params(child);

        Ok::<(), ()>(())
    });

    count
}
