# rupa-macros

## Role

Derive and attribute macros: `#[derive(Entity)]` with its entity capabilities
(among them the entity's own write shapes), the write-shape derives `#[derive(Insertable)]` and `#[derive(Updatable)]`,
`#[derive(Model)]`, `#[derive(Filter)]`, `#[derive(EnumValue)]`, `table!`, `schema_change!`, `#[query]`, `#[repository]`, `on!` and
`#[rupa::dsl::function]`. A DSL function may take type parameters with
defaults (`fn lower<T: Text = String>(s: Expr<T>) -> Expr<T>`): they type the
builder, and its one lowering runs at the defaults. The generated builder
takes any argument convertible to each parameter's type and returns an
expression of the merged scope of its arguments (`lower(User::EMAIL)` reads
`User`), so calls fit the statements and joins their arguments fit; the
function body works on unscoped expressions and needs no change. The body
never sees a bound value: an `Expr<T>` argument's values reach it as
parameter slots. A parameter that isn't an `Expr<T>` (`&str`, `&[u8]`, or a
column type such as `i64`) is a constant of the statement, which the body
reads to choose its SQL.

## Usage

Through the `rupa` facade (`use rupa::prelude::*`). Generated code refers to
`::rupa::__macro_support`.

`#[derive(Entity)]` emits one typed column handle constant per field, named
in uppercase (`created_at` becomes `User::CREATED_AT`), and the constant
`Relation::COLUMNS` metadata. A field's type says how it is stored: it must
be a column type (one implementing `ScalarColumn`), and any other type does
not compile. A JSON column is always written, in one of two ways that make the
same column: `prefs: Json<Prefs>`, or `#[column(json)] prefs: Prefs` for a
`Serialize + DeserializeOwned` type. An `Option` of either stores `None` as SQL
`NULL`. Built-in scalar types written by name (`i64`, `String`, `Vec<u8>`,
`Uuid`, `DateTime<Utc>`, ..., and `Option` of them) get `Scalar` written
directly, so editors resolve their handles exactly; for other types the kind
is read from `ScalarColumn::KIND`. `Uuid` and the chrono types need rupa's
`uuid`/`chrono` features (on by default); without them, such a field fails as
"not a column type" unless marked `#[column(json)]`.

`Vec<u8>` and `bytes::Bytes` are the same column (`BYTEA`, `LONGBLOB`,
`BLOB`). A field of a write shape or a filter takes any form of its bytes,
whichever of the two the entity has: `Vec<u8>`, `Bytes`, `&Vec<u8>`,
`&Bytes`, `&[u8]` or `Cow<[u8]>`, and an `Option` of it for a nullable one.

`#[derive(EnumValue)]` makes an enum without data a column type, stored as its
variants' labels ([Enums](../../docs/migrations.md#enums)). It emits
`EnumValue`, `ScalarColumn`, `Comparable` and `FromRow`, with each label a
constant, and refuses duplicate labels, unknown casings and variants with
fields. It leaves out `Ordered`, so range comparisons and `min`/`max` don't
compile on an enum. An enum
that derives only serde's traits is stored with `#[column(json)]`.

An entity has no read-by-id or write surface until `#[entity(..)]` names a
capability: `get`, `insert`, `update_columns` or `delete`, each one
marker trait impl (`CanGet`, `CanInsert`, `CanUpdateColumns`, `CanDelete`).
`insert` also makes the entity an insert shape for itself (whole rows), and
`update` makes it an update shape for itself (whole rows written back by id).
`#[derive(Insertable)]` and `#[derive(Updatable)]` declare the other write
shapes, on input structs and patches (`#[insertable(entity = Book)]`), and
refuse an entity, pointing at the flag; inserting through a shape also needs
`insert`. The `Entity` derive's docs hold the full table.

`#[derive(Entity)]` and `table!` also emit a handle struct,
`{Entity}Fields`, with one field per column, which `#[derive(Model)]`
resolves its field names through: a misspelled column is rustc's own
`no field` error. It sits in an anonymous `const _` block, so it adds no
name to the module and is reached only as `<Entity as Handles>::Fields`;
a model's own handle struct is emitted the same way. A model (see the derive's docs and
[docs/design/joins.md](../../docs/design/joins.md)) reads columns of its
base and of global joins, and whole entities or nested models joined to
one of its fields, in one `SELECT`; `select::<Model>()` builds it, and its
closures read the model's handles (`|o| o.customer.name.eq("Ada")`).
Aggregate fields (`#[count]`, `#[sum(Line::qty)]`, ..) group the select by
the keys of the tables its other fields read, or by its `#[group_by]`
fields, and `having` takes them. A join may be `on` a condition, whose
paths walk the model's aliases (`boss::id`) or name a table by type, and
`#[from(alias::column)]` reads a global join's alias. A `#[query]` without `entity = ..`
reads the model its return type names (`-> Vec<Summary>`): a path through
its joins (`customer::manager::name`) lowers to field accesses on the
handle structs, so rustc reports a misspelled step, a table path
(`Order::placed`, `Line::qty`) reads the base or a global join without an
alias, found by type, and `having` takes the model's aggregate fields.

Several `#[id]` fields (up to four) make a composite key: `Entity::Id` is the
tuple of their types in field order, and `get`, keyed writes and by-id
repository methods take a tuple key, borrowed part by part
(`get::<Entry>(&("main", "a.b"))`). A composite key is never generated, and
a patch's `#[id]` fields must be all of the entity's, in its order.
`#[entity(foreign_key(fields = (a, b), references = E, relation = name))]`
declares a foreign key of several fields onto `E`'s composite key: each
field is checked against the matching part of `E::Id` (its type or an
`Option` of it), `Table::of` renders it, and `name()` is the relation for
joins, which join on every part. A single `#[column(references = E)]` onto a
composite key is a compile error.

`rupa::table!(Accounts = "accounts" { #[id] id: i64, nick: Option<String> })`
declares a table with no row type: a unit marker implementing `Relation`, and
the same handle constants and `ColumnMeta`s the derive emits. It takes
the derive's `#[id]` and `#[column(..)]` attributes (parsed by the same code)
and refuses every other attribute. `table!(.. as Row { .. })` also emits the row struct with the entity derives,
and makes the marker an alias of it, for migrations that read rows. See the
migration guide for the rest of its grammar.

`rupa::schema_change! { pub CreateTags; up { .. } down { .. } }` (with rupa's
`migrations`) is a migration written as steps, one call per file. It is read by
`rupa-schema-syntax`, as `rupa-build` reads the same file, and expands to a
`PlannedMigration` of one `Plan` builder call per step. The types of columns
stay the author's tokens, and each is checked to be the column type its name
says, which is all the build script knows of it. Attributes and doc comments on
a step belong to the generated entity: they become the struct's
`ENTITY_ATTRIBUTES`, and no part of the plan or its checksum.

Repository traits are dyn-compatible, so they work as `Arc<dyn Trait>`, which
DI frameworks inject. In the trait, an `async fn` returns
`RepoFuture<'rupa, Result<R, E>>`, one boxed `Send` future, and every elided
input lifetime of the method becomes `'rupa`. Each trait gets one repository
type, `{Trait}Repo<C>`, over any `Connection` `C`; query methods take `&self`.
`{Trait}Repo<C>` also has inherent methods of the same names that return
unboxed `impl Future + Send`, so calls on a concrete repository don't box;
only calls through the trait do. `repo.open_tx(options)` branches the
repository into a transaction and `repo.tx(&tx)` puts it on an open one. The
trait also gains `tx`, returning a `RepoOn` that borrows the connection, so
`Arc<dyn Trait>` runs on a transaction without allocating a repository.

A method whose statement doesn't depend on its values builds it once, in a
`static` beside the trait, and renders it once per dialect; each call binds
its arguments, borrowed. A `$param` that shapes the statement (a whole
filter, an `in` list, a DSL function's argument, `limit`/`offset`, `page`,
`after`, `batches`) keeps it built per call, as do streams, writes, `Paged`
and `CursorPage` results and generic methods. `rupa::verify!(Trait)` in a
test renders every statement built once for every SQL dialect; see
[docs/design/caching.md](../../docs/design/caching.md#statements-built-once).

A plain `fn` returning `impl Iterator<Item = Result<T, E>>` (in a sync
repository) or `impl Stream<Item = Result<T, E>>` (in an async one)
streams its rows: `Vec<T>` items take `batches = $param` or `batches = n`,
`Batch<N, T>` items their `N`. In the trait it returns a boxed `RepoIter`
or `RepoStream` borrowing `'rupa`, which every input lifetime of the
method becomes (as an `async fn`'s do), so a mock's iterator may borrow
its arguments; `{Trait}Repo<C>`'s own method returns the unboxed
iterator or stream. Connections, transactions and pools stream; on a pool
the stream checks a connection out on its first read, and a stream holds its pool connection until it's dropped. Through
the trait, a connection that can't lend its portal (`Blocking`, or a sync
connection under an async repository) yields one `TxError::CannotStream`;
a `SingleConnection` and `Database::single` stream, holding the connection
until the stream is dropped; `Blocking` gets a
"can't stream rows" error from the unboxed method. A free `#[query]` function streams the
same way: `fn open() -> impl Iterator<Item = Task>;` becomes
`fn open() -> Query<impl Iterator<Item = Task>>`.

A streamed method can open its result before it's read instead: it sends
the statement and reads the first row, which is decoded then and yielded
first (a decode error stays an item), and an empty result is an empty
iterator or stream.

| form | opens | an error opening it (a statement error, `TxError::Busy`, a pool's checkout, `TxError::CannotStream`) | in the trait |
|---|---|---|---|
| sync `fn m(&self, ..) -> Result<impl Iterator<Item = Result<T, E>>, O>` | when called | the `Err` | `Result<RepoIter<'rupa, Result<T, E>>, O>` |
| `async fn m(&self, ..) -> Result<impl Stream<Item = Result<T, E>>, O>` | when awaited | the `.await`'s `Err` | `RepoFuture<'rupa, Result<RepoStream<'rupa, Result<T, E>>, O>>` |
| `async fn m(&self, ..) -> impl Stream<Item = Result<T, E>>` | when awaited | the stream's only item | `RepoFuture<'rupa, RepoStream<'rupa, Result<T, E>>>` |

An async repository never returns `impl Iterator`, awaited or not, since
reading it would block, and a plain `fn` can't return
`Result<impl Stream, O>`: opening a stream awaits its first row. A free
`#[query]` function runs nothing, so it has no result to open, and
`Result<impl Iterator, E>` is refused there.

A query method can't be named like one of the repository type's own methods:
`new`, `connection`, `into_connection`, `tx`, `open_tx`, `commit` or
`rollback`.

On an `impl Trait for Type` block, `#[repository]` rewrites each `async fn`
into the trait's `RepoFuture` signature, and each `fn` returning
`impl Iterator` or `impl Stream` into its `RepoIter` or `RepoStream`
(in a `Result` for `Result<impl Iterator, O>`, in a `RepoFuture` for an
`async fn`), so
hand-written implementations and mocks write `async fn` and return any
iterator or stream (a mock's `Vec`, say); without it, they return
`RepoFuture::new(async move { .. })` and `RepoIter::new(..)`. There it takes no option except `crate = path`.

Generated code names `::rupa`. Every macro takes `crate = path` to name
`path` instead: `rupa::core` for a crate that depends on `rupa-core` directly,
or wherever the crate re-exports rupa.

| Macro | Where `crate = path` goes |
|---|---|
| the derives | `#[rupa(crate = path)]` on the item |
| `table!` | `#[rupa(crate = path)]` before the marker |
| `schema_change!` | `#[rupa(crate = path)]` before the name |
| `on!` | `#[rupa(crate = path)]` before the condition |
| `#[repository]` | `#[repository(crate = path)]`, covering its methods |
| `#[query]` on a free function | `#[query(crate = path, ..)]` |
| `#[dsl::function]` | `#[dsl::function(crate = path)]` |

A `#[query]` inside a repository takes the repository's root and rejects its
own `crate = path`.

`#[entity(unique_keys(field, (a, b), "name" = (a, b)))]` declares the
entity's unique keys besides the primary key (`Relation::UNIQUE_KEYS`).
Declaring the list promises that it is complete. MySQL needs that promise
before it can upsert, and the memory backend enforces the keys. An empty
`unique_keys()` is that same promise: the primary key is the only key. A
key repeated (as a set of fields), a field repeated within a key, the
primary key itself, and a constraint name used twice are compile errors.
`#[query(upsert, on = (a, b) | on_constraint = "name", update = (c) | do_nothing [, returning])]`
declares an upsert method, with at most 8 distinct fields in `on` or
`update`. It returns `u64`, `bool`, `Upserted` (one row only, without
`returning`), or the stored row(s). The entity is the parameter's type
unless `entity = T` names it, as a companion struct must. See
`docs/upserts.md`.

`#[derive(Filter)]` on a struct of criteria (plain fields required, `Option`
fields optional), with
`#[filter(entity = E)]`, implements `Filter` and `IntoExpr<bool>` (for `&T`)
in `E`'s scope, and `JoinFilter` for any join whose sources hold every entity
its fields read. A field with a joined entity's column (`eq = Author::name`)
makes it a join filter only. Each field names its operator (`eq`, `ne`, `lt`,
`lte`, `gt`, `gte`, `like`, `ilike`, `is_in` with `empty = absent |
match_none`, `match_none` by default on a required list, `is_null`, `with = path`, `flatten`); a plain field always adds
its condition, an unset `Option` field adds none, and a filter that adds none
is `TRUE`. In `#[query]`, a `$param`
used as a whole condition is such a filter, borrowed. See `docs/filters.md`.

`#[query]` pages with `page = $p` (a `Page`: limit and offset) or with
`after = $cursor` and `limit` on a `CursorPage<T>` result. A cursor page's
`order_by` must hold the primary key or a unique key of `NOT NULL` columns
(a compile error otherwise). Over a join it must fix every
source, holding such a key or reaching it through a join condition: a
child's key alone fixes the parent its foreign key references. Over a model
with aggregate fields it must fix every grouping key, where a key may be an
aggregate read in `HAVING`; a model's keys are checked when the query is
built, before it runs. `after` takes no `offset` or `page`. A `Paged<T>`
result is the page and the total of every page, read from
`COUNT(*) OVER ()`: of rows, or of groups for a model with aggregate
fields; without a limit it is every row from the offset on. It takes no
`after` or `count`.

A `#[derive(Model)]` with aggregate fields declares one row per group:
each field is a grouping key (`#[group_by(Author::name)]`), a column its
table's grouped primary key determines (`#[from(Author::name)]` beside
`#[group_by(Author::id)]`), or an aggregate (`#[count]`, `#[count(col)]`,
`#[count_distinct(..)]`, `#[sum(..)]`, `#[avg(..)]`, `#[min(..)]`,
`#[max(..)]`), and a field whose type is not the expression's fails to
compile. Each field's handle renders as its expression. A `#[query]`
returning such a model groups as the model does; there, a bare name in
`having` or `order_by` is a field and a call (`count(Book::id)`) an
aggregate, and one expression may mix both. `#[query(count, filter = ..)]`
returns an `i64`, the number of groups with `having`. See
`docs/aggregates.md`.

Raw `#[query(sql = "...")]` statements use `$name` parameters outside quotes
and comments. Backslashes immediately before a closing or escaped quote are
rejected because their meaning depends on the database and session settings.
Bind such values as parameters, or use SQL's doubled quotes for literal quotes.

## Internal role

- `model` reads entity attributes; `entity`, `capability` (the write
  shapes), `read_model` (`#[derive(Model)]`) and `filter` emit the derives;
  `capability` also parses and emits the entity capabilities named in
  `#[entity(..)]`.
- `dsl` parses the filter grammar shared by `#[query]` and `on!`.
- `query` turns a declared signature into a `Query<R>` builder expression
  (`attr` grammar, `ctx` filter codegen, `join`, `crud`, `raw` SQL).
- `schema_change` turns the steps `rupa-schema-syntax` read into `Plan` builder
  calls (`checks` holds the assertions on column types).
- `repository` generates the repository type over a connection from its `#[query]` methods.

## Feature flags

| feature | adds |
|---|---|
| `sync` | plain `fn` methods in `#[repository]` (set by the facade's `sync`) |
| `async` | `async fn` methods in `#[repository]` (set by the facade's `async`) |
