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
instead, select `column(count_all())`. A `Paged` model with aggregate
fields counts its groups the same way.

## Models with aggregate fields

For several columns per group, derive `Model` on a struct whose fields are
grouping keys, columns and aggregates, in projection order. The model names
its base and the tables it joins:

```rust
#[derive(Debug, Model)]
#[model(entity = Book, inner_join = Author)]
struct BooksPerAuthor {
    #[group_by(Author::name)]
    author: String,
    #[count(id)]
    books: i64,
    #[sum(pages)]
    pages: Option<i64>,
    #[avg(pages)]
    avg_pages: Option<f64>,
    #[max(title)]
    last_title: Option<String>,
}

let prolific = select::<BooksPerAuthor>()
    .having(|r| r.books.gt(5))
    .order_by(|r| r.books.desc())
    .all()
    .execute(&db)?;
```

The aggregate attributes are `#[count]` (`COUNT(*)`), `#[count(col)]`,
`#[count_distinct(col)]`, `#[sum(col)]`, `#[avg(col)]`, `#[min(col)]` and
`#[max(col)]`; `#[group_by(col)]` makes a column field a grouping key. A
plain name is a column of the base, `Entity::col` one of a global join
(`inner_join = ..` or `left_join = ..` in `#[model]`) and `alias::col` one of
a join under an alias. With a `#[group_by]` field, the model groups by its
`#[group_by]` fields only; without one, by the keys of what it reads: the
base's primary key when it reads a column of the base, and each joined
part's key. A column read as is, not grouped by, needs its table's primary
key among the keys. A field of a left-joined table must be an `Option`.

The closures of `having` and `order_by` take the model's field handles. **A
handle renders as the field's full expression, never as an output alias**:
`HAVING COUNT("t0"."id") > $1`, because PostgreSQL accepts no alias in
`HAVING`. Handles of one model mix in one condition or sort key, and a base
column, or an aggregate of one, stands beside them: a plain column of the
base names source 0, as in `filter`.

```rust
select::<PerAuthorId>()
    .having(|r| r.rows.gt(1).and(Book::AUTHOR_ID.ne(7)))
    .having(|_| max(Book::PAGES).lt(400))
    .order_by(|r| r.rows.gt(r.lengths).desc())
```

A model's `count()` is the number of groups (after `having`), the total a
page of the same select has.

A model with aggregate fields pages like rows: `.page(page).paged()`
returns a `Paged<M>` whose total counts groups, and
`.after(cursor).limit(n).cursor_page()` a keyset page of groups, sorted by
keys that fix every grouping key. A key fixes a grouping key by being it,
or by determining it: a grouped primary key fixes the other columns of its
table, and a child's reference fixes the parent it joins. A sort key may be
an aggregate, read in `HAVING` (see `docs/filters.md`). Keys that don't
are refused with `CursorError::NotUnique` when the query is built, before
it runs.

## `#[query]`

```rust
#[query(having = books > $min, order_by = books desc)]
fn prolific(min: i64) -> Vec<BooksPerAuthor>;

#[query(having = count(Book::id) > $min && sum(Book::pages) >= $pages)]
fn prolific_by_count(min: i64, pages: i64) -> Vec<BooksPerAuthor>;

#[query(filter = Book::id > $after, order_by = count() desc)]
fn per_author(after: i64) -> Vec<PerAuthorId>;

#[query(entity = Book, count, filter = pages is_null)]
fn without_pages() -> i64;
```

A query returning a model with aggregate fields (`Vec<M>`, `Option<M>`,
`M`, `Paged<M>` or `CursorPage<M>`) is grouped as the model is; it names no
joins, which the model declares, and names the model as `entity = M` only
to count its groups or check one exists (`#[query(entity = M, count, ..)]`,
a `bool` result). In its `filter`,
`having` and `order_by`, **a bare name is a field of the model, `alias::name`
a field of a joined part or a join under an alias, `Entity::col` a column of
the base or of a global join, and a call is an expression**. A path is read
by its spelling: when every segment before the column is in lower case, it
walks the model's handles (`customer::manager::name`); when one is a type
(a capital, `crate::`, `self::`, `super::`, a leading `::`), it names a
table, found by type among the base and the global joins; one condition
may hold all of them (`having = books > $min && sum(Book::pages) >= $pages`).
`count()`, `count(col)`, `count_distinct`, `sum`, `avg`, `min` and `max`
build aggregates. A `Paged<M>` result pages the groups. A query returning
an entity groups only with `having` and `count` (below); rows of the entity
sort by their columns only: an aggregate sort key there would group them,
and does not compile.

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
