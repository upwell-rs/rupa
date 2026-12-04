# Subqueries

A select can stand where an expression does: as the list of an `IN`, under
`EXISTS`, or as a single value. A subquery is typed like any other
expression. Its value type must match what it is compared with, and its
columns are checked against its own entity by its own builder. Everything
here works the same on PostgreSQL, MySQL, SQLite and the memory backend,
except where a database would give a different answer. Those cases are
listed below.

## The builder

```rust
use rupa::prelude::*;

let featured = select::<Review>()
    .filter(Review::STARS.eq(5))
    .column(Review::BOOK_ID);
let books = select::<Book>().filter(Book::ID.in_(featured)).all();

let reviewed = select::<Book>()
    .filter(exists(select::<Review>().filter(Review::STARS.ge(4))))
    .all();

let newest = scalar(select::<Book>().column(max(Book::PUBLISHED)));
let latest = select::<Book>().filter(Book::PUBLISHED.eq(newest)).all();
```

| form | SQL | takes | type |
|---|---|---|---|
| `x.in_(q)`, `x.not_in(q)` | `x IN (..)`, `x NOT IN (..)` | a query of one column: `select::<E>().column(..)` | `Expr<bool>` |
| `exists(q)`, `not_exists(q)` | `EXISTS (..)`, `NOT EXISTS (..)` | a select builder, a join, or a query of rows | `Expr<bool>` |
| `scalar(q)` | `(..)` | a query of one column | `Expr<Option<T>>` |

- `in_` and `not_in` take a list or a query of one column. Its type must be
  the tested expression's type, as a list's items must be. An `i64` column
  tested against a query of `String`s does not compile.
- `exists` ignores what the select projects and how it orders, so a grouped
  select works as it is. Limits and offsets are kept, because they change
  whether a row is left.
- `scalar` is `NULL` when the query yields no row, so its type is
  `Option<T>`, even over a `NOT NULL` column.

Parameters are numbered in the order they are written, nested statements
included, so `$n` on PostgreSQL and `?` elsewhere line up with their values.

A subquery reads only its own tables. Correlated subqueries, which read a
column of the statement they are in, come in a later change. Lateral joins
and common table expressions are out of scope.

## `NOT IN` and `NULL`

`x NOT IN (q)` follows SQL: when `q` yields a `NULL` and no row equal to
`x`, the result is `NULL`, not `TRUE`, so the row is filtered out. A
`NOT IN` over a nullable column usually needs `.filter(C.is_not_null())` in
the subquery. Every backend gives the same answer, the memory backend
included.

## A scalar subquery of several rows

When a scalar subquery yields more than one row, PostgreSQL and MySQL fail
the statement. rupa reports this as `ErrorKind::TooManyRows`, which is the
same kind as a `.one()` that matched several rows. The memory backend does
the same.

SQLite takes the first row instead. To avoid giving a different answer on
SQLite, rupa renders a scalar subquery there only when its shape proves it
yields at most one row:

- an aggregate without `GROUP BY` keys, such as `.column(max(..))` or
  `.column(count_all())`;
- a filter that sets every column of the table's primary key `=` to a
  value, such as `.filter(E::ID.eq(id))`;
- a limit of 0 or 1, such as `.limit(1)`, which takes the first row on
  every dialect.

Any other scalar subquery fails on SQLite before it runs, with
`RenderError::Subquery { refusal: SubqueryRefusal::ScalarRows, .. }`.

## What the databases refuse

rupa renders these, and the database refuses them when the statement runs:

- MySQL refuses an `UPDATE` or `DELETE` whose subquery reads the table it
  writes (error 1093).
- MySQL refuses a `LIMIT` inside an `IN` subquery (error 1235).

A subquery is refused in DDL: in a `CHECK` constraint, an index expression
or a partial index's filter (`ExprRefusal::Subquery`). Only a select or raw
SQL can be nested. Any other statement is refused with
`SubqueryRefusal::Statement`.
