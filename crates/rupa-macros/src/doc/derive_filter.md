A reusable filter: a struct of criteria, each adding a condition. A plain
field is required and always adds it; an `Option` field adds it only when
it is `Some`.

```ignore
#[derive(Filter)]
#[filter(entity = Book)]
struct BookFilter {
    #[filter(eq = Book::shelf_id)] shelf: i64,                 // required
    #[filter(eq = Book::author_id)] author: Option<i64>,
    #[filter(ilike = title)] title: Option<String>,             // a field of `Book`
    #[filter(gte = published)] published_from: Option<NaiveDate>,
    #[filter(is_in = status)] statuses: Option<Vec<Status>>,    // empty: left out
    #[filter(is_in = tag, empty = match_none)] tags: Option<Vec<String>>, // empty: no row
    #[filter(is_null = retired_at)] retired: Option<bool>,      // `false`: IS NOT NULL
    #[filter(with = by_decade)] decade: Option<i32>,            // fn(&i32) -> condition
    #[filter(flatten)] dates: DateRange,                        // another filter
}

select::<Book>().filter(&filter).all();
```

- `#[filter(entity = Type)]` names the entity. Every field names its
  operator: `eq`, `ne`, `lt`, `lte`, `gt`, `gte`, `like`, `ilike`,
  `is_in` (with `empty = absent`, the default, or `empty = match_none`),
  `is_null` (an `Option<bool>`), `with = path::to::fn` or `flatten`.
  The value's type must match its column's; a borrowed field (`&'a str`,
  `Cow<'a, str>`, `&'a T`) compares as what it borrows, so the filter may
  take lifetimes. A compared field may also mention a type or const
  parameter: it is bounded to compare with its column (`ByEmail<&str>`
  and `ByEmail<String>` both fit a `String` column) and compares a clone
  of its value. `with` and `flatten` fields take the bounds the struct
  declares.
- The conditions of the set fields are ANDed; a filter with none set is
  no condition (`TRUE`).
- It implements `Filter` and `IntoExpr<bool>` (as does `&Self`), so it
  composes with other conditions and goes into `filter(&f)` and
  `#[query(filter = $f && ..)]`.
- A field of another entity (`eq = Author::name`) needs that entity
  joined: the filter then implements only `JoinFilter`, which joined
  builders take with `filter_by(&f)` and joined `#[query]`s with
  `filter = $f`. Every filter implements `JoinFilter`.
