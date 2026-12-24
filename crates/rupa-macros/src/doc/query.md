A sans-IO query from a declared signature: `fn f(args) -> R;` becomes
`fn f(args) -> Query<R>`.

```ignore
#[query(filter = email == $email)]
fn by_email(email: &str) -> Option<User>;

#[query(filter = active == $active && prefs.theme == $theme,
        order_by = created_at desc, limit = 50)]
fn active_by_theme(active: bool, theme: &str) -> Vec<User>;

#[query(sql = "SELECT .. FROM users WHERE email = $email")]
fn raw_by_email(email: &str) -> Vec<User>;
```

Without `entity = Type`, the rows are the return type's: an entity, or
a `#[derive(Model)]` struct, whose joins and aggregates the query reads
as `select::<Model>()` does. The qualifier of `path::column` is read by
its spelling, as Rust spells fields and types:

- **every segment in lower case** (or starting with `_`): a walk
  through the model's handles, one joined field or alias per step
  (`customer::manager::name`), lowered to field accesses that rustc
  checks;
- **anything else**, a segment that starts with a capital, `crate::`,
  `self::`, `super::` or a leading `::`: a type, naming a table, the base
  or a global join without an alias, found by type (`Order::placed`,
  `crate::schema::Order::placed`; also a column the model has no field
  for; on an entity's rows, the entity's own `User::email`).

A table spelled in lower case, or a field in upper case, is read the
other way, and rustc reports the field or the type it can't find.
`having` takes the model's aggregate fields:

```ignore
#[query(filter = customer::manager::name == $boss, order_by = when desc)]
fn under(boss: &str) -> Vec<Summary>;

#[query(filter = Order::reviewed_by is_null && Line::qty > 1)]
fn unreviewed() -> Vec<Summary>;

#[query(having = lines > 2, order_by = lines desc)]
fn busy() -> Vec<OrderTotals>;
```

A function returning `impl Iterator` or `impl Stream` streams: its
result is `Query<impl Iterator<Item = ..>>` (or `Stream`), and
`.execute(&tx)` reads it as the caller goes. The entity is the item
type; `Vec<T>` items are batches sized by `batches = $param` (a
`NonZeroUsize` argument) or `batches = n`, and `Batch<N, T>` items
batches of `N`:

```ignore
#[query(filter = active == true, order_by = id)]
fn active() -> impl Iterator<Item = User>;

#[query(order_by = id, batches = $size)]
fn in_batches(size: NonZeroUsize) -> impl Stream<Item = Vec<User>>;

#[query(order_by = id)]
fn in_pairs() -> impl Iterator<Item = Batch<2, User>>;
```

A query function runs nothing, so it has no result to open: unlike a
repository method, it can't return `Result<impl Iterator, E>` or
`Result<impl Stream, E>`.

Generated code refers to `::rupa` (the facade crate); `crate = path` in
the attribute names another root, e.g. `#[query(crate = rupa::core, ..)]`.
In a repository, set it on `#[repository]` instead.
