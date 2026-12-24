Stores an enum without data as a column of labels: an enum type on
PostgreSQL, `ENUM(..)` on MySQL and `VARCHAR(256)` on SQLite.

```ignore
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[enum_value(schema = "sales", name = "order_status", rename_all = "kebab-case")]
pub enum OrderStatus {
    New,
    InProgress,                         // `in-progress`
    #[enum_value(rename = "on hold")]
    Paused,
}

select::<Order>().filter(Order::STATUS.eq(OrderStatus::Paused)).all();
```

- `name = ".."` is the PostgreSQL type, and `schema = ".."` the schema it
  is in; without one, the search path finds it. The type must exist.
  Without a `name`, a PostgreSQL column is `text`. MySQL and SQLite ignore
  both.
- A label is the variant's name as written. `rename_all = ".."` puts every
  name in one of serde's casings: `lowercase`, `UPPERCASE`, `PascalCase`,
  `camelCase`, `snake_case`, `SCREAMING_SNAKE_CASE`, `kebab-case` or
  `SCREAMING-KEBAB-CASE`. `#[enum_value(rename = "..")]` on a variant is
  its label exactly, whatever `rename_all` says.
- Labels must differ; a variant has no fields.
- It implements `EnumValue`, `ScalarColumn`, `Comparable` and `FromRow`,
  so the enum is a column type: in an entity, as an id, in filters, `in_`
  and `set`, as a selected column, and as an argument of a repository
  method. It is not `Ordered`: engines order enums differently, so `lt`,
  `le`, `gt`, `ge`, `min` and `max` don't compile on one.
- An enum a field stores as JSON needs no derive but serde's; mark the
  field `#[column(json)]`.
