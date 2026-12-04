# Aggregates

`COUNT`, `SUM`, `AVG`, `MIN` and `MAX`, with `GROUP BY` and `HAVING`, are
typed like every other expression: each aggregate has one result type on
every backend, an aggregate stands only where SQL allows one, and a grouped
select reads only its grouping keys and aggregates. Everything here is
checked before a statement reaches a database, the same way for every
backend, the memory backend included.

## Result types

| aggregate | Rust type | notes |
|---|---|---|
| `count_all()` (`COUNT(*)`), `count(x)`, `count_distinct(x)` | `i64` | `count(x)` skips `NULL`s; 0 over no rows |
| `sum(x)` of an integer column | `Option<i64>` | `NULL` over no rows or only `NULL`s |
| `sum(x)` of a `Decimal<P, S>` column | `Option<Decimal<P, S>>` | the column's own precision |
| `avg(x)` | `Option<f64>` | of integers and floats; see below |
| `min(x)`, `max(x)` | `Option<T>` | `T` is the column's type |

`SUM`, `AVG`, `MIN` and `MAX` are `Option` even over a `NOT NULL` column,
because over no rows they are `NULL`. A field or `column` of another type
does not compile.

**Counts are `i64`, affected rows `u64`.** `select::<E>().count()` and
`#[query(count, ..)]` return an `i64`, the type of SQL's `COUNT`. The number
of rows a write changed (`.affected()`, a write `#[query]` returning `u64`)
stays a `u64`. The two are kept apart on purpose: one is a value computed by
the database, the other a count the driver reports.

**Never approximate (#79).** An integer `SUM` is an `i64` on every backend.
PostgreSQL widens it to `numeric`, so it is cast back to `bigint`, and a sum
past `i64` fails there with an out-of-range error. MySQL widens it to
`DECIMAL`, which rupa reads back and refuses when it does not fit an `i64`,
rather than trusting a cast to `SIGNED` with an out-of-range value. SQLite fails with
`integer overflow`. A decimal `SUM` keeps the column's decimal and is
refused when it exceeds `Decimal<P, S>`; it is never rounded or read as a
float. `AVG` is the one floating-point aggregate: its values are cast to
`double precision` first, so every backend divides the same way (MySQL's
`AVG` of integers would otherwise be a `DECIMAL` with four more digits).

The memory backend follows PostgreSQL's `NULL` semantics: `COUNT(x)` skips
`NULL`s, and the other aggregates of no rows or only `NULL`s are `NULL`.

## The builder

```rust
use rupa::prelude::*;

let per_flag: Vec<i64> = select::<Item>()
    .group_by(Item::ACTIVE)
    .having(count(Item::ID).gt(1))
    .order_by(Item::ACTIVE.asc())
    .column(count_all())
    .execute(&db)?;

let items: i64 = select::<Item>().filter(Item::ACTIVE.eq(true)).count().execute(&db)?;
```

`group_by` takes grouping keys; repeated calls add keys. `having` takes a
condition over the groups and is ANDed when repeated. `column` selects one
expression: a grouping key or an aggregate. On a join, each takes a closure
over the source handles, as `filter` does:

```rust
select::<Item>()
    .left_join_on::<Review>(|(i, r)| r.col(Review::ITEM_ID).eq(i.col(Item::ID)))
    .group_by(|(i, _)| i.col(Item::ID))
    .having(|(_, r)| count(r.col(Review::ID)).ge(1))
    .column(|(_, r)| sum(r.col(Review::STARS)))
```

`count_all().over()` is `COUNT(*) OVER ()`: on every row, the number of rows
(or groups) before `LIMIT` and `OFFSET`, for pagination.

**`count()` of a grouped select counts its groups.** A grouped select yields
a row per group, so `count()` wraps it and counts those rows, `HAVING`
applied, ordering and paging dropped:

```sql
SELECT COUNT(*) FROM (SELECT COUNT(*) FROM "items" GROUP BY "label" HAVING COUNT(*) > $1) AS "counted"
```

The inner select projects `COUNT(*)`, so it stays grouped when it has no
keys (a `HAVING` alone makes one group or none) and the derived table has
one column on every dialect. No group counts 0. To count each group's rows
instead, select `column(count_all())`. An aggregate struct counts its groups
the same way: `.aggregate::<V>().having(..).count()`.

## Aggregate structs

For several columns per group, derive `Aggregate` on a struct whose fields
are grouping keys and aggregates, in projection order:

```rust
#[derive(Debug, Aggregate)]
struct BooksPerAuthor {
    #[group_by(Author::NAME)]
    author: String,
    #[count(Book::ID)]
    books: i64,
    #[sum(Book::PAGES)]
    pages: Option<i64>,
    #[avg(Book::PAGES)]
    avg_pages: Option<f64>,
    #[max(Book::TITLE)]
    last_title: Option<String>,
}

let prolific = select::<Book>()
    .join::<Author>()
    .inner()
    .aggregate::<BooksPerAuthor>()
    .having(BooksPerAuthor::BOOKS.gt(5))
    .order_by(BooksPerAuthor::BOOKS.desc())
    .all()
    .execute(&db)?;
```

The attributes are `#[group_by(E::COL)]`, `#[from(E::COL)]` (a column read
as is, not grouped by, which needs its table's primary key among the
keys), `#[count]` (`COUNT(*)`),
`#[count(E::COL)]`, `#[count_distinct(E::COL)]`, `#[sum(E::COL)]`,
`#[avg(E::COL)]`, `#[min(E::COL)]` and `#[max(E::COL)]`. Each column is
read from its entity's source in the join, as `#[derive(Joined)]` finds it.
Add `, source = N` when an entity is joined twice. A grouping key or
`#[from]` column of a left-joined entity must be an `Option`.

Every field gets a handle (`BooksPerAuthor::BOOKS`) for `having` and
`order_by`. **A handle renders as the field's full expression, never as an
output alias**: `HAVING COUNT("t0"."id") > $1`, because PostgreSQL accepts no
alias in `HAVING`, and a struct's field names are not columns of the query.
A handle used outside `.aggregate` of its own struct does not compile; one
made `.unscoped()` there is refused before the statement runs
(`SourceError::OutputField`). For an aggregate of a joined entity that is not
a field, `having_with` and `order_by_with` take the source handles.

Handles and aggregate expressions mix in one condition or sort key; each
handle is replaced by its expression wherever it stands:

```rust
select::<Book>()
    .aggregate::<BooksPerAuthor>()
    .having(BooksPerAuthor::BOOKS.gt(2).and(count_distinct(Book::PAGES).lt(10)))
```

An aggregate struct pages like rows: `.page(page).paged()` returns a
`Paged<V>` whose total counts groups, and
`.after(cursor).limit(n).cursor_page()` a keyset page of groups, sorted by
keys that fix every grouping key. A key fixes a grouping key by being it,
or by determining it: a grouped primary key fixes the other columns of its
table, and a child's reference fixes the parent it joins. A sort key may be
an aggregate, read in `HAVING` (see `docs/filters.md`). In `#[query]` keys
that don't are a compile error; a builder's query is refused with
`CursorError::NotUnique` when it is built.

## `#[query]`

```rust
#[query(entity = Book, inner_join = Author, having = books > $min, order_by = books desc)]
fn prolific(min: i64) -> Vec<BooksPerAuthor>;

#[query(entity = Book, inner_join = Author, having = count(Book::id) > $min)]
fn prolific_by_count(min: i64) -> Vec<BooksPerAuthor>;

#[query(entity = Book, order_by = count() desc)]
fn per_author() -> Vec<PerAuthorId>;

#[query(entity = Book, count, filter = pages is_null)]
fn without_pages() -> i64;
```

A query is an aggregate query when it returns a `#[derive(Aggregate)]`
struct (`Vec<V>`, `Option<V>`, `V` or `Paged<V>`), or when it has
`having = ..`; it names its entity with `entity = T`. No flag says so: the
result type decides, through the `Aggregated` trait the derive implements,
so a query returning the entity stays a select of rows, and one with
`having` that returns no aggregate struct does not compile. In its `having` and `order_by`,
the same rule as `filter` holds: **a bare name is a field of the struct, and
a call is an expression**, and one condition may hold both
(`having = books > $min && sum(Book::pages) >= $pages`). `count()`,
`count(E::field)`, `count_distinct`, `sum`, `avg`, `min` and `max` build
aggregates; `E::field` inside them names a column of any source. A
`Paged<V>` result pages the groups. Rows of the entity sort by their
columns only: an aggregate sort key there would group them, and does not
compile.

`count` returns the number of matching rows as an `i64`, and with `having`
the number of groups: without grouping keys, `having` makes one group of
every row, or none (`#[query(entity = Book, count, having = count() > $n)]`
is 1 or 0). A `bool` query with `having` says whether that group exists.
`count` cannot be combined with `order_by`, `limit` or `offset`, which would
not change it.

## The rules a grouped select follows

- An aggregate stands only in the projection, `HAVING` and `ORDER BY`; in
  `WHERE`, `ON`, `GROUP BY`, a `SET` or a conflict target it is refused
  (`SourceError::MisplacedAggregate`, naming the clause). Aggregates do not
  nest: the argument of an aggregate is a row expression, checked at compile
  time.
- A grouped select (one with keys, or one whose projection, `HAVING` or
  `ORDER BY` holds an aggregate) reads columns as grouping keys, inside
  aggregates, or from a table whose whole primary key it groups by
  (`SourceError::UngroupedColumn` otherwise). That last is PostgreSQL's
  rule of functional dependence: each group then has one row of that
  table, so `GROUP BY books.id` reads `books.title`, on either side of a
  join. MySQL (with `ONLY_FULL_GROUP_BY`) accepts the same in the select
  list and `ORDER BY`, but resolves a `HAVING` column outside an aggregate
  against the select list and the keys only (`ANY_VALUE(..)` included), so
  there rupa reads such a column in `HAVING` as `MIN(..)`: every row of
  the group holds its one value. SQLite and the memory backend
  read the group's first row, which is that one row. The rule holds on
  every backend, so none of them picks an arbitrary row.
- `HAVING` reads the same sources as `WHERE`: a column of an entity that is
  not a source does not compile there either.
