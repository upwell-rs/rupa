//! The closure of what sort keys fix under a select's join conditions,
//! in `const` code over buffers its caller owns.

use super::shape::{JoinShape, On, Side, SourceColumn, same};
use crate::cursor::SourceKeys;

/// A fixed column, in [`Fixed`]'s buffer. Generated code's; not public
/// API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct FixedColumn<'a> {
    column: SourceColumn<'a>,
    /// Never `NULL` in any row: an inner join's equality holds in every
    /// row, which `NULL` never satisfies.
    non_null: bool,
}

impl FixedColumn<'static> {
    /// An empty slot.
    pub const EMPTY: Self = Self {
        column: SourceColumn::new(u16::MAX, ""),
        non_null: false,
    };
}

/// The sources and columns that sort keys fix over the rows of a select,
/// closed under its join conditions. It writes into buffers its caller
/// owns, so that it runs in `const` code.
pub(crate) struct Fixed<'a, 'b> {
    sources: &'a [SourceKeys],
    joins: &'a [JoinShape<'a>],
    rows: &'b mut [bool],
    pins: &'b mut [FixedColumn<'a>],
    len: usize,
    /// Whether the outcome is known: no join is [`JoinShape::unknown`]
    /// and the buffers were large enough.
    complete: bool,
}

impl<'a, 'b> Fixed<'a, 'b> {
    /// Nothing fixed yet over `sources` joined by `joins`, with a slot in
    /// `rows` per source and in `pins` per fixed column.
    pub(crate) const fn new(
        sources: &'a [SourceKeys],
        joins: &'a [JoinShape<'a>],
        rows: &'b mut [bool],
        pins: &'b mut [FixedColumn<'a>],
    ) -> Self {
        let mut complete = rows.len() == joins.len() + 1;
        let mut j = 0;

        while j < joins.len() {
            complete &= !matches!(joins[j].on, On::Unknown);
            j += 1;
        }

        Self {
            sources,
            joins,
            rows,
            pins,
            len: 0,
            complete,
        }
    }

    /// Fixes `column`, a sort key, which may be `NULL`.
    pub(crate) const fn seed(&mut self, column: SourceColumn<'a>) {
        if self.find(&column).is_none() {
            self.push(FixedColumn {
                column,
                non_null: false,
            });
        }
    }

    /// Whether every source is fixed: the sort keys tell any two rows
    /// apart.
    pub(crate) const fn every_source(&self) -> bool {
        let mut n = 0;

        while n < self.rows.len() {
            if !self.rows[n] {
                return false;
            }

            n += 1;
        }

        true
    }

    /// Whether `column` is fixed.
    pub(crate) const fn column(&self, column: &SourceColumn<'_>) -> bool {
        self.row(column.source) || self.find(column).is_some()
    }

    /// Whether the outcome is known.
    pub(crate) const fn complete(&self) -> bool {
        self.complete
    }

    /// Fixes what follows from what is fixed, until nothing more does.
    pub(crate) const fn settle(&mut self) {
        loop {
            let mut changed = false;
            let mut j = 0;

            while j < self.joins.len() {
                let join = self.joins[j];
                let mut i = 0;

                while let Some((l, r)) = join.equality(i) {
                    if !join.left {
                        changed |= self.pin(l, r);
                        changed |= self.pin(r, l);
                    }

                    i += 1;
                }

                j += 1;
            }

            let mut n = 0;

            while n < self.rows.len() {
                if !self.rows[n] && self.determined(n) {
                    self.rows[n] = true;
                    changed = true;
                }

                n += 1;
            }

            if !changed {
                return;
            }
        }
    }

    /// Fixes `column`, never `NULL`, when an inner join equates it with
    /// `to` and `to` is fixed; whether that is new.
    const fn pin(&mut self, to: Side<'a>, column: Side<'a>) -> bool {
        let Side::Column(column) = column else {
            return false;
        };

        if self.row(column.source) || !self.value(&to) {
            return false;
        }

        match self.find(&column) {
            Some(i) if self.pins[i].non_null => false,
            Some(i) => {
                self.pins[i].non_null = true;

                true
            }
            None => self.push(FixedColumn {
                column,
                non_null: true,
            }),
        }
    }

    const fn push(&mut self, pin: FixedColumn<'a>) -> bool {
        if self.len == self.pins.len() {
            self.complete = false;

            return false;
        }

        self.pins[self.len] = pin;
        self.len += 1;

        true
    }

    /// The slot of `column`, when it is pinned on its own.
    const fn find(&self, column: &SourceColumn<'_>) -> Option<usize> {
        let mut i = 0;

        while i < self.len {
            if self.pins[i].column.is(column) {
                return Some(i);
            }

            i += 1;
        }

        None
    }

    /// Whether source `source` is fixed.
    pub(super) const fn row(&self, source: u16) -> bool {
        (source as usize) < self.rows.len() && self.rows[source as usize]
    }

    /// Whether `side` has one value in every row with the same sort keys:
    /// a bound value, or a fixed column.
    const fn value(&self, side: &Side<'_>) -> bool {
        match side {
            Side::Value => true,
            Side::Column(column) => self.column(column),
            Side::Other => false,
        }
    }

    /// Whether source `n` is fixed by what is: the fixed columns hold its
    /// unique key, or it is left-joined, its condition reads only fixed
    /// columns of the other sources (so whether a row matches is fixed),
    /// and its unique key is fixed once the columns that condition equates
    /// with fixed values count. Where a left join finds nothing, its
    /// `NULL`s are the same in both rows.
    const fn determined(&self, n: usize) -> bool {
        if self.keyed(n, None) {
            return true;
        }

        if n == 0 || n > self.joins.len() {
            return false;
        }

        let join = &self.joins[n - 1];

        join.left
            && !matches!(join.on, On::Unknown)
            && self.reads_fixed(n, join)
            && self.keyed(n, Some(join))
    }

    /// Whether every column `join`'s condition reads of a source other
    /// than `n` is fixed.
    const fn reads_fixed(&self, n: usize, join: &JoinShape<'_>) -> bool {
        let mut i = 0;

        while let Some(column) = join.read(i) {
            if column.source as usize != n && !self.column(&column) {
                return false;
            }

            i += 1;
        }

        true
    }

    /// Whether the fixed columns, and those `on` equates with fixed values,
    /// hold a unique key of source `n`: its primary key, or a declared
    /// unique key whose columns are each `NOT NULL`, equated, or pinned
    /// never `NULL`.
    const fn keyed(&self, n: usize, on: Option<&JoinShape<'_>>) -> bool {
        if n >= self.sources.len() {
            return false;
        }

        let keys = &self.sources[n];

        if !keys.id.is_empty() && self.holds(n, keys.id, on, false) {
            return true;
        }

        let Some(unique) = keys.unique else {
            return false;
        };
        let mut u = 0;

        while u < unique.len() {
            if self.holds(n, unique[u].columns, on, true) {
                return true;
            }

            u += 1;
        }

        false
    }

    /// Whether every column of `key`, of source `n`, is fixed or equated
    /// by `on`, and, when `not_null`, also `NOT NULL`, equated or pinned
    /// never `NULL`.
    const fn holds(
        &self,
        n: usize,
        key: &[&str],
        on: Option<&JoinShape<'_>>,
        not_null: bool,
    ) -> bool {
        let mut k = 0;

        while k < key.len() {
            let column = SourceColumn::new(n as u16, key[k]);
            let equated = match on {
                Some(join) => self.equated(join, &column),
                None => false,
            };
            let pinned = self.find(&column);
            let never_null = equated
                || matches!(pinned, Some(i) if self.pins[i].non_null)
                || declared_not_null(&self.sources[n], key[k]);

            if !(equated || self.column(&column)) || (not_null && !never_null) {
                return false;
            }

            k += 1;
        }

        true
    }

    /// Whether `join` equates `column` with a fixed value other than a
    /// column of its own source.
    const fn equated(&self, join: &JoinShape<'_>, column: &SourceColumn<'_>) -> bool {
        let mut i = 0;

        while let Some((l, r)) = join.equality(i) {
            if self.equates(&l, &r, column) || self.equates(&r, &l, column) {
                return true;
            }

            i += 1;
        }

        false
    }

    /// Whether `side` is `column` and `to` a fixed value other than a
    /// column of its source.
    const fn equates(&self, side: &Side<'_>, to: &Side<'_>, column: &SourceColumn<'_>) -> bool {
        let own = matches!(to, Side::Column(c) if c.source == column.source);

        matches!(side, Side::Column(c) if c.is(column)) && !own && self.value(to)
    }
}

/// Whether column `name` of `keys` is declared `NOT NULL`.
const fn declared_not_null(keys: &SourceKeys, name: &str) -> bool {
    let mut c = 0;

    while c < keys.columns.len() {
        if same(keys.columns[c].name, name) {
            return !keys.columns[c].nullable;
        }

        c += 1;
    }

    false
}
