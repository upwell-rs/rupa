//! Aggregate calls: `COUNT`, `SUM`, `AVG`, `MIN`, `MAX`, and the windowed
//! `COUNT(*) OVER ()`.

use super::ExprNode;
use crate::value::SqlType;

/// An aggregate function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AggregateFn {
    /// `COUNT`: the rows, or the non-`NULL` values.
    Count,
    /// `SUM`: `NULL` over no rows or only `NULL`s.
    Sum,
    /// `AVG`: `NULL` over no rows or only `NULL`s.
    Avg,
    /// `MIN`: `NULL` over no rows or only `NULL`s.
    Min,
    /// `MAX`: `NULL` over no rows or only `NULL`s.
    Max,
}

impl AggregateFn {
    /// The SQL name.
    pub const fn name(self) -> &'static str {
        match self {
            AggregateFn::Count => "COUNT",
            AggregateFn::Sum => "SUM",
            AggregateFn::Avg => "AVG",
            AggregateFn::Min => "MIN",
            AggregateFn::Max => "MAX",
        }
    }
}

/// What an aggregate reads.
#[derive(Debug, Clone, PartialEq)]
pub enum AggregateArg {
    /// Every row (`COUNT(*)`).
    Rows,
    /// The values of an expression; `NULL`s are skipped.
    Value(ExprNode),
    /// The distinct values of an expression (`COUNT(DISTINCT x)`); `NULL`s
    /// are skipped.
    Distinct(ExprNode),
}

impl AggregateArg {
    /// The expression read, if any.
    pub fn expr(&self) -> Option<&ExprNode> {
        match self {
            AggregateArg::Rows => None,
            AggregateArg::Value(e) | AggregateArg::Distinct(e) => Some(e),
        }
    }

    /// The expression read, if any, mutably.
    pub fn expr_mut(&mut self) -> Option<&mut ExprNode> {
        match self {
            AggregateArg::Rows => None,
            AggregateArg::Value(e) | AggregateArg::Distinct(e) => Some(e),
        }
    }
}

/// The rows a windowed aggregate reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Window {
    /// `OVER ()`: every row of the result, before `LIMIT` and `OFFSET`.
    Whole,
}

impl Window {
    /// The SQL clause, the same on every dialect.
    pub const fn sql(self) -> &'static str {
        match self {
            Window::Whole => "OVER ()",
        }
    }
}

/// An aggregate call. Built by [`count`](crate::aggregate::count) and its
/// siblings, which fix its result type; read here.
///
/// Every aggregate has one result type on every dialect: `COUNT` is a
/// `bigint`, `SUM` over integers a `bigint` (cast where a dialect widens
/// it), `SUM` over decimals the column's decimal, `AVG` a `double
/// precision` (of the values cast to it, so every dialect divides the same
/// way), and `MIN`/`MAX` the column's type.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Aggregate {
    /// The function.
    pub function: AggregateFn,
    /// What it reads.
    pub arg: AggregateArg,
    /// The result's SQL type, which a `NULL` result is typed as.
    pub ty: SqlType,
    /// `OVER (..)`: a window aggregate, computed per row of the result
    /// instead of per group.
    pub window: Option<Window>,
}

impl Aggregate {
    /// `COUNT(*)`.
    pub const fn count_rows() -> Self {
        Self::new(AggregateFn::Count, AggregateArg::Rows, SqlType::I64)
    }

    /// `COUNT(x)`, or `COUNT(DISTINCT x)` when `distinct`.
    pub fn count(x: ExprNode, distinct: bool) -> Self {
        let arg = if distinct {
            AggregateArg::Distinct(x)
        } else {
            AggregateArg::Value(x)
        };

        Self::new(AggregateFn::Count, arg, SqlType::I64)
    }

    /// `SUM(x)`, of type `ty`: [`SqlType::I64`] over integers,
    /// [`SqlType::Decimal`] over decimals.
    pub fn sum(x: ExprNode, ty: SqlType) -> Self {
        Self::new(AggregateFn::Sum, AggregateArg::Value(x), ty)
    }

    /// `AVG(x)`, a [`SqlType::F64`].
    pub fn avg(x: ExprNode) -> Self {
        Self::new(AggregateFn::Avg, AggregateArg::Value(x), SqlType::F64)
    }

    /// `MIN(x)` over values of type `ty`.
    pub fn min(x: ExprNode, ty: SqlType) -> Self {
        Self::new(AggregateFn::Min, AggregateArg::Value(x), ty)
    }

    /// `MAX(x)` over values of type `ty`.
    pub fn max(x: ExprNode, ty: SqlType) -> Self {
        Self::new(AggregateFn::Max, AggregateArg::Value(x), ty)
    }

    /// The same aggregate over `window`: `COUNT(*) OVER ()`.
    pub const fn over(mut self, window: Window) -> Self {
        self.window = Some(window);

        self
    }

    const fn new(function: AggregateFn, arg: AggregateArg, ty: SqlType) -> Self {
        Self {
            function,
            arg,
            ty,
            window: None,
        }
    }

    /// Whether this is a `SUM` over integers, which PostgreSQL and MySQL
    /// widen (to `numeric` and `DECIMAL`) and a renderer casts back.
    pub fn is_integer_sum(&self) -> bool {
        self.function == AggregateFn::Sum && self.ty == SqlType::I64
    }
}
