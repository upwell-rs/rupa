//! Typed aggregates: `COUNT`, `SUM`, `AVG`, `MIN` and `MAX`, with one
//! result type on every dialect.
//!
//! | call | SQL | result |
//! |---|---|---|
//! | [`count(x)`](count) | `COUNT(x)` | `i64` |
//! | [`count_distinct(x)`](count_distinct) | `COUNT(DISTINCT x)` | `i64` |
//! | [`count_all()`](count_all) | `COUNT(*)` | `i64` |
//! | [`sum(x)`](sum), `x` an `i16`/`i32`/`i64` | `SUM(x)` as a `bigint` | `Option<i64>` |
//! | [`sum(x)`](sum), `x` a `Decimal<P, S>` | `SUM(x)` | `Option<Decimal<P, S>>` |
//! | [`avg(x)`](avg), `x` an integer or float | `AVG(x)` as `double precision` | `Option<f64>` |
//! | [`min(x)`](min), [`max(x)`](max) | `MIN(x)`, `MAX(x)` | `Option<T>` |
//!
//! `COUNT` skips `NULL`s and counts every row with `*`. `SUM`, `AVG`, `MIN`
//! and `MAX` are `NULL` (`None`) over no rows or only `NULL`s, as in
//! PostgreSQL.
//!
//! Nothing is approximated. A sum that overflows `i64`, or a decimal sum
//! with more than `P` digits, fails to decode with a typed error on every
//! backend. `AVG` of a decimal is refused at compile time: no dialect
//! divides exactly, so take `sum` and `count` and divide in Rust.
//!
//! An aggregate over columns of `E` has scope [`Agg<E>`](Agg): a `HAVING`
//! condition takes it, a `WHERE` condition and another aggregate's
//! argument don't.

mod countable;
#[doc(hidden)]
pub mod rows;
#[cfg(test)]
mod tests;

pub use countable::Countable;

use crate::expr::{Expr, ExprOps, IntoExpr};
use crate::ir::{Aggregate, ExprNode, Window};
use crate::scope::{Agg, Free, Over, RowScope};
use crate::value::{Comparable, ScalarColumn};

type Base<T> = <T as ScalarColumn>::Base;

/// The scope of an aggregate over `X`.
type Of<X> = Agg<<X as ExprOps>::Scope>;

/// The non-nullable type underneath an expression's type.
type BaseOf<X> = Base<<X as ExprOps>::Ty>;

fn aggregate<T, S>(aggregate: Aggregate) -> Expr<T, S> {
    Expr::from_node(ExprNode::Aggregate(Box::new(aggregate)))
}

/// `COUNT(x)`: the rows where `x` is not `NULL`. `x` is any column or
/// expression ([`Countable`]), a JSON column in either form included.
pub fn count<X: Countable<Counted: RowScope>>(x: X) -> Expr<i64, Agg<X::Counted>> {
    aggregate(Aggregate::count(x.into_counted(), false))
}

/// `COUNT(DISTINCT x)`: the distinct values of `x`, `NULL` aside.
pub fn count_distinct<X>(x: X) -> Expr<i64, Of<X>>
where
    X: ExprOps<Scope: RowScope>,
    BaseOf<X>: Comparable,
{
    aggregate(Aggregate::count(x.into_expr_node(), true))
}

/// `COUNT(*)`: every row. [`over`](CountAll::over) makes it a window
/// aggregate.
pub const fn count_all() -> CountAll {
    CountAll
}

/// `COUNT(*)`, from [`count_all`]: an `i64` expression of scope
/// [`Agg<Free>`](Agg), or with [`over`](Self::over) the window aggregate
/// `COUNT(*) OVER ()`.
#[derive(Debug, Clone, Copy)]
pub struct CountAll;

impl CountAll {
    /// `COUNT(*) OVER ()`: on each row of the result, the number of rows
    /// the result has before `LIMIT` and `OFFSET` (groups, when grouped).
    /// A projection and an ordering take it ([`Over`]); a condition
    /// doesn't.
    pub fn over(self) -> Expr<i64, Over> {
        aggregate(Aggregate::count_rows().over(Window::Whole))
    }

    fn expr(self) -> Expr<i64, Agg<Free>> {
        aggregate(Aggregate::count_rows())
    }
}

impl IntoExpr<i64> for CountAll {
    type Scope = Agg<Free>;

    fn into_node(self) -> ExprNode {
        self.expr().into_node()
    }
}

impl Countable for CountAll {
    type Counted = Agg<Free>;

    fn into_counted(self) -> ExprNode {
        self.expr().into_node()
    }
}

impl ExprOps for CountAll {
    type Ty = i64;
    type Scope = Agg<Free>;

    fn into_expr_node(self) -> ExprNode {
        self.expr().into_node()
    }
}

/// `SUM(x)`: `None` over no rows or only `NULL`s. Integers sum to an
/// `i64`, decimals to the same `Decimal<P, S>`; see [`Summable`].
pub fn sum<X>(x: X) -> Expr<Option<<BaseOf<X> as Summable>::Sum>, Of<X>>
where
    X: ExprOps<Scope: RowScope>,
    BaseOf<X>: Summable,
{
    let ty = <<BaseOf<X> as Summable>::Sum as ScalarColumn>::SQL_TYPE;

    aggregate(Aggregate::sum(x.into_expr_node(), ty))
}

/// `AVG(x)` as an `f64`: `None` over no rows or only `NULL`s. Only for
/// integers and floats; see [`Averageable`].
pub fn avg<X>(x: X) -> Expr<Option<f64>, Of<X>>
where
    X: ExprOps<Scope: RowScope>,
    BaseOf<X>: Averageable,
{
    aggregate(Aggregate::avg(x.into_expr_node()))
}

/// `MIN(x)`: `None` over no rows or only `NULL`s.
pub fn min<X>(x: X) -> Expr<Option<BaseOf<X>>, Of<X>>
where
    X: ExprOps<Scope: RowScope>,
    BaseOf<X>: MinMax,
{
    aggregate(Aggregate::min(
        x.into_expr_node(),
        <BaseOf<X> as ScalarColumn>::SQL_TYPE,
    ))
}

/// `MAX(x)`: `None` over no rows or only `NULL`s.
pub fn max<X>(x: X) -> Expr<Option<BaseOf<X>>, Of<X>>
where
    X: ExprOps<Scope: RowScope>,
    BaseOf<X>: MinMax,
{
    aggregate(Aggregate::max(
        x.into_expr_node(),
        <BaseOf<X> as ScalarColumn>::SQL_TYPE,
    ))
}

mod sealed {
    /// Seals [`Summable`](super::Summable) and
    /// [`Averageable`](super::Averageable): their SQL is fixed per type.
    pub trait Sealed {}
}

/// A type [`sum`] takes, and the type its sum has: `i16`, `i32` and `i64`
/// sum to an `i64` (a `bigint` on every dialect, never a `numeric`);
/// `Decimal<P, S>` sums to `Decimal<P, S>`, exactly, SQLite's scaled
/// integers included. Floats are not summed: their sum depends on the
/// order the rows are read in.
#[diagnostic::on_unimplemented(
    message = "`sum` does not take `{Self}`",
    note = "`sum` takes `i16`, `i32` and `i64` (summed as `i64`) and `Decimal<P, S>`"
)]
pub trait Summable: ScalarColumn + sealed::Sealed {
    /// The sum's type.
    type Sum: ScalarColumn;
}

/// A type [`avg`] takes: integers and floats, averaged as `f64`.
/// `Decimal<P, S>` is not: no dialect divides it exactly, so the average
/// would be rounded differently on each. Take [`sum`] and [`count`] and
/// divide in Rust instead.
#[diagnostic::on_unimplemented(
    message = "`avg` does not take `{Self}`",
    note = "`avg` takes integers and floats; for a `Decimal`, take `sum` and `count` and divide exactly in Rust"
)]
pub trait Averageable: ScalarColumn + sealed::Sealed {}

/// A type [`min`] and [`max`] take: one that orders the same way on every
/// dialect. Integers, floats, text, decimals, and dates and times; not
/// `bool`, bytes, UUIDs or JSON, which some dialects don't order. A type of
/// your own opts in with an empty `impl MinMax for ..` once its values
/// order as intended on the dialects it targets.
#[diagnostic::on_unimplemented(
    message = "`min` and `max` do not take `{Self}`",
    note = "they take integers, floats, text, decimals, and dates and times"
)]
pub trait MinMax: Comparable {}

macro_rules! summable {
    ($($t:ty),*) => {$(
        impl sealed::Sealed for $t {}

        impl Summable for $t {
            type Sum = i64;
        }

        impl Averageable for $t {}

        impl MinMax for $t {}
    )*};
}

summable!(i16, i32, i64);

impl sealed::Sealed for f32 {}

impl sealed::Sealed for f64 {}

impl Averageable for f32 {}

impl Averageable for f64 {}

impl MinMax for f32 {}

impl MinMax for f64 {}

impl MinMax for String {}

impl<const N: usize> MinMax for crate::varchar::VarChar<N> {}

#[cfg(feature = "decimal")]
mod decimal {
    use super::{MinMax, Summable, sealed};
    use crate::decimal::{Decimal, Digits, Supported};

    impl<const P: u8, const S: u8> sealed::Sealed for Decimal<P, S> where Digits<P, S>: Supported {}

    impl<const P: u8, const S: u8> Summable for Decimal<P, S>
    where
        Digits<P, S>: Supported,
    {
        type Sum = Self;
    }

    impl<const P: u8, const S: u8> MinMax for Decimal<P, S> where Digits<P, S>: Supported {}
}

#[cfg(feature = "chrono")]
mod chrono_types {
    use super::MinMax;

    impl MinMax for chrono::NaiveDate {}

    impl MinMax for chrono::NaiveTime {}

    impl MinMax for chrono::NaiveDateTime {}

    impl MinMax for chrono::DateTime<chrono::Utc> {}
}
