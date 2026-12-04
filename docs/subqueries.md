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

Lateral joins and common table expressions are out of scope.

## Correlated subqueries

A correlated subquery reads a column of the statement it is nested in. Take
that statement's columns with `.outer()`, and start the subquery with
`correlate` instead of `filter`:

```rust
use rupa::prelude::*;

let reviews_of_book = select::<Review>().correlate(Review::BOOK_ID.eq(Book::ID.outer()));

let reviewed = select::<Book>().filter(exists(reviews_of_book.clone())).all();
let unreviewed = delete::<Book>().filter(not_exists(reviews_of_book.clone())).affected();
let best = select::<Book>()
    .column(scalar(reviews_of_book.column(max(Review::STARS))));
```

The types keep each column in its statement:

- `Book::ID.outer()` is a column of the enclosing `Book` statement. It fails
  to compile in a plain `filter`, and an aggregate cannot read it alone: it
  is one value per enclosing row, not a group of the subquery.
- `correlate` returns a `CorrelatedSelect<Review, Book>`. Its `filter`,
  `having`, `order_by` and `column` read columns of `Review` and, through
  `.outer()`, of `Book`.
- Its `exists`, `not_exists`, `scalar` and `in_` have the scope `Book`, so
  they compile only in a statement over `Book`: a select, an update's
  `filter` or `set_expr`, or a delete. A join reads the subquery through its
  source handles: `b.col(Review::BOOK_ID).outer()`.
- `.outer().outer()` reads the statement two levels out. A further
  `.correlate(..)` adds a condition on another enclosing statement's
  columns.

`ColumnRef.depth` carries this in the IR: 0 is the column's own statement,
1 the enclosing one. `check_sources` checks every outer column against the
tables of the statement it reads, and refuses one that points past the
outermost statement (`SourceError::NoEnclosingStatement`) or reads an
`INSERT` (`SourceError::InsertCorrelation`: an upsert's assignments cannot
be correlated). In a grouped statement, a correlated subquery reads only
the group's keys, like the statement's own columns.

### Aliases

A statement that a correlated subquery reads gets aliases: `"t0"` for its
first source and so on, numbered on through the whole statement, so every
alias is distinct. Its own columns stay unqualified and the subquery's outer
columns are qualified:

```sql
DELETE FROM "app"."books" AS "t0"
WHERE NOT EXISTS (SELECT 1 FROM "app"."reviews" WHERE "book_id" = "t0"."id")
```

`UPDATE .. AS` and `DELETE FROM .. AS` work on PostgreSQL, MySQL 8 and
SQLite. A statement that no subquery reads keeps the SQL it
had before.

The memory backend evaluates a correlated subquery once per enclosing row,
with that row as the subquery's outer scope.

## `NOT IN` and `NULL`

`x NOT IN (q)` follows SQL: when `q` yields a `NULL` and no row equal to
`x`, the result is `NULL`, not `TRUE`, so the row is filtered out. A
`NOT IN` over a nullable column usually needs `.filter(C.is_not_null())` in
the subquery. Every backend gives the same answer, the memory backend
included.

## A scalar subquery of several rows

A scalar subquery expects at most one row. What more rows do is up to each
driver: it either fails the statement as usual, with
`ErrorKind::TooManyRows` like a `.one()` that matched several rows, or
takes the first row. `DatabaseError::is_too_many_rows()` agrees with
`kind()`, so it is true for the database's error as well as for rupa's own
row-count check.

| driver | more than one row |
|---|---|
| PostgreSQL | fails: `ErrorKind::TooManyRows` |
| MySQL | fails: `ErrorKind::TooManyRows` |
| memory | fails: `ErrorKind::TooManyRows` |
| SQLite | would take the first row, so rupa refuses at render what it cannot prove |

To avoid an answer that differs by driver, rupa renders a scalar subquery
on SQLite only when its shape proves it yields at most one row:

- an aggregate without `GROUP BY` keys, such as `.column(max(..))` or
  `.column(count_all())`;
- a filter that sets every column of the table's primary key `=` to a
  value or to a column of an enclosing statement, such as
  `.filter(E::ID.eq(id))` or `.correlate(E::ID.eq(Other::E_ID.outer()))`,
  which is one value each time the subquery runs;
- a limit of 0 or 1, such as `.limit(1)`.

Any other scalar subquery fails on SQLite before it runs, with
`RenderError::Subquery { refusal: SubqueryRefusal::ScalarRows, .. }`. Add
`.limit(1)` to accept the first row explicitly: it is the same on every
driver, and with an `order_by` that row is defined.

## MySQL

MySQL refuses two subqueries that the other databases run, but it runs the
same query as a derived table. rupa writes them that way on MySQL only:

- a `LIMIT` or `OFFSET` inside an `IN` or `NOT IN` subquery (error 1235);
- an `UPDATE` or `DELETE` whose subquery reads the table it writes, as its
  base table or a joined one (error 1093). MySQL materializes the derived
  table before the write.

```sql
DELETE FROM `app`.`books`
WHERE `id` IN (SELECT * FROM (SELECT `id` FROM `app`.`books` WHERE `price` > ?) AS `t0`)
```

A subquery nested deeper that reads the target is wrapped where it stands.

One form has no equivalent: a *correlated* subquery of an `UPDATE` or
`DELETE` that reads the target table. MySQL refuses it as written (1093),
and as a derived table it yields wrong rows (it does not see the row being
written). rupa refuses to render it on MySQL, with
`RenderError::Subquery { refusal: SubqueryRefusal::CorrelatedWriteTarget { table }, .. }`.
Read the ids first with a select, then write by them. PostgreSQL, SQLite and
the memory backend run it as written.

## Refusals

A subquery is refused in DDL: in a `CHECK` constraint, an index expression
or a partial index's filter (`ExprRefusal::Subquery`). Only a select or raw
SQL can be nested. Any other statement is refused with
`SubqueryRefusal::Statement`.
