# Filters and pagination

Search screens take a handful of criteria, most of them optional. Each set
criterion adds a condition and each unset one adds nothing. `#[derive(Filter)]`
turns a struct of criteria into that condition, typed against the entity's
columns. An `Option` field is optional; a plain field is required and always
adds its condition, for criteria every search has, such as the tenant.

## Deriving a filter

```rust
use rupa::prelude::*;

#[derive(Debug, Default, Filter)]
#[filter(entity = Book)]
pub struct BookFilter {
    #[filter(eq = Book::shelf_id)]                // required: always applied
    pub shelf: i64,
    #[filter(eq = Book::author_id)]
    pub author: Option<i64>,
    #[filter(ilike = title)]                      // a field of `Book`
    pub title: Option<String>,
    #[filter(is_in = status)]                     // empty list: no condition
    pub statuses: Option<Vec<Status>>,
    #[filter(is_in = tag, empty = match_none)]    // empty list: no row
    pub tags: Option<Vec<String>>,
    #[filter(is_null = retired_at)]               // Some(true): IS NULL
    pub in_print: Option<bool>,
    #[filter(with = published_in)]                // any condition
    pub year: Option<i32>,
    #[filter(flatten)]                            // a nested filter
    pub pages: PageRange,
}

fn published_in(year: &i32) -> Expr<bool, Book> {
    Book::YEAR.eq(*year)
}
```

`#[filter(entity = E)]` names the entity, and every field names its operator.
Nothing is inferred from field names.

| Operator | Condition | Field type |
|---|---|---|
| `eq`, `ne`, `lt`, `lte`, `gt`, `gte` | `column op value` | `T` comparable with the column, or `Option<T>` |
| `like`, `ilike` | `column LIKE value`, case-insensitive for `ilike` | `String`, or `Option<String>` |
| `is_in` | `column IN (..)` | `impl IntoIterator` of comparable values, or an `Option` of one |
| `is_null` | `IS NULL` when `true`, `IS NOT NULL` when `false` | `bool`, or `Option<bool>` |
| `with = path::to::fn` | what `fn(&T) -> impl IntoExpr<bool>` returns | `T`, or `Option<T>` |
| `flatten` | the nested filter's condition | a filter, or an `Option` of one |

The column is written `Entity::field`, or just `field` for a field of the
filter's entity. A plain field always adds its condition; an `Option` field
adds it only when set. A value of the wrong type, an unknown column and a
missing operator are compile errors. `ilike` is
`rupa-dsl-std`'s `ilike`: native `ILIKE` on PostgreSQL, `LOWER(..) LIKE
LOWER(..)` elsewhere.

### Empty lists

An empty `is_in` list on an `Option` field is treated as absent by default, so
a search form with no status ticked shows every status. On a required (plain)
field an empty list matches no row by default (`IN ()` is rendered as
`FALSE`), as a list that restricts should, such as the ids a user may see.
`empty = match_none` and `empty = absent` choose either rule explicitly on
either kind of field.

### What an empty filter is

The conditions of the required and set fields are ANDed in field order. A
filter with no required field and no field set is no condition: `TRUE`, which every builder leaves out of the `WHERE`
clause. `AND` treats it as its identity and `OR` with it is `TRUE`, so an
empty filter ORed with another condition matches every row. That is the same
as an empty `AND`. An empty filter in a `delete` or `update` matches every
row.

## Using a filter

A filter over one entity is a boolean expression of that entity
(`&BookFilter: IntoExpr<bool>`), so every statement takes it:

```rust
let books = select::<Book>().filter(&filter).order_by(Book::ID.asc()).all();
let either = select::<Book>().filter(filter.condition().or(Book::FEATURED.eq(true)));
let maybe = select::<Book>().filter_opt(search.then(|| Book::TITLE.like(pattern)));
```

`filter_opt(None)` adds nothing, and `filter_opt(Some(c))` is `filter(c)`.

In `#[query]`, a `$parameter` used as a whole condition is a filter. It is
borrowed and ANDed with the rest:

```rust
#[query(filter = $filter && published == true, order_by = id)]
fn search(filter: &BookFilter) -> Vec<Book>;
```

## Filters over joins

A field may read a joined entity's column (`#[filter(eq = Author::name)]`).
Such a filter is a join filter: it implements only `JoinFilter`, and it works
only where every entity it reads is joined. A filter used without the join it
needs is a compile error.

```rust
#[derive(Debug, Default, Filter)]
#[filter(entity = Book)]
pub struct ByAuthor {
    #[filter(eq = Author::name)]
    pub author_name: Option<String>,
    #[filter(flatten)]
    pub book: Option<BookFilter>,
}

let rows = select::<Book>()
    .inner_join_on::<Author>(rupa::on!(Author::id == Book::author_id))
    .filter_by(&by_author)
    .all();

#[query(inner_join = Author on Author::id == Book::author_id, filter = $filter)]
fn by_author(filter: &ByAuthor) -> Vec<(Book, Author)>;
```

Each column is read from its entity's source in the join, found by type.
Every derived filter is also a join filter, so a plain `BookFilter` works in a
join of `Book` too. An entity joined twice (a self-join) is ambiguous; filter
such a join with conditions over the source handles instead.

A `with` function's condition reads its entity's columns without a source, so
a filter with a `with` field works in a join only when its entity is the
join's first source. A plain filter cannot flatten a join filter; derive the
outer filter with the joined field instead.

## Offset pages

`Page { limit, offset }` is a `LIMIT` and an `OFFSET` taken together.
`Page::first(20)`, `Page::number(3, 20)` (pages count from 1) and
`page.next()` build them; `.page(page)` on a builder and `page = $p` in
`#[query]` apply one.

```rust
let rows = select::<Book>().order_by(Book::ID.asc()).page(Page::number(3, 20)).all();

#[query(filter = $filter, order_by = id, page = $page)]
fn search(filter: &BookFilter, page: Page) -> Vec<Book>;
```

Offset pages are only stable over an `order_by` that ends in a unique key,
and the database still reads every skipped row. `page` replaces `limit` and
`offset`; `#[query]` refuses them together.

## Pages with a total

`Paged<T> { items, total, page }` is one page and the number of rows the
query matches over every page, for a "page 3 of 12" display. A builder ends
with `.paged()`, usually after `.page(page)` (or `.limit(n)`); in `#[query]`,
a `Paged<T>` result usually takes `page = $p` (or `limit` and `offset`).
Without a limit the page is every row from the offset on, with the same
total, and its `page.limit` is `u64::MAX` (a limit past `i64::MAX` already
means no bound).

```rust
#[query(filter = $filter, order_by = id, page = $page)]
fn search(filter: &BookFilter, page: Page) -> Paged<Book>;

let found = select::<Book>()
    .filter(&filter)
    .order_by(Book::ID.asc())
    .page(Page::number(3, 20))
    .paged()
    .execute(&db)?;
let more = found.has_next();
```

The total is a window column, `COUNT(*) OVER ()`, selected after the page's
columns, so it counts the rows the page was cut from in the same statement
and the same snapshot:

```sql
SELECT "id", "title", COUNT(*) OVER () FROM "books" WHERE .. ORDER BY "id" LIMIT $1 OFFSET $2
```

A page past the end has no row to carry the total. Then `execute` runs a
second statement, `SELECT COUNT(*)` with the same filter and joins and no
order, limit or offset, on the same executor: inside a transaction, on the
same transaction. On a pool the two statements can run on two connections,
so a write between them can make the total differ from the rows by what it
changed. The first page of a positive limit needs no second statement: if
it is empty, nothing matches.

`total` is an `i64`, like every `COUNT` in rupa (`count()`, `#[count]`
fields). Joins page with a total too (`Paged<(Book, Author)>`, or a
`#[derive(Model)]` over a join), and so do grouped queries: a model with
aggregate fields (`select::<M>().page(page).paged()`, or a `Paged<M>`
result in `#[query]`) pages its groups. Windows run after
`GROUP BY` and `HAVING`, so `COUNT(*) OVER ()` counts the groups, and the
count past the end wraps the grouped select (`SELECT COUNT(*) FROM (..) AS
"counted"`).

A `Paged` query takes no cursor: a cursor page has no offset, so a page and
total of it mean nothing. `#[query]` refuses `after` with a `Paged<T>`
result, and so `count`, whose one number is not a page; a builder with
`after` fails before it runs with `ResultError::Paged(PagedError::AfterCursor)`.

Code that runs statements itself, rather than through `execute`, finishes a
query with `Query::finish`: it returns the result, or the count statement to
run next (`Step::Then`). `Query::decode` alone refuses a page it cannot
count with `PagedError::Uncounted`.

## Cursor pages

A keyset cursor starts the next page after the last row of this one, so a
deep page costs the same as the first and rows inserted meanwhile neither
repeat nor go missing. `.after(cursor)` and `.limit(n)` on a builder, then
`.cursor_page()`, give a `Query<CursorPage<T>>`; in `#[query]`, `after =
$cursor` with `limit` and a `CursorPage<T>` result.

```rust
#[query(order_by = published desc, order_by = id, after = $after, limit = 20)]
fn newest(after: Option<&Cursor>) -> CursorPage<Book>;

let page = newest(None).execute(&db)?;
let more = match &page.next {
    Some(next) => newest(Some(next)).execute(&db)?.items,
    None => Vec::new(),
};
```

`CursorPage { items, next }` holds at most `limit` rows and, when more rows
follow, the cursor of the last one. The query fetches `limit + 1` rows to
know. A `Cursor` is opaque URL-safe text (`Display`, `FromStr`, serde) that
encodes the sort-key values of a row. Those values are always bound as
parameters, never written into SQL.

The `order_by` keys must hold the primary key or a unique key whose columns
are `NOT NULL`, so no two rows share a position. In `#[query]` that is a
compile error, over joins and groups below as well. A builder's query is
refused when it is built, before it runs, with `CursorError::NotUnique`,
and so is a `#[query]` one whose join compile time cannot see: a condition
that is a `$param` filter, or an entity spelled differently from its join. JSON columns cannot be sort keys of a
cursor.

A join pages by cursor too. Its keys are columns of any source, and must
fix the row of every source: a joined row is one row of each (or `NULL`s
where a left join found none), so together those rows tell any two apart.
A left-joined key is nullable. A `#[derive(Model)]` needn't read its keys:
a key it lacks is selected after its fields.

The keys fix a source's row when they hold its primary key or a unique key
of `NOT NULL` columns, or when a join condition equates such a key with
values that are fixed (functional dependence). A child joined to the parent
its foreign key references, through a declared relation or an `on` that
equates the reference with the parent's key, therefore pages by the
child's key alone:

```rust
let page = select::<Review>()
    .join::<Item>()
    .inner()
    .order_by(|(review, _)| review.col(Review::ID).asc())
    .after(cursor.as_ref())
    .limit(20)
    .cursor_page();
```

- An `INNER JOIN` and a `LEFT JOIN` both qualify. Each child row meets at
  most one parent row, because the parent's key is unique. A left join
  then adds a single row of `NULL`s where nothing matches, never a second
  row. A left join's condition must read only fixed columns of the earlier
  sources, so whether it matches is fixed as well.
- Dependence follows chains: a chapter's key fixes its book, and the
  book's reference fixes its author.
- It never runs from a parent to its children. `Item ⋈ Review` sorted by
  the item's key alone is refused, as an item has many reviews. The item's
  key with a review's key, or with a key unique within the item (a unique
  `(item_id, n)`), is enough.
- An inner join that equates a nullable unique key counts too, since
  `NULL` never equals anything.

```rust
let page = select::<Item>()
    .join::<Review>()
    .left()
    .order_by(|(_, review)| review.col(Review::STARS).desc())
    .order_by(|(item, _)| item.col(Item::ID).asc())
    .order_by(|(_, review)| review.col(Review::ID).asc())
    .after(cursor.as_ref())
    .limit(20)
    .cursor_page();
```

Groups page by cursor over the fields of their model, a
`#[derive(Model)]` with aggregate fields. The keys must fix every grouping key, as the groups' values of
those are what tells them apart. A grouping key is fixed when it is a sort
key, or a column of a source the sort keys fix as above. For example,
groups by a review's `item_id` and the joined item's name sort by
`item_id` alone. A key may be an aggregate; then the
condition after the cursor reads it, and goes in `HAVING` with the query's
own `having`, instead of `WHERE`.

The condition after a cursor is a row-value comparison (`(a, b) > ($1, $2)`)
when every key sorts in the same direction and none is nullable. Otherwise
it expands to `a > $1 OR (a = $1 AND b > $2)`. A nullable key follows the
PostgreSQL order on every backend: `NULL`s last ascending and first
descending.

A cursor carries a fingerprint of its tables, how they are joined (or the
fields of its groups) and its sort keys, and a checksum.
Running it with another order, or after it was altered or truncated, fails
before anything runs with `ResultError::Cursor`: `OtherQuery`, `Malformed`,
or a key count or type that does not match. The checksum catches mistakes,
not forgery; a cursor is a position, not a credential, so filter by what the
caller may see. The fingerprint does not cover the filter, so a cursor can
continue a search whose criteria changed.

A cursor page has no total; a `Paged<T>` is an offset page.
