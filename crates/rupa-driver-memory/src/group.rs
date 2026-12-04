//! Grouped selects and aggregates, with PostgreSQL's `NULL` semantics:
//! `COUNT(x)` skips `NULL`s, and `SUM`, `AVG`, `MIN` and `MAX` of no rows
//! or only `NULL`s are `NULL`.

use std::cmp::Ordering;

use rupa_core::Value;
use rupa_core::ir::{Aggregate, AggregateArg, AggregateFn, ColumnRef, ExprNode, Select, Statement};

use crate::MemoryError;
use crate::eval::{Scope, compare, eval, keeps};
use crate::table::{JoinScope, JoinedRow, Sources};

/// What a select yields a row for: a source row, or a group of them.
///
/// A group is boxed so a unit is the size of a row: an ungrouped select's
/// rows then become units in place, without allocating.
pub(crate) enum Unit<'a> {
    /// A row of an ungrouped select.
    Row(JoinedRow<'a>),
    /// A group of a grouped select.
    Group(Box<[JoinedRow<'a>]>),
}

const _: () = assert!(size_of::<Unit<'_>>() == size_of::<JoinedRow<'_>>());

/// The expressions of a unit, with the window aggregates' row count.
pub(crate) struct UnitScope<'s, 'a> {
    pub(crate) sources: &'s Sources<'a>,
    pub(crate) unit: &'s Unit<'a>,
    /// The number of units the select yields before paging.
    pub(crate) total: usize,
}

impl Scope for UnitScope<'_, '_> {
    /// A group's column is a grouping key's, or one of a table whose
    /// primary key is grouped, the same on every row of the group
    /// ([`Statement::check_sources`] refuses any other), so the first
    /// row's.
    ///
    /// [`Statement::check_sources`]: rupa_core::ir::Statement::check_sources
    fn column(&self, col: ColumnRef) -> Result<Value, MemoryError> {
        match self.unit {
            Unit::Row(row) => self.sources.value(row, col),
            Unit::Group(rows) => match rows.first() {
                Some(row) => self.sources.value(row, col),
                None => Err(MemoryError::NoSuchColumn(col.name)),
            },
        }
    }

    fn aggregate(&self, aggregate: &Aggregate) -> Result<Value, MemoryError> {
        if aggregate.window.is_some() {
            return count(self.total);
        }

        match self.unit {
            Unit::Group(rows) => over(self.sources, rows, aggregate),
            Unit::Row(_) => Err(MemoryError::Unsupported(
                "an aggregate in an ungrouped select".into(),
            )),
        }
    }

    fn subquery(&self, query: &Statement) -> Result<Vec<Vec<Value>>, MemoryError> {
        self.sources.1.query_rows(query, self)
    }
}

/// `n` as a `COUNT`: an `i64`.
pub(crate) fn count(n: usize) -> Result<Value, MemoryError> {
    i64::try_from(n)
        .map(Value::I64)
        .map_err(|_| MemoryError::AggregateOverflow {
            function: AggregateFn::Count,
        })
}

/// The units of `s` over its filtered `rows`: the rows themselves, or the
/// groups `HAVING` keeps, in the order their first row came in. A select
/// without keys is one group, even over no rows.
pub(crate) fn units<'a>(
    sources: &Sources<'a>,
    s: &Select,
    rows: Vec<JoinedRow<'a>>,
) -> Result<Vec<Unit<'a>>, MemoryError> {
    if !s.is_grouped() {
        return Ok(rows.into_iter().map(Unit::Row).collect());
    }

    let mut groups: Vec<(Vec<Value>, Vec<JoinedRow<'a>>)> = Vec::new();
    if s.group_by.is_empty() {
        groups.push((Vec::new(), rows));
    } else {
        for row in rows {
            let scope = JoinScope { sources, row: &row };
            let key = s
                .group_by
                .iter()
                .map(|k| eval(&scope, k))
                .collect::<Result<Vec<_>, _>>()?;
            let mut found = None;
            for (i, (existing, _)) in groups.iter().enumerate() {
                if same_key(existing, &key)? {
                    found = Some(i);
                    break;
                }
            }

            match found {
                Some(i) => groups[i].1.push(row),
                None => groups.push((key, vec![row])),
            }
        }
    }

    let mut kept = Vec::with_capacity(groups.len());
    for (_, rows) in groups {
        let unit = Unit::Group(rows.into_boxed_slice());
        let scope = UnitScope {
            sources,
            unit: &unit,
            total: 0,
        };
        if keeps(&scope, s.having.as_ref())? {
            kept.push(unit);
        }
    }

    Ok(kept)
}

/// Whether two grouping keys are the same group: `NULL`s group together.
fn same_key(a: &[Value], b: &[Value]) -> Result<bool, MemoryError> {
    for (x, y) in a.iter().zip(b) {
        if !same(x, y)? {
            return Ok(false);
        }
    }

    Ok(true)
}

fn same(a: &Value, b: &Value) -> Result<bool, MemoryError> {
    match (a.is_null(), b.is_null()) {
        (true, true) => Ok(true),
        (false, false) => Ok(compare(a, b)? == Ordering::Equal),
        _ => Ok(false),
    }
}

/// `aggregate` over the rows of a group.
fn over(
    sources: &Sources<'_>,
    rows: &[JoinedRow<'_>],
    aggregate: &Aggregate,
) -> Result<Value, MemoryError> {
    let (arg, distinct) = match &aggregate.arg {
        AggregateArg::Rows => return count(rows.len()),
        AggregateArg::Value(arg) => (arg, false),
        AggregateArg::Distinct(arg) => (arg, true),
    };
    let values = values(sources, rows, arg, distinct)?;
    let overflow = || MemoryError::AggregateOverflow {
        function: aggregate.function,
    };

    if aggregate.function == AggregateFn::Count {
        return count(values.len());
    }

    if values.is_empty() {
        return Ok(Value::Null(aggregate.ty));
    }

    match aggregate.function {
        AggregateFn::Sum => sum(values, overflow),
        AggregateFn::Avg => avg(&values),
        AggregateFn::Min => extreme(values, Ordering::Less),
        AggregateFn::Max => extreme(values, Ordering::Greater),
        other => Err(MemoryError::Unsupported(format!(
            "the aggregate `{}`",
            other.name()
        ))),
    }
}

/// The non-`NULL` values of `arg` over `rows`, each once when `distinct`.
fn values(
    sources: &Sources<'_>,
    rows: &[JoinedRow<'_>],
    arg: &ExprNode,
    distinct: bool,
) -> Result<Vec<Value>, MemoryError> {
    let mut values: Vec<Value> = Vec::with_capacity(rows.len());
    for row in rows {
        let value = eval(&JoinScope { sources, row }, arg)?;
        if value.is_null() {
            continue;
        }

        let mut seen = false;
        if distinct {
            for v in &values {
                if same(v, &value)? {
                    seen = true;
                    break;
                }
            }
        }

        if !seen {
            values.push(value);
        }
    }

    Ok(values)
}

/// A sum of integers as an `i64`, of decimals as a decimal; an overflow is
/// refused, as PostgreSQL refuses a `bigint` out of range.
fn sum(values: Vec<Value>, overflow: impl Fn() -> MemoryError) -> Result<Value, MemoryError> {
    let mut ints: i128 = 0;
    #[cfg(feature = "decimal")]
    let mut decimal: Option<rupa_core::decimal::rust_decimal::Decimal> = None;

    for value in values {
        match value {
            Value::I16(n) => ints += i128::from(n),
            Value::I32(n) => ints += i128::from(n),
            Value::I64(n) => ints += i128::from(n),
            #[cfg(feature = "decimal")]
            Value::Decimal(d) => {
                decimal = Some(
                    decimal
                        .unwrap_or_default()
                        .checked_add(d)
                        .ok_or_else(&overflow)?,
                );
            }
            other => return Err(MemoryError::Type(format!("SUM of {other:?}"))),
        }
    }

    #[cfg(feature = "decimal")]
    if let Some(d) = decimal {
        return Ok(Value::Decimal(d));
    }

    i64::try_from(ints).map(Value::I64).map_err(|_| overflow())
}

/// The mean of integers or floats, as an `f64`.
fn avg(values: &[Value]) -> Result<Value, MemoryError> {
    let mut total = 0.0;
    for value in values {
        total += match value {
            Value::I16(n) => f64::from(*n),
            Value::I32(n) => f64::from(*n),
            #[allow(
                clippy::cast_precision_loss,
                reason = "PostgreSQL's cast to double precision rounds the same way"
            )]
            Value::I64(n) => *n as f64,
            Value::F32(n) => f64::from(*n),
            Value::F64(n) => *n,
            other => return Err(MemoryError::Type(format!("AVG of {other:?}"))),
        };
    }

    #[allow(clippy::cast_precision_loss, reason = "a row count is far below 2^52")]
    let n = values.len() as f64;

    Ok(Value::F64(total / n))
}

/// The value every other compares `toward`: `Less` for `MIN`, `Greater`
/// for `MAX`.
fn extreme(values: Vec<Value>, toward: Ordering) -> Result<Value, MemoryError> {
    let mut best: Option<Value> = None;
    for value in values {
        best = Some(match best {
            Some(b) if compare(&value, &b)? != toward => b,
            _ => value,
        });
    }

    best.ok_or_else(|| MemoryError::Unsupported("an extreme of no values".into()))
}
