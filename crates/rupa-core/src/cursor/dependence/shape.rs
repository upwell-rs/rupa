//! A join as the cursor check sees it: the equalities its condition
//! requires and the columns it reads.

/// A column of one of a query's sources: its position and the column's
/// name. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct SourceColumn<'a> {
    pub(super) source: u16,
    pub(super) name: &'a str,
}

impl<'a> SourceColumn<'a> {
    /// Column `name` of source `source`.
    pub const fn new(source: u16, name: &'a str) -> Self {
        Self { source, name }
    }

    pub(super) const fn is(&self, other: &SourceColumn<'_>) -> bool {
        self.source == other.source && same(self.name, other.name)
    }
}

/// One side of an equality a join condition requires. Generated code's;
/// not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum Side<'a> {
    /// A column.
    Column(SourceColumn<'a>),
    /// A bound value, the same in every row.
    Value,
    /// Anything else.
    Other,
}

/// A join as the uniqueness of a cursor sees it: whether it is a left
/// join, and what its condition equates and reads. Generated code's; not
/// public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct JoinShape<'a> {
    pub(super) left: bool,
    pub(super) on: On<'a>,
}

/// A join's condition.
#[derive(Debug, Clone, Copy)]
pub(super) enum On<'a> {
    /// The `=` comparisons it requires, and every column it reads.
    Condition {
        equalities: &'a [(Side<'a>, Side<'a>)],
        reads: &'a [SourceColumn<'a>],
    },
    /// A declared relation: `columns` of source `holder` equal `keys` of
    /// source `target`, pairwise.
    Relation {
        holder: u16,
        columns: &'a [&'a str],
        target: u16,
        keys: &'a [&'a str],
    },
    /// A condition compile time cannot see.
    Unknown,
}

impl<'a> JoinShape<'a> {
    /// A join whose condition requires `equalities` (through `AND`) and
    /// reads `reads`.
    pub const fn condition(
        left: bool,
        equalities: &'a [(Side<'a>, Side<'a>)],
        reads: &'a [SourceColumn<'a>],
    ) -> Self {
        Self {
            left,
            on: On::Condition { equalities, reads },
        }
    }

    /// A join whose condition compile time cannot see: a cursor over it is
    /// checked when the query is built.
    pub const fn unknown(left: bool) -> Self {
        Self {
            left,
            on: On::Unknown,
        }
    }

    /// The `i`-th equality the condition requires.
    pub(super) const fn equality(&self, i: usize) -> Option<(Side<'a>, Side<'a>)> {
        match self.on {
            On::Condition { equalities, .. } if i < equalities.len() => Some(equalities[i]),
            On::Relation {
                holder,
                columns,
                target,
                keys,
            } if i < columns.len() && i < keys.len() => Some((
                Side::Column(SourceColumn::new(holder, columns[i])),
                Side::Column(SourceColumn::new(target, keys[i])),
            )),
            _ => None,
        }
    }

    /// The `i`-th column the condition reads.
    pub(super) const fn read(&self, i: usize) -> Option<SourceColumn<'a>> {
        match self.on {
            On::Condition { reads, .. } if i < reads.len() => Some(reads[i]),
            On::Relation { .. } => match self.equality(i / 2) {
                Some((Side::Column(column), _)) if i.is_multiple_of(2) => Some(column),
                Some((_, Side::Column(key))) => Some(key),
                _ => None,
            },
            _ => None,
        }
    }
}

/// Whether `a` and `b` are the same text, in `const` code.
pub(crate) const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());

    if a.len() != b.len() {
        return false;
    }

    let mut i = 0;

    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }

        i += 1;
    }

    true
}
