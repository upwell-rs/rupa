Stores a struct as a PostgreSQL composite type, field by field. Only
PostgreSQL has composite types; plans refuse such a column elsewhere.

```ignore
#[derive(Composite, Debug, Clone, PartialEq)]
#[composite(schema = "sales", name = "address")]
pub struct Address {
    pub street: Option<String>,
    #[composite(rename = "zip code")]
    pub zip: Option<String>,
    pub status: Option<OrderStatus>,
}

select::<Order>().filter(Order::SHIP_TO.eq(address)).all();
```

- `name = ".."` is the PostgreSQL type, and `schema = ".."` the schema it
  is in; without one, the search path finds it. The type must exist, with
  the same fields in the same order: a database that has others is a typed
  error when a value is written or read, never a value in the wrong field.
- A field's name in the type is its name as written, or what
  `#[composite(rename = "..")]` on it says. Names must differ.
- Every field is an `Option` of a column type, since PostgreSQL cannot
  make a field of a composite `NOT NULL`. An enum and another composite
  are column types too.
- It implements `Composite`, `ScalarColumn`, `Comparable` and `FromRow`,
  so the struct is a column type: in an entity, as an id, in `eq`, `ne`,
  `in_`, `not_in` and `set`, as a selected column, and as an argument of a
  repository method. Two `NULL` fields are equal in a comparison, as
  PostgreSQL compares composite values. It is not `Ordered`.
