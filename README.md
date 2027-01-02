# RUPA: Rust Unified Persistence API

An explicit, attribute-driven repository layer for Rust, over any SQL database
and any driver.

- **Nothing is inferred from names.** Attributes and types are the whole
  specification.
- **Building a query never does IO.** Queries are plain values (`Query<R>`),
  rendered per dialect or evaluated in memory.
- **Values are always bound parameters**, including inside your own DSL
  functions.
- **Nothing is generated that you didn't opt into.** An entity has no
  read-by-id, insert, update or delete surface until its `#[entity(..)]`
  grants the capability, and writes go through the shapes you declare.
- **A query means the same thing on every backend.** Where engines differ,
  RUPA writes SQL that reproduces Postgres' semantics. A shared conformance
  suite checks this on every backend.

```rust
use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "users", schema = "app", get, insert, delete)]   // the entity's capabilities
struct User {
    #[id(generated)] id: i64,
    email: String,
    nickname: Option<String>,
    role: Role,                         // an enum type, `ENUM(..)` or text
    address: Option<Address>,           // a PostgreSQL composite type
    #[column(json)] prefs: Prefs,       // Serialize + Deserialize; or `prefs: Json<Prefs>`
}

#[derive(EnumValue)]                    // an enum column: stores 'admin' or 'member'
#[enum_value(name = "user_role", rename_all = "lowercase")]
enum Role { Admin, Member }

#[derive(Composite)]                    // a composite column, PostgreSQL only
#[composite(name = "address")]
struct Address { street: Option<String>, city: Option<String> }

#[derive(Insertable)]                   // a write shape: what an insert sets
#[insertable(entity = User)]
struct NewUser { email: String, role: Role, prefs: Prefs }

#[derive(Updatable)]                    // a patch: `None` leaves a column as it is
#[updatable(entity = User)]
struct UserPatch { #[id] id: i64, nickname: Option<Option<String>> }

#[repository]                           // dyn-compatible: inject Arc<dyn UserRepository>
pub trait UserRepository: Send + Sync {
    #[query(filter = email == $email)]
    async fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;

    #[query(filter = rupa::dsl::ilike(email, $pattern) && prefs.theme == $theme, order_by = id)]
    async fn search(&self, pattern: &str, theme: &str) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(insert, returning)]
    async fn create(&self, user: &NewUser) -> Result<User, rupa::DatabaseError>;

    #[query(update)]
    async fn rename(&self, patch: &UserPatch) -> Result<bool, rupa::DatabaseError>;
}

let db = PgPool::connect(&DbConfig::new("postgres://app@localhost/app")).await?;   // a pool
let users = UserRepositoryRepo::new(&db);
```

Everything a statement runs on is a `Connection`: a pool, a single
connection, a transaction, and any `&`, `&mut`, `Box`, `Rc` or `Arc` of one.
Queries run on one with `execute`, and the connection decides whether to
`.await`:

```rust
let open = select::<User>().filter(User::NICKNAME.is_null()).all().execute(&pool)?;       // sync
let open = select::<User>().filter(User::NICKNAME.is_null()).all().execute(&tx).await?;   // async
```

A repository branches into a transaction itself: `open_tx` is the same
repository on a new transaction, and `tx` puts any repository on one that is
already open, so a transaction is passed around without new types:

```rust
let notes = NoteRepositoryRepo::new(&pool);
let tx = notes.open_tx(None).await?;             // or Some(TxOptions::default().read_only())
tx.add(&note).await?;
tags.tx(tx.connection()).add(&tag).await?;      // another repository, same transaction
tx.commit().await?;
```

An injected `Arc<dyn NoteRepository>` does the same with a transaction opened
anywhere, borrowing it without allocating a repository:

```rust
let tx = self.db.begin().await?;
self.notes.tx(&tx).add(&note).await?;
self.tags.tx(&tx).add(&tag).await?;
tx.commit().await?;
```

Repository traits are dyn-compatible, so they can be injected as
`Arc<dyn Trait>`: through the trait, an async method returns a
`RepoFuture`, one boxed future per call. Called on the generated `Repo`
type itself, the same method returns an unboxed future, so concrete
repositories don't box. Async repositories run on sync connections too,
without an adapter. A mock writes `async fn` under `#[repository]` on its
impl block:

```rust
#[repository]
impl UserRepository for FakeUsers {
    async fn by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError> {
        Ok(self.0.iter().find(|u| u.email == email).cloned())
    }

    // `search`, `create` and `rename` alike
}
```

Large results stream instead of buffering. A `#[query]` function or
repository method that returns `impl Iterator` (sync) or `impl Stream`
(async) reads its rows as the caller goes, borrowing the connection; while
it is open, a statement on that connection that the driver can't run beside
it fails with `TxError::Busy` (today every driver refuses them all).
On a pool it checks a connection out on its first read, and a stream holds
its pool connection until it's dropped:

```rust
#[query(filter = done == $done, order_by = id)]
fn open(done: bool) -> impl Stream<Item = Task>;          // fn open(done: bool) -> Query<impl Stream<..>>

#[repository]
pub trait TaskRows: Send + Sync {
    #[query(order_by = id, batches = $size)]
    fn in_batches(&self, size: NonZeroUsize) -> impl Stream<Item = Result<Vec<Task>, rupa::DatabaseError>>;
}

let mut tasks = open(false).execute(&pool);                  // one row per item, no `.await`
let mut batches = TaskRowsRepo::new(&pool).in_batches(size); // `Vec<Task>`s of up to `size`
```

A repository method can open the result before it's read, so an error
opening it (a statement error, `Busy`, a pool checkout) comes back from the
call instead of as the first item: a sync `fn` returning
`Result<impl Iterator<..>, E>` opens it when called, and an async
repository's `async fn` returning `Result<impl Stream<..>, E>` when
awaited. An `async fn` returning a bare `impl Stream<..>` opens it when
awaited too, with the error as the stream's only item.

Repositories are tested without a database: the in-memory backend evaluates
the same queries with Postgres semantics, so application code that depends on
the trait runs unchanged in a unit test. Custom DSL functions need a memory
evaluator to run there; one without, like `same_name_ci` in the SQLite DSL
example, fails on `MemoryDb`.

```rust
let mut db = rupa::drivers::memory::MemoryDb::new();
db.register::<User>();

let users = UserRepositoryRepo::new(db);
users.create(&new_user).await?;     // the same query, evaluated in memory
```

A repository method returns `rupa::DatabaseError` or any error that
converts from it, so an application error wraps it with
`#[from] rupa::DatabaseError`. Every driver classifies its failures the same
way: `kind()` is a tree of grouped kinds (`Constraint`, `Conflict`,
`Connection`, `Timeout`, ..) that tells a unique or foreign-key violation,
a deadlock, a lost connection or a statement timeout apart without matching
on SQLSTATEs or driver error codes:

```rust
use rupa::{ConstraintKind, ErrorKind};

match accounts.create(&new_account) {
    Err(e) if e.kind() == ErrorKind::Constraint(ConstraintKind::Unique) => Err(SignupError::Taken),
    Err(e) if e.is_retryable() => retry(),
    other => Ok(other?),
}
```

Each group ends in `Any` for a cause the backend did not report, so match
the group (`ErrorKind::Constraint(_)`) unless you need the exact cause. The
constraint, table and column the database named come from `constraint()`,
`table()` and `column()`.

Search screens with optional criteria derive a filter: each set field adds
its condition, each unset one adds nothing, and the struct goes straight into
a query. See [filters and pagination](docs/filters.md).

```rust
#[derive(Default, Filter)]
#[filter(entity = User)]
pub struct UserFilter {
    #[filter(ilike = email)]
    pub email: Option<String>,
    #[filter(is_in = id)]
    pub ids: Option<Vec<i64>>,
}

#[query(filter = $filter && active == true, order_by = id)]
fn search(filter: &UserFilter) -> Vec<User>;

#[query(filter = $filter, order_by = id, after = $after, limit = 50)]
fn next_users(filter: &UserFilter, after: Option<&Cursor>) -> CursorPage<User>;
```

Pages come as `Page { limit, offset }` (`page = $p`), as `Paged<T>` (the
page and the total over every page, from `COUNT(*) OVER ()` in the same
statement; of rows or, for a model with aggregate fields, of groups), or as keyset cursors: a `CursorPage<T>` holds the rows and the
opaque `Cursor` that starts the next page. Cursors page joins and groups too; a child joined to the parent it references
pages by the child's key alone. Sort keys that could tie are refused: by `#[query]` at compile time for an entity's rows,
and for a model's when the query runs, before it reaches the database (`ResultError::Cursor`).

See [rupa, Diesel and SeaORM](docs/comparison.md) for the same tasks side by
side, with what each does better.

## Writing nested rows

A `#[derive(Model)]` struct that reads an order can also save it, with the
rows it joins and the lists it loads. Each field opts in, and a save is all
or nothing:

```rust
#[derive(Model)]
#[model(entity = Order, insert, update)]
struct OrderEdit {
    #[id] id: Option<i64>,              // `None`: not stored yet
    note: String,
    #[loaded(insert, update, delete)] lines: Vec<LineEdit>,
}

#[derive(Model)]
#[model(entity = Line, insert(parent = order_id), update)]
struct LineEdit { #[id] id: Option<i64>, sku: String }

let id = insert().values(&new_order).execute(&pool)?;            // the order, then its lines
let mut order = select::<OrderEdit>().filter(|o| o.id.eq(id)).one().execute(&pool)?;
order.lines.pop();                                              // `delete`: its row goes too
update().values(&order).execute(&pool)?;
```

`.values(..)` takes one model or several (`&orders`), which are written
together or not at all, and infers the table from their type. For several an
insert gives a `Vec` of ids, in the order given.

A save overwrites every column the model holds, and `delete` removes the
stored rows the list lacks, so read
[writing with `#[derive(Model)]`](crates/rupa-macros/src/doc/derive_model.md#writing)
first. For a patch or a small insert struct, use `Updatable` or
`Insertable`.

## Entities from migrations

`rupa-build` can generate an entity per table from your migrations, or from a
database you migrated, so a removed column stops compiling where it is used:

```rust,ignore
// build.rs
use rupa_build::{Engine, Migrations, SchemaOptions};

fn main() -> Result<(), rupa_build::Error> {
    Migrations::new("primary")
        .schema(SchemaOptions::new(Engine::Sqlite))
        .compile()
}
```

See [schema generation](docs/schema-generation.md).

## Examples

See [`docs/architecture.md`](docs/architecture.md) for how a query flows
through the crates. The small examples below use SQLite in memory; they need
no database server, Docker, or database file.

| Example | What it shows | Run |
|---|---|---|
| [SQL/Rust migrations](examples/migrations) | `db` crate with numbered and timestamped migration streams; an `app` crate embedding the operator command line | `cargo run -p rupa-example-app -- primary apply` |
| [Generated entities](examples/migrations/schema) | A `schema` crate whose build script generates entities from the `db` crate's migrations | `cargo test -p rupa-example-schema` |
| [CRUD and transactions](crates/rupa/examples/sqlite_crud.rs) | Entity capabilities, typed insert and patch values, select, get, rollback, commit, delete | `cargo run -p rupa --example sqlite_crud --features sqlite` |
| [Joins](crates/rupa/examples/sqlite_joins.rs) | Declared relations, inner and left joins, a `Model` over a join, `#[query]`, bound SQL | `cargo run -p rupa --example sqlite_joins --features sqlite` |
| [Repositories](crates/rupa/examples/sqlite_repository.rs) | `#[repository]` with a statically typed SQLite pool | `cargo run -p rupa --example sqlite_repository --features sqlite` |
| [Repository CRUD](crates/rupa/examples/sqlite_repository_crud.rs) | Inserts with and without `returning`, one and many, get, patch, delete and a filtered select through subset shapes | `cargo run -p rupa --example sqlite_repository_crud --features sqlite` |
| [Repository transaction](crates/rupa/examples/sqlite_repository_tx.rs) | Two repositories sharing one transaction by reference, explicit rollback and commit | `cargo run -p rupa --example sqlite_repository_tx --features sqlite` |
| [Writing models](crates/rupa/examples/sqlite_model_writes.rs) | An order with its customer and lines inserted, edited and saved as one model | `cargo run -p rupa --example sqlite_model_writes --features sqlite` |
| [Testing in memory](crates/rupa/examples/memory_repository_test/main.rs) | A service unit-tested through its repository on `MemoryDb`, no database at all, with an application error wrapping `rupa::DatabaseError` | `cargo test -p rupa --example memory_repository_test --features memory` |
| [DSL and JSON](crates/rupa/examples/sqlite_dsl.rs) | Custom DSL lowering, JSON paths, dialect rendering, bound parameters | `cargo run -p rupa --example sqlite_dsl --features sqlite` |
| [Dynamic connection](crates/rupa/examples/sqlite_config.rs) | `DbConfig`, runtime driver selection, raw DDL, async pooled repository | `cargo run -p rupa --example sqlite_config --features sqlite,dynamic` |
| [Async companion](crates/rupa/examples/sqlite_async.rs) | The same `Task` model and a repository on an async pool and transaction | `cargo run -p rupa --example sqlite_async --features sqlx-sqlite` |

The main examples use synchronous SQLite. The async companion shows API parity
with a native async driver; for SQLite workloads, the synchronous driver is
the faster default.

Native row-level security needs Postgres. Its end-to-end coverage lives in the
[sync](crates/rupa-driver-postgres/tests/rls.rs) and
[async](crates/rupa-driver-tokio-postgres/tests/rls.rs) testcontainers tests.

## Features

Nothing is compiled that you didn't ask for. The default build is the
statically typed, sans-IO core with `chrono` and `uuid` column types; each
driver turns on the execution mode it implements, and everything else is a
cargo feature of `rupa`:

| feature | adds |
|---|---|
| `sync` | sync executors, transactions and pools (`rupa::sync`), plain `fn` repository methods and sync migrations; enabled by sync drivers |
| `async` | async executors, transactions and pools (`rupa::asynchronous`), `async fn` repository methods and async migrations (no runtime by itself) |
| `dynamic` | run-time driver selection and type erasure: `rupa::connect`, `rupa::registry()`, `Database`, boxed executors |
| `tls-rustls` | TLS on rustls (ring) for every enabled networked driver |
| `migrations` | explicit SQL/Rust migrations; native SQLite, and PostgreSQL on sync and tokio-postgres drivers ([guide](docs/migrations.md)) |
| `migration-commands` | operator commands over the migration engine, with human/JSON reports, exit statuses and redaction ([guide](docs/migrations.md#operator-commands), [runbooks](docs/migrations-runbooks.md)) |
| `migration-cli` | `migration-commands` plus an embeddable clap command line |
| `full` | every driver, plus `dynamic` and `migrations` |
| `aquifer` | the config structs as `aquifer::Config` types, with a schema and defaults; unstable; not part of `full` |
| `tracing` | spans and events for statements, transactions, connections, pool timeouts and migrations, with failures and slow statements as warnings; not part of `full` ([guide](docs/observability.md)) |
| `log` | the same events as `log` records, for applications that use the `log` crate; not part of `full` ([guide](docs/observability.md)) |
| `metrics` | counts and times of the same work and of every pool checkout, through the `metrics` crate, beside `tracing` or `log` or alone; not part of `full` ([guide](docs/observability.md)) |

Most applications know their database: use its pool directly
(`rupa::drivers::sqlite::SqlitePool`, `rupa::drivers::postgres::PgPool`), which
is statically dispatched. `dynamic` is for the cases that pick a database
from configuration at run time.

Both modes use the same names (`rupa::sync::Transactional`,
`rupa::asynchronous::Transactional`). The prelude brings every enabled mode's
method traits into scope anonymously, so `.begin()` and `.commit()` work in
either mode whatever else the build enables; bounds and types name the trait
through its mode module.

## Backends

Each driver is a cargo feature of `rupa`, re-exported under `rupa::drivers`.
With `dynamic`, it is also registered in `rupa::registry()`, so a
configuration can pick it at run time.

| backend | feature | driver | sync/async | pool |
|---|---|---|---|---|
| Postgres | `postgres` | `rupa-driver-tokio-postgres` | async | deadpool |
| Postgres | `sqlx-postgres` | `rupa-driver-sqlx` | async | deadpool |
| Postgres | `postgres-sync` | `rupa-driver-postgres` | sync (not inside tokio) | r2d2 |
| SQLite (3.38+) | `sqlite` (`sqlite-unbundled`: system SQLite) | `rupa-driver-rusqlite` | sync | r2d2 |
| SQLite (3.38+) | `sqlx-sqlite` (`sqlx-sqlite-unbundled`) | `rupa-driver-sqlx` | async (worker thread per connection) | deadpool |
| MySQL (8.0.19+) | `sqlx-mysql` | `rupa-driver-sqlx` | async | deadpool |
| MySQL (8.0.19+) | `mysql` | `rupa-driver-mysql` | sync | r2d2 |
| In memory (test double, tests only) | `memory` | `rupa-driver-memory` | sync, async | one shared connection |

When two drivers serve a URL scheme, the one listed first wins unless the
configuration names a driver (`driver = "mysql"`). Networked databases
prefer async drivers; SQLite prefers rusqlite, which is 3–6× faster per
statement (see [`docs/benchmarks.md`](docs/benchmarks.md), "Drivers"). A configuration that
names a driver that isn't compiled in is served by another one for the same
database. TLS: `tls-rustls` (native-tls is not offered, as it pulls in
OpenSSL on Linux).

Repositories with `async` methods also run on sync executors without an
async runtime.

Advisory locks (`rupa::lock`) work on Postgres, MySQL and the memory
backend: `tx.lock(key)` / `tx.try_lock(key)` hold a typed `LockKey` until
the transaction ends, `tx.lock_with_timeout(key, d)` gives up after `d`,
and `conn.lock_session(key)` returns a guard released on drop. SQLite
refuses them with a typed `Unsupported` error. See
[`docs/architecture.md`](docs/architecture.md), "Advisory locks".

### Supported database versions

| database | minimum | CI tests |
|---|---|---|
| PostgreSQL | 15, the oldest major upstream still supports | 15 and 19 |
| MySQL | 8.0.19 | 8.0 and 8.4 |
| SQLite | 3.38 | the bundled SQLite |

The PostgreSQL minimum follows upstream support: when upstream ends a
major's support, the next release raises the minimum and CI's oldest
server to the next major. Older servers may work, but nothing tests them.
MySQL 8.0 is past upstream end of life; it stays tested while 8.0.19 is
the documented minimum. See
[`docs/architecture.md`](docs/architecture.md#supported-database-versions)
for how the tests pick server versions.

## Connecting from configuration

A `DbConfig` holds the shared settings plus the driver's typed options.
It is serde-friendly, so it can live in your configuration file:

```toml
[database]
url = "sqlite://data/app.db"   # the scheme picks the driver...
driver = "sqlite"              # ...or name it: postgres, postgres-sync, sqlite, mysql, memory, sqlx-*
busy_timeout = "2s"            # options of that driver, checked against its type
journal_mode = "wal"

[database.pool]
max_size = 8
acquire_timeout = "5s"
slow_statement = "500ms"       # report slower statements as warnings (feature tracing or log)
```

```rust
let db: rupa::Database = rupa::connect(&config.database).await?;   // `dynamic`
let tx = db.begin().await?;
UserRepositoryRepo::new(&tx).create(&new_user).await?;   // or users.tx(&tx)
tx.commit().await?;
```

`Database` (feature `dynamic`) is a cheaply cloneable, type-erased pool.
Each driver's pool (`SqlitePool`, `PgPool`, ..) takes the same `DbConfig`
and is used directly, statically typed: `SqlitePool::connect(&config)`. See
[static and dynamic](docs/architecture.md#static-and-dynamic).

With the `aquifer` feature, `DbConfig`, `PoolConfig` and the driver option structs are
`aquifer::Config` types, so an application can nest them in its own configuration, with a schema and
defaults. `${KEY:default}` placeholders suit the URL, the qualifier and `[pool]`, for example
`url = "${DATABASE_URL}"`. A placeholder or a variable of aquifer's environment layer gives text,
which a driver option takes only if it is text or a duration: neither can set a boolean or a number
such as `foreign_keys` or `statement_cache_size`.

The `aquifer` feature is unstable until aquifer itself is stable. It follows aquifer's
pre-releases, so any rupa release may move to an incompatible aquifer version. The application has to
use aquifer `0.1.0-pre.2`.

```rust,ignore
use aquifer::ConfigManager;

#[derive(serde::Deserialize, aquifer::Config)]
struct App {
    #[config(nested)]
    database: DbConfig,
}

let manager = ConfigManager::builder().file("app.toml").load()?;
let app: App = manager.get_config("")?;
```

## Tests

```sh
cargo nextest run --workspace --features rupa/full   # needs Docker for Postgres and MySQL
cargo test --doc --workspace --features rupa/full     # doctests (nextest skips them)
```

Postgres and MySQL suites start their own containers with testcontainers;
[`.config/nextest.toml`](.config/nextest.toml) runs at most two of them at
once. Plain `cargo test` works too, running one test binary at a time.
They run the newest supported servers by default. To test another one, set
the image tag:

```sh
RUPA_TEST_POSTGRES=15-alpine RUPA_TEST_MYSQL=8.0 cargo nextest run --workspace --features rupa/full -E 'group(docker)'
```

`group(docker)` selects only the container suites.

## Benchmarks

`cargo bench -p rupa-bench`; see [`docs/benchmarks.md`](docs/benchmarks.md).
The performance goal (no more work than hand-written driver code, without
giving up API usability) is in
[`docs/design/performance.md`](docs/design/performance.md).

## Status

Pre-1.0 and under active development. Design notes for individual features
are in [`docs/design`](docs/design).

- **Done:** entities, queries and repositories, transactions with savepoints,
  DSL functions, Postgres/MySQL/SQLite rendering and drivers (sync, and
  async on sqlx), native
  row-level security, connection pools, configuration-driven drivers,
  caching of rendered SQL and prepared statements, typed aggregates with
  `GROUP BY` and `HAVING` ([guide](docs/aggregates.md)), `IN`, `EXISTS`
  and scalar subqueries, correlated or not ([guide](docs/subqueries.md)), and explicit SQL
  and Rust migrations with operator commands.

Requires Rust 1.100. Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
