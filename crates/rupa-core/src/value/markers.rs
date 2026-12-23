//! What the values of a column type can do in SQL: be compared, ordered,
//! or treated as text.

use super::ScalarColumn;

/// A scalar type whose bound values compare equal the same way on every
/// dialect, so its columns and expressions take
/// [`ExprOps`](crate::ExprOps)'s equality tests (`eq`, `ne`, `in_`,
/// `not_in`, `like`) and orderings (`asc`, `desc`). Range comparisons
/// (`lt`, `ge`, ..) need [`Ordered`] too. `IS NULL` needs only
/// [`ScalarColumn`].
///
/// It is implemented for the base type ([`ScalarColumn::Base`]), which
/// covers `Option<T>` too. Every built-in scalar is comparable except
/// [`Json<T>`](crate::Json): a document compares as `jsonb` on PostgreSQL, as bytes on
/// MySQL and as its serialized text on SQLite, so the same comparison would
/// answer differently. A type of your own opts in with
/// `impl Comparable for MyType {}` once its values compare as intended on
/// the dialects it targets.
#[diagnostic::on_unimplemented(
    message = "`{Self}` values cannot be compared or ordered in SQL",
    note = "JSON documents compare differently on each dialect; test them with `is_null`/`is_not_null`, or compare a path into the document",
    note = "a scalar type of your own opts in with an empty `impl Comparable for ..` block"
)]
pub trait Comparable: ScalarColumn {}

/// A [`Comparable`] type whose values order the same way on every dialect,
/// so its columns and expressions take [`ExprOps`](crate::ExprOps)'s range
/// comparisons (`lt`, `le`, `gt`, `ge`).
///
/// Every built-in comparable scalar is ordered. An enum column is not: it
/// orders by declaration on PostgreSQL's enum types and MySQL, and by its
/// text elsewhere, so a range filter would keep different rows per engine.
/// A type of your own opts in with `impl Ordered for MyType {}` once its
/// values order as intended on the dialects it targets.
#[diagnostic::on_unimplemented(
    message = "`{Self}` values have no order every dialect shares",
    note = "range comparisons (`lt`, `le`, `gt`, `ge`) need an order every dialect shares; enum columns order by declaration on some engines and by text on others, and only PostgreSQL orders composite columns",
    note = "a scalar type of your own opts in with an empty `impl Ordered for ..` block"
)]
pub trait Ordered: Comparable {}

/// A text type: [`String`] or bounded [`VarChar<N>`](crate::VarChar).
///
/// Text DSL functions such as `lower` and `upper` give back the text type
/// they were given, so a function of a `VarChar<N>` column keeps its length
/// in its type and indexes where unbounded text is refused. Text of any type
/// casts to `VarChar<N>` with [`ExprOps::cast`](crate::ExprOps::cast).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not text",
    note = "text functions and text casts take `String` or `VarChar<N>`"
)]
pub trait Text: ScalarColumn<Base = Self> + Ordered {}

impl Text for String {}
