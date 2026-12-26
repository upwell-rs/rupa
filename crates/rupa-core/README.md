# rupa-core

## Role

The sans-IO core: values, the query IR, the typed builder, and the relation, entity,
row, dialect, executor, transaction, pool and repository traits. Nothing here
opens a connection.

## Usage

Applications use it through the `rupa` facade. Execution comes in two modes
with the same names: `sync` (feature `sync`) and `asynchronous` (feature
`async`). Driver crates implement one mode's traits through `&self`:
`Executor` (run one statement), `TxConnection` (transaction control),
`Transactional` (four lines: `Tx::begin(self, options)`), `Pool` with
`pool_executor!`, and `Connect`. A driver whose native API needs `&mut`
serializes inside its executor; one whose client is shareable needs nothing.
Drivers also implement `defer_unlock` and embed `lock::LockState`, so that
advisory locks (each mode's `Locking` and `SessionLocking`) are released when their transaction ends and a dropped async session guard
is released before the next statement. They implement `poison` too, and
fail every statement and `clean` with `TxError::Poisoned` once
`LockState` is poisoned: by an interrupted lock operation, or by an async
`begin`, savepoint, `commit` or `rollback` cancelled in flight, whose
outcome is unknown. A PostgreSQL driver maps its `lock_timeout` error
for a timed wait through `LockState::timed_out`.

Every executor is an `Engine` naming its `Mode`: `sync::Executor`
requires `Immediate`, and `asynchronous::Executor` requires `Awaited`. From those, every
transactional engine is a `Connection`, the one trait repositories and
generic code use: `complete` a query, `run_statement` a rendered statement
and `begin_tx` a transaction, all returning futures. An `Immediate` connection's futures are already complete,
so sync code takes their value with `now`, without a runtime or boxing.
Executors are forwarded through `&`, `&mut`, `Box`, `Rc` and `Arc`.

Queries run with `query.execute(&connection)`, the prelude trait `Execute`.
That returns `Result<R, E>` on a sync connection and the executor's own
unboxed future of it on an async one: both modes call `Executor::run(query)`,
which a driver may override. References, transactions, pools, `SecureTx` and
`Blocking` forward it; erased handles (`Database`, `BoxExecutor`, `BoxTx`, a
`dyn` repository) run the default, and so does a wrapper of your own that
doesn't forward it. Repository methods
called on a concrete repository stay unboxed too. A call through the
repository trait boxes once, in a `RepoFuture`.

Streamed queries (`select::<E>().streamed()`, `.batches(size)`,
`.batched::<N>()`) run with the same `query.execute(&tx)` as any other query
(the prelude's `Execute`), on a `Portal`, which reads the result lazily as an `Iterator` or an `Unpin` `Stream` borrowing the
executor. Drivers implement `Portal::cursor` and hold the connection's
`tx::Gate` reading guard while a cursor lives, so other statements on it
fail with `TxError::Busy` at once (every driver today; one whose backend
can run a statement beside an open result may allow it later, #221); a statement that already passed its
check finishes before the cursor sends anything. Connections, transactions and checked-out connections
stream, and so do pools: a pool's result (`sync::PoolCursor`,
`asynchronous::PoolCursor`) checks a connection out on its first read and
owns it, in a `self_cell` with the cursor that borrows it, so it never
fails with `Busy`. A stream holds its pool connection until it's dropped.
`Database` and `BoxExecutor` stream through what they erase.

A repository's streamed methods return `RepoIter` or `RepoStream`
through the trait, boxed, and read the connection through `DynPortal`, a
`Portal` behind `&dyn` whose cursor is boxed once. Every executor lends
its own with `Executor::portal` (`Connection::sync_portal` and
`async_portal` in generic code): a driver's connection answers
`Some(self)`, and so does a pool; transactions, checked-out connections,
`SecureTx`, references, `Database` and `BoxExecutor` forward the answer of
what they hold, and `Blocking` answers `None`. A `SingleConnection` (and so
`Database::single`) lends its connection's: the cursor waits for the
connection and holds it until it is dropped, so other statements on it wait
too. Without one (`Blocking`, or a sync connection under an async
repository, whose cursor isn't `Send`), a streamed result fails at run time
with `TxError::CannotStream`, as its only item.
An erased `BoxTx` streams through the transaction it wraps the same way.
`PortalConnection` streams on a connection of either mode as a `Stream`,
which is how an async repository streams on a sync transaction. A
streamed method can open its result before it's read, by reading the
first row: a sync one returning `Result<impl Iterator, E>` when called, an
`async fn` returning `Result<impl Stream, E>` when awaited, so an error
opening it is the `Err` instead of the first item. An `async fn` returning
a bare `impl Stream` opens it when awaited too, keeping that error as its
only item.

Upserts are built as
`insert::<E>().values(&row).on_conflict(cols).do_update(cols)` (or
`do_update_set`, `do_nothing`). They produce one atomic statement, never a
read followed by a write. `Insert::check_conflict` refuses misuse with a
typed `ConflictError` before any backend sees the statement. See
`docs/upserts.md`.

Aggregates (`count`, `count_distinct`, `count_all`, `sum`, `avg`, `min`,
`max`) are typed expressions with one result type on every backend: counts
are `i64` (distinct from the `u64` of affected rows), integer sums
`Option<i64>`, decimal sums `Option<Decimal<P, S>>`, averages
`Option<f64>`. `group_by`, `having` and `column` group a select or a join; a model
with aggregate fields (`ModelSelect`) groups by the keys of what it reads
and decodes one row per group; `count()` of a grouped select counts its
groups, and `Paged` pages them. `Statement::check_sources` refuses an
aggregate outside the projection, `HAVING` and `ORDER BY`, and a column a
grouped select neither groups by, aggregates, nor determines by grouping
its table's whole primary key (`TableRef::primary_key`). See
`docs/aggregates.md`.

## Internal role

- `builder`, `expr`, `column`, `join` build `Query<R>` values; `ir` is what
  they produce and what renderers and the memory backend consume.
- `custom` holds `EnumValue`, the enums stored as labels, and `CustomType`,
  what such a column is: constant data that `SqlType::Custom` and
  `ColumnType::Custom` refer to. A bound label is an `EnumLabel`, which names
  its type and text without copying either.
- `model` holds `Model`, what `select::<M>()` takes (every entity is one),
  and `ModelSelect`, the select of a `#[derive(Model)]` struct. Its hidden
  `Part` and `Plan` build that select at run time from the derive's code:
  sources numbered from each part's base, nested parts' joins shifted onto
  it, presence columns ahead of a left-joined part. Aggregate fields are
  `ModelAggregate` handles, and a grouped model select is grouped by the
  keys of the tables it reads unless a `#[group_by]` field names its keys.
- `order` holds `Order<S>`, a sort key typed by the table it reads, so a
  statement refuses another entity's column at compile time.
- `filter` holds `Filter` and `JoinFilter`, what `#[derive(Filter)]`
  implements: a struct of optional criteria as one condition, `TRUE` when
  none is set, which the builders leave out of `WHERE`.
- `page` holds `Page`, an offset page, and `Paged`, a page with the total
  `COUNT(*) OVER ()` reads, counted by a second statement past the end
  (`Query::finish`, `exec::Step`). `cursor` holds `Cursor`,
  `CursorPage` and `CursorError`: a keyset page and the opaque position after
  its last row, checked against the query's sort keys before it runs. Sort
  keys must tell rows apart; over a join, a source whose unique key a join
  condition equates with fixed values (a child's referenced parent) needs no
  key of its own. The analysis is `const`, so `#[query]` runs it at compile
  time too.
- `aggregate` holds the typed aggregate functions;
  `ir::grouping` checks where aggregates stand and what a grouped select
  reads.
- `key` holds `IdArg`, the keys by-id lookups accept: the id, or a borrowed
  form of it (`&str`, `&[u8]`, a tuple of keys). A key its id cannot hold
  refuses the query with `ResultError::Key` before it runs.
- `byte_forms` holds what makes `Vec<u8>` and `bytes::Bytes` one column
  type: whichever the entity's field has, comparisons, `set`, ids and write
  shapes take either, `&[u8]` or a reference to one of them. `Value::Bytes`
  holds a `Bytes`, so a value moves into a field of either type without a
  copy.
- `schema` is the dialect-free DDL model (tables, columns, keys, indexes)
  that migration plans hold, with builders from literals or entity metadata.
- `fetch` holds the streamed item shapes (`Fetch`, `Batch`, `Rows`) and
  the decoders (`Decode`, `DecodeStream`) every streamed result shares;
  `portal` holds the two `Portal` traits and their forwarding; `repo`
  holds `RepoFuture`, `RepoIter` and `RepoStream`, what repository traits
  return.
- `exec`, `tx`, `pool`, `security` are the runtime contracts. Each keeps its
  sync half in a `sync` submodule and its async half in an `asynchronous`
  one; the `sync` and `asynchronous` modules at the root re-export them
  under the same names. `connection` unifies both modes as `Connection`,
  and `repo` holds `DynRepository`, what `#[repository]` builds on.
- `erased` and `registry` (behind `dynamic`) erase executors and pools for
  run-time driver selection.
- `config` is the serde-friendly `DbConfig` every driver's `connect` reads.
- `pool::r2d2` / `pool::deadpool` and the `r2d2_pool!` / `pool_executor!` /
  `blocking_driver!` macros are glue the driver crates share.

## Feature flags

| feature | adds |
|---|---|
| `chrono`, `uuid` (default) | date/time and UUID `Value`s and column types; `chrono_text` |
| `decimal` | `Decimal<P, S>`, exact decimals on `rust_decimal` (at most 28 digits), and `Value::Decimal` |
| `sync` | the `sync` module: sync executors, transactions, pools, `Immediate` and `now` |
| `async` | the `asynchronous` module: async executors, transactions, pools, `BoxFuture`; with `sync`, `Blocking` |
| `dynamic` | each enabled mode's boxed executors and the `registry` (`Registry`, `Driver`, `Database`) (implies `async`) |
| `r2d2` | `pool::r2d2`: builder, status and the `r2d2_pool!` macro for sync drivers (implies `sync`) |
| `deadpool` | `pool::deadpool`: builder, checkout, status and `Expiry` for async drivers (implies `async`) |
