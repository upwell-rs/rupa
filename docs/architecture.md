# Architecture: how a query flows

This is the map of the workspace: which crate owns what, and what happens,
file by file, between calling a repository method and getting rows back.

## Layers

```mermaid
flowchart TB
    app["your crate<br/>#[derive(Entity)] · #[repository] · #[query]"]
    macros["rupa-macros<br/>proc-macros: generate builder calls"]
    facade["rupa (facade)<br/>re-exports, cargo features, registry()"]
    core["rupa-core (sans-IO)<br/>Value · IR · Query&lt;R&gt; · builder · traits"]
    sql["rupa-sql<br/>IR → SQL + params · render cache"]
    dsl["rupa-dsl-std<br/>built-in DSL functions"]
    drivers["driver crates<br/>tokio-postgres · postgres · rusqlite · mysql · sqlx · memory"]
    db[("database")]

    app --> facade
    app -. expands via .-> macros
    facade --> core & sql & dsl & drivers
    drivers --> core
    drivers -- "SQL drivers" --> sql
    drivers --> db
```

- **`rupa-core`** never does IO. It defines the data (`Value`, the IR in
  `ir.rs`, `Query<R>`), the typed builder that produces it, and the traits a
  driver implements (`Executor`, `TxConnection`, `Pool` and their async
  twins).
- **`rupa-sql`** turns a `Statement` into SQL text plus bound parameters for
  one dialect. Only SQL drivers use it; the memory backend evaluates the IR
  directly.
- **Driver crates** run statements and decode rows. Each one is small:
  binding (`Value` → driver type), reading (driver row → `Value`), its error
  type (`rupa_sql::driver_error!`), and a pool.
- **`rupa`** is the facade. It owns the feature graph and, with `dynamic`,
  the registry of enabled drivers.

### Dialect-specific APIs

The portable types (`SchemaOp`, `Plan`, `Statement`) never grow a variant or
method that only one dialect has. A dialect-only feature is an extension
trait or type in one module per dialect, with the dialect's driver crates
re-exporting it:

- PostgreSQL schema features (`PgPlanExt::create_extension`, the operator
  classes `TrgmOps`, `JsonbPathOps` and `BtreeGist`) live in
  `rupa-migrate/src/postgres/` (feature `postgres`), next to the `Plan` they
  extend. `rupa-driver-postgres`, `rupa-driver-tokio-postgres` and
  `rupa-driver-sqlx` (`postgres` + `migrations`) re-export them, so code
  writes `use rupa::drivers::postgres::PgPlanExt;`.
- The plan carries such a step as one generic operation scoped to an engine
  (`Operation::Native`). Other engines refuse it before running anything, so
  the trait adds no new failure mode.
- Generic mechanisms that dialect modules build on (`OpClass`,
  `IndexableWith`) stay in `rupa-core`.

## One call, end to end

Take this repository, run on a SQLite pool:

```rust
#[repository]
pub trait Users: Send + Sync {
    #[query(filter = email == $email)]
    fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;
}

let pool = SqlitePool::connect(&config)?;
let users = UsersRepo::new(&pool);
users.by_email("a@b.c")?;
```

### 1. Compile time: the macros write builder code

`#[derive(Entity)]` (`rupa-macros/src/entity.rs`) implements `Relation`
(table, ids and the constant `COLUMNS` metadata: kind, SQL type,
nullability, primary key, generation and foreign-key target), `Entity`
(the id and field values) and `FromRow` (decode by position) for `User`, plus one typed column handle constant per
field, such as `User::EMAIL: Column<User, String, Scalar>`. Each handle's kind
is `JsonKind` for a field of type `Json<T>` or marked `#[column(json)]`, and
for an `Option` of either, and `Scalar` for every other column type
(`rupa-core/src/column/__private.rs`). A field of any other type does not
compile.
`rupa::table!` (`rupa-macros/src/table/`) emits the same `Relation` and
handles for a unit marker with no row type; schema builders and the `update`
and `delete` statements need only a `Relation`.

#### Entity capabilities and write shapes

An entity is readable with `select` and nothing more until it opts in. Which
statements its table supports, for every caller, are its *capabilities*
(`rupa-core/src/capability.rs`). They are not permissions: there is no
authorization system, only what the application may build against the table.
Most are options on `#[entity(..)]`, each implementing one marker trait. The
rest are *write shapes*: a derive on a separate value (an input struct or a
patch) that says what a write looks like, the capability that value brings
for the entity. Entity capabilities are unrelated to dialect capabilities
(`dialect::Capability`, `Supports<..>`), which say what a database supports.
Each has exactly one meaning:

| declared | trait | means |
|---|---|---|
| `#[entity(get)]` | `CanGet` | rows may be fetched by id: `get::<E>(&id)`, `#[query(get)]` |
| `#[entity(insert)]` | `CanInsert`, `Insertable<E>` for `E` | the table may be inserted into, through any `Insertable<E>` shape: `insert::<E>()`, upserts, `#[query(insert)]`, `#[query(upsert)]`; and `E` is an insert shape for itself: whole rows |
| `#[entity(update)]` | `Updatable<E>` for `E` | `E` is an update shape for itself: whole rows written back by id |
| `#[entity(update_columns)]` | `CanUpdateColumns` | columns may be set without a shape: `update::<E>().set(..)` / `.set_expr(..)`, an upsert's `do_update` / `do_update_set` |
| `#[entity(delete)]` | `CanDelete` | rows may be deleted: by id, by entity value or filtered; `#[query(delete)]` |
| `#[derive(Insertable)]` + `#[insertable(entity = E)]` | `Insertable<E>` | the struct is an insert shape for `E` |
| `#[derive(Updatable)]` + `#[updatable(entity = E)]` | `Updatable<E>` | the struct is a patch for `E`: keyed by its `#[id]` fields, or applied to a filter |

Inserting needs both a shape and `insert`, so an append-only table filled by
triggers stays read-only even when an `Insertable` exists for it. Updating
through a shape (`update::<E>().values(&patch)`, `.apply(&patch)`,
`#[query(update)]`) needs only the shape: declaring it is the opt-in to the
columns it writes. `#[repository]` methods expand to the same builder calls,
so `#[query(get / insert / update / delete / upsert)]` check the same
capabilities. A missing one fails to compile with a note naming the option to
add. Writes are meant to go through subset shapes (`NewBook`, `BookPatch`);
the entity's own shapes (`insert`, `update`) are for when the whole row
really is the input. The shape derives refuse an entity, naming the flag, so
its shapes are declared once. A `table!` marker has `insert`,
`update_columns` and `delete`; its `as Row` form has all five.

`#[repository]` (`rupa-macros/src/repository.rs`) emits the trait and one
repository type, `UsersRepo<C>`, which holds a `Connection` `C`: here
`&SqlitePool`, but equally a single connection, a transaction, or an `Arc`,
`Box` or `Rc` of any of them. `repo.open_tx(options)` is the same
repository on a new transaction (ended with its `commit` or `rollback`), and
`repo.tx(&tx)` puts it on an open one. The query declarations select sync or
async execution at compile time: a sync repository runs on `Connection<Mode = Immediate>`, an async one on
every `Sync` connection, sync ones included. Repository traits are
dyn-compatible: in the trait, an async method returns a `RepoFuture<'rupa, _>`
(`rupa-core/src/repo/future.rs`), one boxed future, with every elided input
lifetime unified into `'rupa`. `UsersRepo<C>` has inherent methods of the
same names returning unboxed `impl Future + Send + use<'rupa, C>`; method
calls on the concrete type resolve to them, and the trait implementation
boxes their future. `#[repository]` on an `impl Trait for Type` block
rewrites a hand-written implementation's `async fn`s into the `RepoFuture`
signature.

`Connection` (`rupa-core/src/connection.rs`) is implemented for every
transactional engine through its mode, never by drivers: `complete` a query,
`run_statement` a rendered statement and `begin_tx` a transaction, all
returning futures. A sync engine's futures are
`ready`, and `now` takes their value. Drivers implement the mode's own traits
through `&self` (`Executor`, `TxConnection`, `Transactional`, or their async
twins); a driver whose native API needs `&mut` serializes inside its executor.

For each method:

- `query::query_body` (`rupa-macros/src/query/mod.rs`) translates
  `#[query(filter = ..)]` into builder calls: `select::<User>().filter(..)
  .optional()`. The filter grammar is parsed by `dsl.rs` and turned into
  `Expr` code by `query/ctx.rs`. The result type (`Option<User>`) picks the
  terminal (`.optional()`) in `query/signature.rs`.
- The method runs the query on its connection. Execution errors pass through
  `rupa::DatabaseError`; the declared error type only needs
  `From<rupa::DatabaseError>`. Sync or async is decided by whether any method
  is `async`.
- Each driver classifies its own errors (`ExecError::kind`: SQLSTATEs, MySQL
  and SQLite codes, the memory backend's violations) into an `ErrorKind`
  tree (`Constraint(Unique)`, `Conflict(Deadlock)`, `Timeout(Statement)`,
  .., each group ending in `Any`), which `rupa::DatabaseError` keeps once the
  driver error is boxed. The constraint, table and column the database
  named stay borrowed from the driver error (`DatabaseError::constraint`).

So the method body is roughly:

```rust
let __query = select::<User>().filter(User::EMAIL.eq(email)).optional();
now(complete(&self.0, __query)).map_err(|e| E::from(ExecError::into_error(e)))
```

### 2. Building: a `Query<R>` value, no IO

`select::<User>()` (`rupa-core/src/builder.rs`) starts an
`ir::Select` with the entity's table and projection. `User::EMAIL
.eq(email)` builds an `Expr<bool, User>` (`expr.rs`) whose node is
`ExprNode::Binary(Eq, Column(email), Value(Value::Text(..)))`. Values only
ever enter the IR as parameter nodes (`ExprNode::Value`, a value carried in
the tree; `ExprNode::Param`, a slot bound per call; `ExprNode::Const`, a
constant of the statement), so they are always bound, never spliced into
SQL. A DSL lowering sees slots and constants, never a bound value.

The second parameter of `Expr<T, S>` is the expression's *scope*, the table
it reads, as a type (`rupa-core/src/scope.rs`). A column handle of `E` has
scope `E`, values and literals `Free`, a join's source handle (`src.col(..)`)
`InJoin`, a dynamic column `Dynamic`; `Unscoped` is not tracked and is the
default of `Expr<T>`. Operators merge their operands' scopes (`Merge`):
`Free` takes the other's, an `Unscoped` operand makes the result unscoped,
and two tables don't combine, so `User::ID.eq(Post::ID)` fails to compile.
A plain column of `E` beside source handles merges to `InJoinWith<E>`,
which a join from `E` accepts (the plain column names its first source)
and any other join refuses.
The builders take conditions `Within<E>` of their relation (select, update
and delete filters, `set_expr`, upsert assignments, index parts and filters,
checks) and join conditions `WithinJoin` of the first source. Sort keys
are scoped the same way: `asc()` and `desc()` build an `Order<S>`
(`order.rs`), which a select takes `Within<E>` and a join `WithinJoin`. A
`#[dsl::function]` call takes the merged scope of its arguments; the
function body works on unscoped expressions. `.unscoped()` opts an
expression out (how a dynamic column reaches a typed statement), leaving
its table to the run-time check below. Scopes type the builder only: the
IR, the SQL and the cache keys don't depend on them.

`.optional()` finishes it as `Query<Option<User>>` (`query.rs`): the
statement plus `Expect::AtMostOne`, so the driver can stop after two rows.

By-id lookups (`get`, `delete().by_id` and the `#[repository]` methods
built on them, `#[query(get)]` and `#[query(delete, entity = ..)]`) take
any key of the id, `K: IdArg<E::Id>` (`rupa-core/src/key/`): the id
itself, `&str` for a `String` or `VarChar<N>` id, `&[u8]`,
`Vec<u8>` or `Bytes` for a byte id,
or a tuple of keys for a composite id (`get::<Entry>(&("main", "a.b"))`
for `#[id] stack: VarChar<64>, #[id] key: String`, whose `Entity::Id` is
`(VarChar<64>, String)` in field order). A repository method declares
whichever of those it wants (`fn by_name(&self, name: &str)`), so callers
holding a `&str` allocate no `String`. The key is written through a
`KeyWriter` that borrows each value for the key's lifetime; today it copies
it once into a `Value`, a copy borrowed binding (upwell-rs/rupa#36) can
drop without changing the trait. A key its id type cannot hold (text longer
than `VarChar<N>`, bytes of another length than `[u8; N]`) is never
truncated: the query is marked refused, its statement filters on `FALSE`,
and `query.execute` (and every runner in rupa) fails with
`ResultError::Key` before sending anything.

### 3. Checking out a connection

`SqlitePool` implements `Pool`, and through `pool_executor!` the executor
traits, in `rupa_core::r2d2_pool!` (`rupa-core/src/pool/r2d2.rs`): its
`execute` checks out a `Pooled<r2d2::PooledConnection<..>>`, which forwards
`Executor` to the `SqliteExecutor` inside, runs the statement on it and
returns the connection to the pool when dropped.

### 4. Executing: render (cached), prepare (cached), run

`query.execute(&handle)` is the prelude trait `Execute`
(`rupa-core/src/exec/engine.rs`). For a buffered result it calls the mode
trait's `Executor::run(query)`, whose provided body calls the driver's
`execute(statement, expect)` and decodes the `Outcome`; wrappers (`&E`,
`Tx`, pools, `SecureTx`, `Blocking`) forward `run` to the executor inside,
so a driver that overrides it is reached through all of them. Repository
methods run through `Connection::complete`, which calls the same `run`: a
call on a concrete repository's inherent method keeps its future unboxed,
and a call through the trait boxes only its own future (`RepoFuture`). A
sync repository takes the result without a future
(`rupa::sync::complete_now(&conn, query)`), so its result type needn't be
`Send`. `Execute` is sealed: its hidden supertrait `exec::sealed::Sealed` is
implemented beside each impl (buffered sync and async, streamed, and
`rupa-migrate`'s `Context`), so a foreign type can't implement it.
`SqliteExecutor::dispatch` (`rupa-driver-rusqlite/src/executor.rs`):

1. `clean()`: sends a rollback still owed by a transaction dropped earlier
   (see "Transactions").
2. `rupa_sql::render_cached(statement, dialect)`
   (`rupa-sql/src/cache/render.rs`):
   - `Statement::check_sources` (`rupa-core/src/ir/sources.rs`) refuses a
     column whose recorded table is not the table of the row source it
     names (`SourceError::ForeignColumn`), so
     `select::<User>().filter(Post::ID.eq(5).unscoped())` never runs as
     `users.id = $1` (without `.unscoped()` it does not compile). It runs on every call, since the shape leaves the table out, and
     allocates nothing unless it fails. The memory backend runs the same
     check before evaluating. A column that records no table (the builders'
     own, `ColumnRef::new`) is taken to belong to its source.
   - `cache/shape.rs` walks the statement once and produces its **shape**:
     a token stream of node kinds, identifiers (by `&'static str` address),
     and a bare "parameter" token per value. Values are never part of it.
   - The shape's hash picks one of 16 shards (`Mutex<hashlink::LruCache>`).
     On a hit, the cached SQL text (`Arc<str>`) is reused, and this call's
     values are bound through the entry's binding plan.
   - On a miss, `writer/` renders the SQL with the dialect's `Syntax`
     (`postgres.rs`, `mysql.rs`, `sqlite.rs`), recording which IR value
     feeds each placeholder. That record becomes the binding plan.
   - DSL calls are lowered (`cache/lower.rs`) before shaping, so the shape
     is that of the SQL actually rendered.
   - SQL text in the IR is `&'static str`, with one exception: raw SQL may
     hold a name (`raw().ident(..)`, checked and quoted for the dialect) or
     text (`raw().sql_unchecked(..)`, written as it is) made at run time. A
     statement holding either, at any depth, is rendered on every call and
     stored nowhere: the result's `CachedSql::keep` is `Keep::Once`.
3. `conn.prepare_cached(&sql)`: rusqlite's own per-connection statement
   LRU. tokio-postgres keeps a `StatementCache` per connection
   (`rupa-driver-tokio-postgres/src/shared.rs`), sqlx and mysql their own.
4. Binds each `Value` through `value::Param` (text and blobs borrowed, not
   copied), runs, and buffers up to `expect.fetch_limit()` rows into a
   `RowCursor`.

### 5. Decoding: rows to `R`

`Query::finish` (`exec/step.rs`) hands the cursor to
`<Option<User> as QueryResult>::from_output_in` (`query.rs`), which receives
the query and by default is `from_output`. A `CursorPage<T>` overrides it to
read the query's keyset (`cursor.rs`), the sort keys whose values become the
next cursor; a `Paged<T>` to read its page and the window count (see
[Pages](#pages)). `from_output`
takes at
most one row, errors on a second (`ResultError::TooManyRows`), and calls
`User::from_row`. That reads each column by position as its `SqlType`
(`Row::get`), and the driver converts its own value into a `Value`
(`rupa-driver-rusqlite/src/value.rs`). A column it cannot convert is a
structured `RowError` (`error/row.rs`): `Mismatch`, `OutOfRange`,
`Invalid` (with the parser's error as its `source`), `Read` (the driver
library's error), or `NotEnabled` for a type behind a cargo feature. Each
names the column, the type it was read as and the database's type or
storage class, never the value. Errors come back as the driver's
`SqliteError`, wrapped in `rupa::DatabaseError`, then converted to the
method's `E` by `From<rupa::DatabaseError>`.

## Static and dynamic

```mermaid
flowchart LR
    subgraph static ["default: statically typed"]
        R1["Repo&lt;SqlitePool&gt;"] --> P1["SqlitePool (Pool)"] --> E1["SqliteExecutor"]
    end
    subgraph dynamic ["feature dynamic"]
        C["DbConfig"] --> REG["rupa::registry()"] --> D["Driver::connect"] --> DB["Database (Arc&lt;dyn DynPool&gt;)"]
        R2["Repo&lt;Database&gt;"] --> DB --> BE["asynchronous::BoxExecutor"] --> E2["any driver's executor"]
    end
```

- **Static (default).** The repository is generic over the pool, so every
  call is monomorphized: no boxing, no dynamic dispatch per statement.
- **Dynamic (`dynamic`).** `rupa::connect(&config)` resolves a driver by
  name or URL scheme (`rupa-core/src/registry/mod.rs`) and returns a
  `Database`: an `Arc<dyn DynPool>` whose connections are
  `asynchronous::BoxExecutor`s (`erased/`). Errors are `rupa::DatabaseError`. Sync drivers are
  served through `Blocking`. This path costs a box and a virtual call per
  statement (`docs/benchmarks.md`: about 0.3 µs on SQLite).

## Sync and async

Each runtime contract has a sync half behind the `sync` feature and an
async half behind `async`: `exec/`, `tx/`, `pool/` and `security/` keep
them in `sync.rs` and `asynchronous.rs` submodules, which the root `sync`
and `asynchronous` modules re-export under the same names
(`sync::Executor`, `asynchronous::Executor`). With neither feature,
`rupa-core` is the sans-IO layer alone. The facade mirrors this:
`rupa::sync` and `rupa::asynchronous` exist only with their feature, and
the prelude brings every enabled mode's method traits into scope
anonymously (`Executor as _`, ..), so method calls resolve in either mode
regardless of feature unification, while bounds and types name the trait
through its mode module. No type implements both modes' traits: the
forwarding impls for `&E`, `Arc<E>` and the like, and `SecureTx`, implement
each mode only when the wrapped type does, so a call never matches both.
`rupa_migrate::prelude` cannot do the same, because `Catalog` implements
both modes' `Apply`, `Inspect`, `Revert`, `Recover` and `Adopt`: with both
modes on it stays empty, and code imports the mode's traits itself.
Drivers enable only the mode they implement: the memory backend has a `sync` and an `async` feature, and
tokio-postgres builds its executor only with `async`, so the sync Postgres
driver, which shares its codecs, pulls in no async traits. No runtime is involved until a
driver needs one: tokio-postgres and sqlx spawn on tokio. Nothing in rupa
blocks on a future: an async repository's methods are all `async fn`, since
blocking inside a current-thread runtime can deadlock.

`Blocking<E>` adapts a sync executor or pool to the async traits: futures
that are already complete. That is how async repositories run on SQLite
without a runtime.

`query.execute` on an async executor returns the executor's own
`run` future, unboxed (upwell-rs/rupa#166). `Execute::execute` returns
`impl Sized` in the trait and each impl refines it to its concrete type
(`Result<R, E::Error>` for sync, `impl Future` for async, the decoding
`Iterator` or `Stream` for a streamed query), so the caller sees the real
type without `impl Trait` in associated types. That is why `execute` is a
trait in the prelude rather than an inherent method: an inherent method
can't name the async future on stable Rust. The engine's `Engine::Mode`
(`Immediate` or `Awaited`) and the result type pick one of three impls
(buffered sync, buffered async, streamed in the engine's mode), so the
mode is inferred in generic code too, once the result type is known. It
must be known before `execute`: with `R` still open, a buffered and the
streamed impl both fit, and a `let n: u64` on the result doesn't choose
between them (E0283). A builder whose result type is generic
(`.rows()`, `.returning()`, `.build()`) takes it named:
`.rows::<Vec<T>>()`. The inherent `execute` this replaced inferred it,
because an inherent method wins method lookup before the result type is
known. The erased executors
(`BoxExecutor`, `Database`) and a dyn-compatible repository's `RepoFuture`
keep their box.

## Streaming

A buffered query reads its whole result. A streamed query reads it as the
caller goes: `select::<Note>().streamed()` (one row per item),
`.batches(size)` (`Vec<Note>` items) or `.batched::<N>()`
(`Batch<N, Note>` items) build a `Query<Rows<I>>` (`query.rs`,
`fetch/item.rs`), and `query.execute(&tx)` runs it, the same call as a
buffered query. `Execute` has one streamed impl beside the buffered
ones, keyed on the engine's own mode through the hidden `Streams` trait: on
`Immediate` it takes a sync `Portal` and an `Iterator` result and returns
an `Iterator`; on `Awaited` an async `Portal` and a `Stream` result, and
returns an `Unpin` `Stream`. With one streamed candidate per engine, a
handle that can't stream is reported with its `Portal`'s own message. Both borrow the
executor for as long as they live. So `Query<impl Iterator<Item = T>>`
streams on sync executors, `Query<impl Stream<Item = T>>` on async ones,
and the concrete `Query<Rows<T>>` on both; streaming from a pool or another
mode's executor does not compile.

```mermaid
flowchart LR
    Q["Query&lt;Rows&lt;I&gt;&gt;"] --> R["query.execute (Execute, Streamed)"] --> C["driver: Portal::cursor"] --> CUR["Cursor&lt;'c&gt;: RowCursor / AsyncRowCursor"]
    CUR --> D["fetch::Decode / DecodeStream"] --> I["Result&lt;I, E&gt; items"]
```

- **One driver hook.** A driver implements `Portal::cursor`, returning its
  lazy cursor as the GAT `Cursor<'c>`; decoding (`FromRow`), batching and
  error handling live once in `fetch/decode.rs`. The async `cursor` does no
  I/O: the statement is sent on the first poll, so a stream needs no
  `.await`. `batch` reaches the driver as a fetch-size hint.
- **Errors are items.** Opening, reading and decoding failures arrive as an
  `Err` item, always the last; a batch an error interrupts is discarded.
- **Errors keep their type.** `RowCursor` and `AsyncRowCursor` name their
  `Error`, and a `Portal`'s cursor must fail with the executor's own
  (`Cursor<'c>: RowCursor<Error = Self::Error>`). A failure mid-stream
  (division by zero on row three, a failed `FETCH`) is therefore the item
  the buffered path would return: `PgError::Db` with its SQLSTATE,
  `SqliteError::Db`, `MySqlError::Db`, `SqlxError::Db`, never a string.
  Decoding converts it with `From`, the identity for a driver, so the
  happy path does not allocate. Buffered results, which cannot fail
  mid-read, are `dyn RowCursor<Error = RowError>`.
- **One result per connection.** A cursor holds its connection's `Reading`
  guard (`tx/gate.rs`). While it lives, every other statement on that
  connection, `begin` included, fails at once with `TxError::Busy` rather
  than waiting: waiting on a result the same thread or task holds, or one
  whose holder waits for that statement, would deadlock. A statement that
  passed its check before the cursor opened finishes first.
  Dropping the cursor frees the connection; a driver whose cursor cannot
  finish in `Drop` (async) records the cleanup on the connection, like a
  dropped async `Tx`.
- **A stream keeps one connection.** Connections, `Tx`, `SecureTx` and a
  checked-out `Pooled` implement `Portal`, and so do `&`, `Box`, `Arc` and
  `Rc` of them (`forward!`). A pool does too (`pool_executor!`): its
  `PoolCursor` checks a connection out on its first read and owns it, with
  the cursor that borrows it, in a `self_cell`; it can't be generic, so the
  connection and cursor are boxed trait objects and the connection's error
  is downcast back. A stream holds its pool connection until it's dropped,
  and is never `Busy`: the pool's other statements use other connections.
  `Database` and `BoxExecutor` stream through what they erase
  (`Executor::portal`); `Blocking` doesn't, and an erased handle over it
  fails with `TxError::CannotStream`. A `SingleConnection` streams
  statically through `PoolCursor` when its connection's type is a
  `Portal`; behind `&dyn` it lends a `DynPortal` that checks the connection
  out (its `futures_util` owned mutex guard) and opens the connection's own
  `DynPortal` on it, the guard and cursor again in a `self_cell`
  (`portal/checkout/lent.rs`). Whether the connection lends one is asked
  once, when it is wrapped. Its streams hold the one connection, so other
  statements wait for them, as they wait for a transaction, instead of
  failing with `Busy`.

The memory backend streams a snapshot (`rupa-driver-memory/src/portal.rs`):
it evaluates the statement under its table lock, releases the lock and
hands out the rows one at a time, so it does not bound memory use. It
enters the gate but does not wait for running statements: it holds no lock
while it lives, so a statement that passed its check takes the table lock
before or after the snapshot, and nothing waits for the cursor.

The PostgreSQL drivers (`portal.rs` in each, and `rupa-driver-sqlx`'s on
its PostgreSQL backend) read lazily, choosing per statement and engine
(`rupa_sql::cursor::server_batch`, which also holds the cursor SQL and the
owed-`CLOSE` bookkeeping, `OpenCursor`, all three share):

| context | how rows arrive | dropped early |
|---|---|---|
| a `select` in batches inside a transaction | `DECLARE "rupa_<n>" NO SCROLL CURSOR FOR …` with the query's bound parameters, then `FETCH n` per batch, `CLOSE` after the last | sync: `CLOSE` in `Drop`; async: the `CLOSE` is owed (`is_dirty`) and sent before the next statement, unless a commit or rollback closes the cursor first |
| everything else (one-row items, outside a transaction, `RETURNING`) | the query's own result, read from the wire as it arrives, grouped into batches on the client | the server still sends the rest; the client discards it before the next answer, so nothing is owed |

A stream never opens a transaction, and never declares a `WITH HOLD`
cursor: outside a transaction there is no server-side batching. Cursor
names are unique per connection.

The busy contract is one primitive every driver embeds,
`rupa_core::tx::Gate` (`tx/gate.rs`): a flag for the open result and a
count of running statements.

- **A statement** counts itself running (`Gate::statement`), then checks
  the flag, and holds the `Running` guard from before that check until it
  has released the connection: while it waits for the connection's lock,
  runs, and sends what the connection owes. The sync drivers' and sqlx's
  `lock()` return the lock guard paired with it (`Admitted`); every
  statement path (execute, script, transaction control, `clean`, and the
  owed rollback, `CLOSE` and lock releases they send) goes through it.
- **A cursor** sets the flag (`Gate::read`), then waits until no counted
  statement runs, blocking (`Gate::wait_idle`, sync) or polled
  (`Gate::idle`, async), and only then takes the connection's lock and
  sends anything. It never holds the lock while it waits.

Each side writes its own atomic and then reads the other's, with a
sequentially consistent fence between, so at least one sees the other: the
statement fails with `Busy` at once, or the cursor waits for it. (Every
driver uses the gate for every stream today; letting a statement run beside
a stream where the backend can interleave them, as a PostgreSQL cursor
inside a transaction or SQLite can, is planned in #221.) The
cursor waits only for statements that passed their check, which wait for
nothing the cursor holds, so they always finish. A check made before
waiting for the lock and again under it would not be enough: a statement
that passed the first check would wait for the lock behind a stream that
opened meanwhile, and deadlock if the stream's holder waited for it. The
last statement to finish wakes the cursor (a `Condvar`, an `AtomicWaker`)
only while a result is open, so a statement on an idle connection takes no
lock and makes no system call for it. The async PostgreSQL client
pipelines and has no connection lock at all; the gate alone orders its
statements and cursors.

The SQLite and MySQL drivers have no server-side batching, so their
cursors read lazily and group batches on the client:

| driver | how rows arrive | dropped early |
|---|---|---|
| `rupa-driver-rusqlite` | the prepared statement is stepped as the caller reads; the lent row is SQLite's current row, decoded column by column without a copy | `Rows` resets the statement, which ends its read at once; nothing is owed |
| `rupa-driver-mysql` | the server sends the whole result, read from the wire a row at a time | the `mysql` crate reads the rest and discards it before the lock is released (the protocol cannot stop a result), so nothing is owed, but the drop takes as long as the read |
| `rupa-driver-sqlx`, MySQL | as above, read by sqlx as polled | sqlx discards the rest when the connection's next statement waits for it to be ready; nothing is owed |
| `rupa-driver-sqlx`, SQLite | sqlx steps the statement on its worker thread, up to the connection's row channel size (sqlx's default: 50) ahead of the caller | the worker's next send fails, and it resets the statement before the connection's next command; nothing is owed |

Both are sync drivers with a mutex, so they follow the sync PostgreSQL
driver: the cursor owns the mutex guard together with the library's result
that borrows it (`self_cell`, no `unsafe`), and takes the mutex only after
`Gate::wait_idle`. rusqlite's rows borrow the
statement, which borrows the connection, so its cursor nests two cells:
the guard with the cached statement, then that pair with the rows.

`rupa-driver-sqlx` holds its connection behind an async mutex, which the
cursor takes on its first poll (after `Gate::read` in `cursor` and
`Gate::idle` on that poll) and keeps until it is dropped; every statement
path (`lock()`) holds its `Running` guard while it waits for the mutex and
until it releases it, as the sync drivers do. A lazily read result is one `self_cell` per backend (`sqlx_lazy!`,
since `self_cell` takes no type parameters): the guard with sqlx's row
stream, which borrows the connection. The PostgreSQL backend's declared
cursor follows the async PostgreSQL driver's rules: an owed `CLOSE`
counts in `is_dirty` and is sent before the next statement or by `clean`,
unless a commit or rollback closes it first. Its `DECLARE` and `FETCH`
are prepared per run (sqlx's `persistent(false)`), since their texts name
one cursor each.

### Streamed functions and repository methods

`#[query]` streams when the function returns a stream:
`fn open(done: bool) -> impl Iterator<Item = Task>` becomes
`fn open(done: bool) -> Query<impl Iterator<Item = Task>>`, and the same
goes for `impl Stream`. The entity is the item type, or the `T` of a
`Vec<T>` or `Batch<N, T>` item. `Vec<T>` items need `batches = $param` (a
`NonZeroUsize` argument) or `batches = n`; `Batch<N, T>` items take their
size from `N`. The macro emits the builder's `streamed()`, `batches(n)` or
`batched::<N>()`, so the mode check is `execute`'s: a
`Query<impl Iterator>` does not run on an async transaction
(`query/signature.rs`, `streamed_return`, shared with `#[repository]`).

In a `#[repository]` trait, a streamed method returns
`impl Iterator<Item = Result<T, E>>` (sync repositories) or
`impl Stream<Item = Result<T, E>>` (async ones), opened on its first read
(or before, below), with
`E: From<DatabaseError>`. Async repositories keep running on every
connection: their streamed methods read a sync transaction through
`PortalConnection` (`connection/stream.rs`), whose stream is always ready.
The expansion (`repository/streamed.rs`):

| where | what a streamed method returns | on which connections |
|---|---|---|
| the trait | `RepoIter<'rupa, Result<T, E>>` / `RepoStream<'rupa, ..>` (`repo/stream.rs`): boxed, so the trait stays dyn-compatible, and borrowing `'rupa`, which every input lifetime is tied to (as for an `async fn`, and as a 2024-edition `impl Trait` return captures them), so a mock's result may borrow its arguments | every connection: it reads `Connection::sync_portal` / `async_portal`, and one without (`Blocking`, a sync connection under an async trait) yields one `TxError::CannotStream` |
| `{Trait}Repo<C>`'s own method of the same name | the declared `impl Iterator` / `impl Stream`, unboxed | a method-level `where C: Portal` (sync) or `C: PortalConnection` (async), so `Blocking` gets the "can't stream rows" error at the call |
| `RepoOn`, `repo.tx(&tx)` | boxed, read through `&dyn DynPortal<M>` (`connection/portal.rs`) | any portal of the mode |

A streamed method can also open its result before it's read, by reading
the first row; the result (`fetch::Peeked`) yields that row's item first.
A lending cursor can't hand a row back later, so the row is decoded when
it is read; a decode error stays an item. Three forms open it
(`repo/stream.rs`):

| declared | opens | an error opening it (`Busy`, a statement error, a pool's checkout, `CannotStream`) | the trait returns | read by |
|---|---|---|---|---|
| sync `fn` → `Result<impl Iterator<Item = Result<T, E>>, O>` | when called | the `Err` | `Result<RepoIter<'rupa, ..>, O>` | `open_rows`, `open_rows_dyn`, through `Decode::first` |
| `async fn` → `Result<impl Stream<Item = Result<T, E>>, O>` | when awaited | the `Err` | `RepoFuture<'rupa, Result<RepoStream<'rupa, ..>, O>>` | `open_stream`, `open_stream_dyn`, through `fetch::Peek` (which `PortalConnection::Items` implements) |
| `async fn` → `impl Stream<Item = Result<T, E>>` | when awaited | the stream's only item | `RepoFuture<'rupa, RepoStream<'rupa, ..>>` | `open_stream_inline`, `open_stream_inline_dyn` |

The unboxed twins return the declared form unboxed (an `impl Future` of
it, for an `async fn`). Two forms stay refused: an async repository's
`impl Iterator`, awaited or not, which would block while it reads, and a
plain `fn` returning `Result<impl Stream, O>`, which can't read the first
row without awaiting. A free `#[query]` function returning
`Result<impl Iterator, E>` is refused too: it builds a `Query` and runs
nothing, so there is nothing to open.

Pools, `SingleConnection`, `Database` and `BoxExecutor` lend a portal
(`Executor::portal`), so
a repository over a pool streams through the trait and unboxed alike; the
stream checks a connection out on its first read and holds it until it's
dropped. On an `impl Trait for Type` block, `#[repository]` boxes a
streamed `fn`'s body into `RepoIter` / `RepoStream` (the `Ok` of one
returning `Result<impl Iterator, O>`, its body run in a closure so `return`
and `?` keep their meaning), and an `async fn`'s into the `RepoFuture` of
a `RepoStream`, so a mock returns any iterator or stream.

Erasure boxes the cursor, once. `DynPortal<M>` is a `Portal` behind
`&dyn`: its `cursor_dyn` returns `M::Cursor<'_>`, a
`Box<dyn RowCursor<Error = DatabaseError>>` (or `AsyncRowCursor`, `Send`),
and the decoding stays in `Decode`/`DecodeStream`. `BoxTx` implements
`Portal` through it: `Transaction::portal` (and `TxConnection::portal`)
returns the driver's connection as a `&dyn DynPortal<M>`, forwarded by
`Tx`, `SecureTx` and `Pooled`. A `BoxTx` over a transaction that does not
stream (`Blocking`'s) fails the first item with `TxError::CannotStream`;
the check is at run time so `Blocking` stays erasable.

The `rows_*` conformance cases run on both modes, through the builder and
through a `#[repository]` (rows, `Vec` and `Batch` items, the busy
contract, `repo.tx(&tx)`): `Blocking` does not stream, so a sync driver
runs them on its own executor (`SyncHarness`). `run_pool_rows` and
`run_pool_rows_sync` run the ones that need no transaction on each
driver's pool, with an early drop on a pool of one and two results side
by side.

## Transactions

`tx/mod.rs` holds the guard (`Tx<C>`) and the traits; drivers implement only
`TxConnection::control` (send `BEGIN`/`COMMIT`/`SAVEPOINT`, rendered by
`rupa_sql::render_tx`) and the dirty-connection bookkeeping:

- `begin()` on a transaction opens a savepoint (`depth + 1`).
- A connection runs one top-level transaction at a time. Its `TxSlot` (in
  `tx/state.rs`, next to `PendingRollback`) is taken by `BEGIN` and freed when
  the guard drops; a second `begin()` on the connection fails with
  `TxError::AlreadyOpen` instead of committing or joining the first.
- A sync `Tx` dropped while open rolls back in `Drop`.
- An async `Tx` can't await in `Drop`. It marks the connection dirty
  (`PendingRollback`), the driver sends the rollback before its next
  statement, and pools `clean()` connections when they come back. Async
  drivers send it through `PendingRollback::owed`, whose `OwedRollback`
  stays owed until answered and poisons the connection when its future is
  cancelled; tokio-postgres, whose executor is shared across tasks without
  a lock, sends it under a small async mutex, so concurrent statements wait
  for one `ROLLBACK TO` instead of each sending it (the second would name a
  released savepoint and abort the transaction).
- An async `begin`, savepoint, `commit` or `rollback` whose future is
  dropped after its first poll (the statement may have been sent, its
  answer never arrived) poisons the connection (`asynchronous::TxConnection::poison`,
  through the `InFlight` guard in `tx/asynchronous.rs` that the async
  session-lock guard uses too): whether a transaction or savepoint is open,
  or a `COMMIT` took effect, is unknown, and no guess repairs it. A
  deferred `ROLLBACK` fails where nothing is open (SQLite) and `ROLLBACK
  TO` an unknown savepoint fails everywhere, which would leave the
  connection dirty for good; doing nothing lets later statements run in
  an untracked transaction (a later `BEGIN` commits it on MySQL). The
  poisoned connection fails every statement with `TxError::Poisoned`,
  pools discard it (closing the session rolls back whatever the server
  still holds), and a cancelled `COMMIT` is never retried. Only natively
  async drivers (tokio-postgres, sqlx) can be cancelled midway; `Blocking`
  and the memory database answer in their first poll. The migration
  runner sends its own `BEGIN`/`COMMIT` through its engine protocol, which
  already poisons its session on an uncertain outcome.
- `begin_with_security` (`security/`) applies row-level-security settings
  inside the transaction. It only compiles for dialects with native RLS
  (`Supports<caps::NativeRls>`). Repositories run inside it unchanged, in
  either mode: `repo.tx(&secure_tx)` on a concrete repository or an
  `Arc<dyn Trait>`. There is no secure `open_tx`, so a secure transaction
  has one entry point. `try_begin_with_security` is the run-time checked
  form for erased executors (`BoxExecutor`, `Database`).

### Advisory locks

`rupa_core::lock` (re-exported as `rupa::lock`) gives applications
cross-process mutual exclusion on PostgreSQL, MySQL and the memory backend:

- A `LockKey` is a `LockNamespace` (a `&'static str`, 1-32 characters of
  `[a-z0-9_.-]`, `_rupa_` reserved) plus a value. The value is hashed
  with FNV-1a 64 over `namespace NUL value-bytes` (integers as decimal
  text, UUIDs as lowercase hyphenated text), allocation-free. The hash is
  a stable, test-pinned format other services may compute: PostgreSQL
  gets it as two `int4` (high, low), MySQL as the lock name
  `<namespace>:<16 hex digits>`. Keys are always bound parameters.
- `lock::{sync, asynchronous}::Locking` is implemented for every
  transaction: `tx.lock(key)` waits, `tx.try_lock(key)` returns `None`
  when another session holds it, `tx.lock_with_timeout(key, d)` waits at
  most `d`. The lock lasts until the transaction ends, or until the
  savepoint it was taken in is rolled back; a lock taken in a savepoint
  that is released belongs to the enclosing transaction from then on (as
  on PostgreSQL, and emulated so on MySQL).
- `SessionLocking` is implemented for every connection:
  `conn.lock_session(key)` (and `try_lock_session`,
  `lock_session_with_timeout`) returns a `SessionLock` guard, released on
  `unlock()` or drop. An async guard cannot await in `Drop`; like a dropped
  async `Tx` it defers the release (`TxConnection::defer_unlock`), which the
  driver sends before its next statement, after any owed rollback.
- Session locks are counted, so an operation with an unknown outcome is
  never repaired by guessing. An async session acquisition or `unlock`
  cancelled in flight, a deferred release whose clean is cancelled, and
  any lock statement whose answer was lost (`ExecError::outcome_unknown`:
  an IO, TLS or protocol failure) call `TxConnection::poison`
  (`LockState::poison`; an `OwedRelease` taken from `LockState::take`
  poisons when dropped unsent). An error the database reported (`40P01`,
  `3058`, `25P02`) has a known outcome and does not poison: a failed
  acquisition took nothing, and a refused release stays owed and is sent
  again after the rollback. A poisoned connection fails every statement
  and `clean` with `TxError::Poisoned` and reports `is_dirty`. The sync
  pools (r2d2) discard a dirty connection that does not clean when it is
  returned. `deadpool` recycles only on the next checkout, so the async
  pools' guard (`pool::deadpool::Checkout`) closes a connection dropped
  while it owes a release, owes the rollback of a transaction that holds
  advisory locks (`LockState` tracks transaction-scoped locks on every
  engine for this), or is poisoned
  (`asynchronous::TxConnection::owes_lock_release`), or holds a migration run's
  session state (`asynchronous::TxConnection::holds_session_state`), instead of
  returning it idle; the session ends and its locks are freed. One that
  owes only the rollback of a transaction without advisory locks is closed
  too, since its open transaction would otherwise keep its row locks and
  snapshot while idle; only a pool with `Retention::Keep` (sqlx's in-memory
  SQLite, whose single connection is the database) returns it to be cleaned
  on its next checkout. `SingleConnection` cannot replace its connection:
  once poisoned, every later `get()` fails with `TxError::Poisoned`, and
  the caller must build a new one. This follows the migration engine,
  which poisons a connection after an uncertain outcome.
- Transaction control sends an owed rollback first, then the control
  statement, and only then the owed releases: a release that fails after
  `COMMIT` or `ROLLBACK` succeeded leaves the connection dirty for its
  pool and does not report the finished transaction as failed. Where transaction scope is
  emulated with session locks (MySQL, memory), a transaction `lock`
  (timed or not) cancelled in flight follows the same rule:
  `LockState::before` returns a `Sending` guard that poisons when dropped
  without the statement's answer, the enclosing transaction fails with
  `TxError::Poisoned`, and nothing is released on a guess. On PostgreSQL
  (and SQLite, which refuses locks) the server owns transaction scope, so
  the transaction's end settles a cancelled acquisition.
- The IR is `Statement::Lock(LockStatement)`, rendered in
  `rupa-sql/src/writer/lock.rs` and never cached. PostgreSQL scopes
  locks to transactions itself (`pg_advisory_xact_lock`); MySQL's
  `GET_LOCK` (and the memory backend's `LockTable`) belong to the
  session, so drivers embed `lock::LockState`, which records
  transaction-scoped locks per savepoint and owes their release when the
  transaction or savepoint ends.
- SQLite has no named locks and refuses them with
  `TxError::Unsupported { capability: AdvisoryLocks }` before any IO;
  `BEGIN IMMEDIATE` already serializes its writers.
- A blocking acquisition waits without limit on MySQL; on PostgreSQL it
  obeys the session's `lock_timeout`, and that timeout (SQLSTATE `55P03`)
  or a deadlock (`40P01`) is the driver's error. Typed kinds for both
  belong to #31.
- A timed wait (`LockWait::Timeout`) that runs out is
  `TxError::LockTimeout` on every engine. MySQL renders
  `GET_LOCK(name, seconds)`, rounded up. PostgreSQL renders one statement
  that reads `lock_timeout`, sets it with `set_config(.., true)`, takes
  the lock in a `LATERAL` subquery ordered after the setting, and restores
  the old value in the select list (`OFFSET 0` fences keep the steps
  apart). The timeout's `55P03` is mapped to a `false` answer by the
  driver (`LockState::timed_out`), and the error undoes the setting with
  its (sub)transaction. So the timeout never applies to another statement.
  `tx.lock_with_timeout` waits in a savepoint, rolled back on timeout, so
  the transaction survives on PostgreSQL as on MySQL. A timed session wait
  inside an open PostgreSQL transaction aborts that transaction, as any
  error does; outside one, the setting lasts only for the statement. The
  memory backend waits on a condvar (sync) or a timer thread (async; it
  has no runtime). A zero timeout is a try. A timeout longer than
  `lock::MAX_LOCK_TIMEOUT` (`i32::MAX` ms, PostgreSQL's limit) is refused
  on every engine with `TxError::LockTimeoutTooLong` before anything is
  sent. MySQL's `NULL` answer is `TxError::LockFailed`.

## Joins

`select::<A>().inner_join_on::<B>(|(a, b)| ..)` turns the builder into a
`JoinBuilder<(Src<A, 0>, Src<B, 1>), (A, B)>` (`join/build.rs`). Each source
is a handle that columns are taken through, so every column names its
source. A plain handle names the first source, so a joined entity's column
used without its source handle is refused before the query runs (see
`Statement::check_sources` above). Rows decode into tuples (`join/decode.rs`) or a
`#[derive(Model)]` (`model/`). Declared relations (`#[column(references = ..)]`)
let `join::<B>()` infer the condition (`join/relation.rs`). A derived
`JoinFilter` (`filter.rs`) reads each column through the source of its
entity, found by type (`Has<E, At<P>>`), the way `on!` does.

## Models

`select::<M>()` is `M::select()` (`builder/select.rs`): `M: Model`
(`model/traits.rs`), which every entity is through a blanket impl returning
its `SelectBuilder`. `#[derive(Model)]` (`rupa-macros/src/read_model`)
implements it with a `ModelSelect<M>` (`model/select.rs`) and implements
the hidden `Part`, which nests: an entity is a part, a model is a part
made of its columns and its joined parts.

The derive writes code, not data. `Part::plan` builds the select at run
time into a `Plan` (`model/plan.rs`): the model's sources are numbered from
its own base, `0`, then its global joins, then each joined field's sources
in field order. `Plan::join` shifts a nested part's join condition by the
base it is joined at, so one model's code serves it read alone and nested.
Every join inside a left-joined part becomes a left join, and the part
first projects its presence columns: the key (or else the first `NOT NULL`
column) of its base and of each table it joins inner. A part is `None` when
any of them is `NULL`. `Part::read` decodes by position; `WIDTH` and
`PRESENCE` are constants, so offsets fold at compile time.

Relations resolve through the existing `JoinOnto` over the earlier sources
(`onto` and `onto_via`); a joined field fixes the direction to `Rev`, so
the earlier table holds the reference and the field is to-one. A column
field reads through `<Table as Handles>::FIELDS.column`, the entity's
generated handle struct (`{Entity}Fields`, from `column::handles`, in an
anonymous `const _` block and so reached only as `<Table as Handles>::Fields`), so a
misspelled column is rustc's `no field` error at the user's span, and
`#[from(Table::column)]` finds its source with `PartOf` and `Admits`
(`join/merged.rs`). The closures of `ModelSelect::filter` and `order_by`
receive the model's handle struct of `ModelColumn`s and nested handles,
all in the `InJoin` scope with their source set. `ModelSelect` keeps one
`SourceKeys` per source for `cursor_page`, so a keyset over a model that
joins to-many needs that table's key, as over any join.

Aggregate fields (`#[count]`, `#[sum(..)]`, ..; `model/aggregate.rs`)
project their aggregate through `Plan::expr`, and their handle,
`ModelAggregate<T>`, is a `Copy` pair of the base source and a
`fn(SourceId) -> ExprNode` that rebuilds the expression, in the
`Agg<InJoin>` scope: `filter` refuses it (`WithinJoin`), `having` and
`order_by` take it. A `#[group_by]` field adds its column through
`Plan::group`. Without one, a select that is grouped when built (an
aggregate field, `having`, an aggregate sort key) is grouped by `group`:
the primary key of every source the projection reads outside an aggregate,
or the column itself for a table without one, which `check_sources`
accepts through functional dependence. `Keyset::of_sources` over such a
select takes aggregate sort keys from the projection and requires every
grouping key fixed, so a page of groups resumes after the last group.

`#[loaded]` fields (`model/load/`) are `Part::LOADS`, a static list of
`LoadField`s, empty for an entity. `ModelSelect::build`, `paged` and
`cursor_page` project the fields' parent-side link columns after the rest
and give the `Query` a `Hook`: `Query::finish` records each row's link
values as it decodes (a cursor wrapper), then starts a `Sequence` of
`Level`s, a field at a time. Each level deduplicates the keys, builds the
child select the derive wrote (with `#[query]`'s hidden traits), adds the
link columns, the order and `IN` (or `ExprNode::RowIn`) over a chunk of
keys, and returns it from `Pending::statement`. `Pending::resume` decodes
the children, each once per parent holding its key, records their own
link values, runs the children's own sequence over them, then hands each
parent its children. Every executor's completion loop runs `Step::Then`
until `Step::Done` on the executor it was given: one connection, or a
transaction, runs them all; a pool still checks a connection out per
statement, and the one-connection snapshot a pool needs waits on
`Executor::run` (#166). Streaming and `Query::decode`, which run no other
statement, refuse a query with a hook (`LoadError`).

### Writing nested rows

The user-facing rules are in the docs of `#[derive(Model)]`
(`rupa-macros/src/doc/derive_model.md`). Three parts make a write: the type
of the value chooses between a statement and a `Write`, the `Write` holds a
graph of rows, and a `Script` runs that graph on a connection.

`insert::<E>().values(..)` takes an `IntoInsertable<E, N>`, and
`update::<E>().values(..)` an `IntoUpdatable<E, N>` (`builder/value.rs`): `&V`
with `N = One`, or an iterable of `&V` with `N = Many`. `N` (`arity.rs`) is
inferred and stays in the type of what they give, so an id is an `E::Id` or a
`Vec` of them (`Arity::Of`). So is `E`, as long as `V` writes to one entity;
for a type of several, `insert::<E>()` names it. The element `V` is an
`InsertValue<E>` or `UpdateValue<E>`, which decides the rest. Every `Insertable` and keyed `Updatable` shape
is one through a blanket impl and gives the statement to go on building. A
model with nested rows (a written join or `#[loaded]` list) is no shape,
since one statement would leave its nested rows out, and gives a
`Write<R, W>` (`exec/graph`) instead.

A `Write` holds a `Graph`: the operations of the write, each referring to
the keys of the rows before it, which it learns from `RETURNING` or, on
MySQL, from a `SELECT` by key. Executing runs them in one transaction, or
without one when there is a single statement. `W` is `InsertOf<E, M>` or
`UpdateOf<E, M>` until a finisher settles the result: `.returning_id()`,
`.returning_one()`, `.returning_all()`, `.returning::<R>()` and `.affected()`
on an insert, all about the models' own rows. Only the finisher, or
executing without one, decides which columns are read back.
`InsertRows::returning_id` gives a `Write` too, so the ids of a flat insert
come back on every dialect. It inserts one row per statement, since neither
`RETURNING` nor MySQL's last id says which row of several a key belongs to.
Several flat updates are a `Write` as well, which counts the rows its
statements matched. An `UpdateBuilder` is `Fresh` until it holds an
assignment or a filter, and only a fresh one has `.values(..)`.

`.returning_model()` (`exec/graph/returning.rs`) gives back the models
themselves, with their joined and `#[loaded]` rows. The operations learn the
keys of the models' rows; after the last one, `ReadModels` selects the models
by those keys and runs their load hooks as any query does. That is part of
the same transaction, so a read that fails undoes the write, and
`WriteError::NotReadBack` is a model that its own inner join hides, or whose
key the database changed unseen. `WriteError::SameRow` is several updated
models that name one row. An insert therefore reads by the key that
`RETURNING` gives, also when the application supplied one. A shape that is
also a model has `.returning_model()` on an insert: it goes through
`returning_id` and reads the row or rows back. `update::<E>().values(..)` of
such a shape has none.

What runs is a `Script` (`exec/graph/script.rs`): statements to execute, each
fed its rows, without the types of the write. The loop that runs one in a
transaction or a savepoint is `run_atomically`, one for each mode.
`DynConnection::run_script_dyn` takes a `&mut dyn Script`, which is how a
write behind `&dyn DynConnection` is all or nothing as well. The result is
decoded inside the script, before the commit.

`#[derive(Model)]` implements `InsertValue` and `UpdateValue` for a model
with a written join or `#[loaded]` field (`read_model/write/`), and adds
their rows to the graph through `model/write/joined.rs` and
`model/write/children.rs`. New rows that nothing refers to share
multi-row inserts, split at the dialect's parameter limit
(`exec/graph/batch.rs`), and `delete` is one `DELETE .. NOT IN` where that
fits (`exec/graph/delete.rs`). A row whose key the application supplies is
updated, or only looked for without `update`, then inserted if there was
none. A model deletes from all of its lists before it writes to any, and
leaves the rows alone that another written list of the same table holds
(`exec/graph/kept.rs`). Lists that take the same key columns from the parent
compare their own part of the key; others the whole key, in the database.

A zero or `NULL` supplied for an identity column is read back as if it were
left out (`exec/graph/identity.rs`), because MySQL generates an id for it. On
MySQL the zero is inserted as `LAST_INSERT_ID(0)`, so that `LAST_INSERT_ID()`
finds the row also where `NO_AUTO_VALUE_ON_ZERO` has it stored as it is.

A `#[repository]` method that writes can't ask what its value is: the macro
sees only the name of the parameter's type. An `insert` therefore expands to
the same code for a shape and for a model with nested rows, a call to a
helper of `repo/write/method.rs` bounded by `InsertValue` or
`IntoInsertable`. What that gives has to
implement `InsertsAs` (`repo/write/written.rs`) for the method's return type,
which picks the finisher: a count, an id or several, the stored rows or the
model read back. An `update` of one value that returns a count is built as the statement it always
was, which a model with nested rows fails to compile. One that
returns `()`, has `returning` or takes several values goes through
`IntoUpdatable` and `UpdatesAs`. A wrong return
type is an error at those bounds. What a method runs is a `Run`
(`repo/write/run.rs`): a `Query` or a `Write`, on whatever connection the
repository holds. An insert of one shape that returns a count or the stored
row keeps a statement built once (`InsertsOnce`). A model with nested rows
has none, so that method is left out of what `rupa::verify!` renders.

## Pages

`Page` (`page.rs`) is a limit and an offset. `.after(cursor)` and
`.cursor_page()` (`builder/paging.rs`) resolve the `order_by` keys against
the entity's columns (`Keyset` in `cursor.rs`), refuse an order without a
unique key, and add the condition after the cursor's position: a row-value
comparison (`ExprNode::RowCompare`) when every key shares a direction and none
is nullable, otherwise an expanded `OR` chain that orders `NULL`s like
PostgreSQL. The limit becomes `limit + 1`. A cursor that does not fit the
query (`cursor/codec.rs` checks its checksum, then its fingerprint, count and
types) leaves the query refused with `ResultError::Cursor`, as a refused key
does.

`.paged()` (`builder/paging.rs`, and on joins) reads the `Page` back from
the select's limit and offset, appends `COUNT(*) OVER ()` to the projection
and keeps the page on the query (`Query::counted`). A missing limit, a
cursor or a grouped select leaves the query refused with
`ResultError::Paged`. `Paged<T>` (`page/paged.rs`) decodes each row without
its last column (a `Row` view one column narrower) and reads the total from
that column. A page past the end has no row, so its total is unknown
(`QueryResult::uncounted`): `Query::finish` (`exec/step.rs`) then returns
`Step::Then` with the select turned into `SELECT COUNT(*)` (the same
`counting` that `count()` uses), and every completion runs it on the same
engine and resumes. That is the provided `Executor::run` of both modes,
the pools' `run` (on one checked-out connection), `complete_dyn*` and the
migration `Context`.

## Aggregates

`count`, `sum`, `avg`, `min` and `max` (`aggregate/mod.rs`) build
`ExprNode::Aggregate` (`ir/aggregate.rs`) with a result type fixed per
function. Their scope (`Agg<S>`) keeps them out of `filter` and out of
another aggregate's argument at compile time. `group_by` and `having`
(`builder/group.rs`, `join/group.rs`) fill `Select::group_by` and
`Select::having`. A model with aggregate fields (`model/aggregate.rs`)
projects each field's expression and groups by what it reads.
`Statement::check_sources` (`ir/grouping.rs`) refuses misplaced aggregates
and ungrouped columns for every backend. `rupa-sql` renders the fixed
types (`writer/expr.rs`), and the memory backend groups in
`rupa-driver-memory/src/group.rs`. See [aggregates.md](aggregates.md).

## Upserts

`insert::<E>().values(&row).on_conflict(..)` (`builder/upsert.rs`) sets
`Insert::on_conflict` (`ir/conflict.rs`). `Insert::check_conflict` holds the
checks every backend shares. `rupa-sql/src/writer/upsert.rs` renders the
clause per dialect, and the memory backend evaluates it in
`rupa-driver-memory/src/insert.rs`. MySQL renders only a target the builder
proved to be the sole unique key (`Relation::UNIQUE_KEYS`). See
[upserts.md](upserts.md), which also explains why read-then-write is unsafe.

## Supported database versions

rupa supports PostgreSQL 15 and newer, MySQL 8.0.19 and newer, and SQLite
3.38 and newer. The PostgreSQL minimum is the oldest major upstream still
supports. When upstream ends a major's support, the next release raises the
minimum.

The tests decide server versions in one place,
`rupa-conformance/src/images/mod.rs`. Every container harness and the
benchmarks take their image tag from it:

- `RUPA_TEST_POSTGRES` and `RUPA_TEST_MYSQL` override the tag for a run.
- By default the tests run the newest stable majors, PostgreSQL 19 and
  MySQL 8.4.
- CI's `oldest-servers` job runs the container suites again on PostgreSQL 15
  and MySQL 8.0. It runs on pushes to `master` and on pull requests that are
  ready for review, not on drafts.

A case that depends on the server version checks it with
`images::requires` (a newer server) or `images::requires_before` (a
feature newer servers removed). PostgreSQL 19, for example, refuses
`standard_conforming_strings = off` itself, so rupa's own refusal of that
setting is tested on PostgreSQL 15 only. A server the case cannot run on
prints `skipped <case>: needs …` with its reason, so the test output
records every skip. Where rupa refuses a feature on an old server, the test
of that refusal runs on the old server.

## Where to look

| to change | look in |
|---|---|
| what a query can express | `rupa-core/src/ir.rs`, then `builder.rs` / `expr.rs` |
| the `#[query]` grammar | `rupa-macros/src/dsl.rs`, `query/attr.rs`, `query/ctx.rs` |
| the SQL a dialect gets | `rupa-sql/src/writer/` and `postgres.rs` / `mysql.rs` / `sqlite.rs` |
| caching | `rupa-sql/src/cache/`, `docs/design/caching.md` |
| a driver's value mapping | `<driver>/src/value.rs` (sqlx: `<db>/mod.rs`) |
| pools | `rupa-core/src/pool/` (traits and r2d2/deadpool glue), `<driver>/src/pool.rs` |
| streamed results | `rupa-core/src/fetch/`, `rupa-core/src/portal/`, `<driver>/src/portal.rs` |
| streamed repository methods | `rupa-macros/src/repository/streamed.rs`, `rupa-core/src/repo/stream.rs`, `rupa-core/src/connection/{portal,stream}.rs` |
| configuration | `rupa-core/src/config/` |
| run-time driver selection | `rupa-core/src/registry/`, `rupa/src/registry.rs` |
| advisory locks | `rupa-core/src/lock/`, `rupa-sql/src/writer/lock.rs`, `<driver>` `LockState` calls |
| behaviour every backend must share | `rupa-conformance` |
| a dialect-only schema feature | `rupa-migrate/src/<dialect>/` (e.g. `postgres/`), re-exported by its drivers |
