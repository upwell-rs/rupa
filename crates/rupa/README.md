# rupa

## Role

The facade: the crate applications depend on. It re-exports the sans-IO core,
the derive and attribute macros, the SQL renderer and the built-in DSL
functions, and puts each driver behind a cargo feature.

## Usage

```toml
[dependencies]
rupa = { version = "0.1", features = ["sqlite"] }            # statically typed, sync
rupa = { version = "0.1", features = ["postgres"] }          # async (tokio-postgres)
rupa = { version = "0.1", features = ["full"] }              # every driver + run-time selection
```

```rust
use rupa::prelude::*;

let pool = rupa::drivers::sqlite::SqlitePool::connect(&DbConfig::new("sqlite://app.db"))?;
let users = UsersRepo::new(&pool);
```

For runnable, server-free examples, start with the [SQLite example guide](../../README.md#examples).

## Internal role

Owns the feature graph: every facade feature forwards to the matching
features of the core, macro and driver crates. With `dynamic`, it also builds
`rupa::registry()` from the enabled drivers. `__macro_support` holds the
paths macro output refers to.

## Feature flags

| feature | adds |
|---|---|
| `chrono`, `uuid` (default) | date, time and UUID columns, forwarded to every enabled driver |
| `decimal` | exact `Decimal<P, S>` columns on `rust_decimal` (up to 28 digits), forwarded to every enabled driver ([column types](../../docs/migrations.md#exact-decimals)) |
| `enumset` | set columns: `EnumSet<E>` of an `EnumValue` enum, `BIT(64)`, `SET(..)` or `INTEGER` ([column types](../../docs/migrations.md#sets)) |
| `sync` | sync executors, transactions and pools (`rupa::sync`), plain `fn` repository methods, sync migrations (implied by the sync drivers) |
| `async` | async executors, transactions and pools (`rupa::asynchronous`), `async fn` repository methods, async migrations |
| `dynamic` | run-time driver selection and type erasure: `registry()`, `connect`, `Database`, boxed executors (implies `async`) |
| `postgres` | async Postgres on tokio-postgres + deadpool (implies `async`) |
| `postgres-sync` | sync Postgres on `postgres` + r2d2 |
| `sqlite` / `sqlite-unbundled` | SQLite on rusqlite + r2d2, compiled in / linked from the system |
| `mysql` | sync MySQL on `mysql` + r2d2 |
| `memory` | the in-memory test double (quick tests only; use in-memory SQLite otherwise), in each enabled mode |
| `sqlx-postgres`, `sqlx-mysql`, `sqlx-sqlite`, `sqlx-sqlite-unbundled` | async drivers on sqlx + deadpool (imply `async`) |
| `tls-rustls` | TLS on rustls (ring) for every enabled networked driver |
| `migrations` | explicit SQL/Rust migrations, applied on every enabled SQLite, PostgreSQL and MySQL driver, native or sqlx ([guide](../../docs/migrations.md)) |
| `migration-commands` | `migrations` plus operator commands (`rupa::migrate::commands`): typed commands, human/JSON reports, exit statuses, redaction ([guide](../../docs/migrations.md#operator-commands)) |
| `migration-cli` | `migration-commands` plus the embeddable clap command line (`rupa::migrate::commands::cli`) |
| `tracing` | spans and events for statements, transactions, connections, pool timeouts and migrations, with failures and slow statements as warnings; not part of `full` ([guide](../../docs/observability.md)) |
| `log` | the same events as `log` records, for applications that use the `log` crate; not part of `full` ([guide](../../docs/observability.md)) |
| `metrics` | counts and times of the same work and of every pool checkout, through the `metrics` crate, beside `tracing` or `log` or alone; not part of `full` ([guide](../../docs/observability.md)) |
| `full` | every driver, plus `dynamic` and `migrations` |

What `tracing`, `log` and `metrics` report isn't a stable interface yet:
targets, span names, field names, record texts, and the names and labels of
metrics may still change until 1.0.

With both `tracing` and `log`, nothing is written twice: rupa emits `tracing`
events, which reach `log` only while no `tracing` subscriber has been set.
`metrics` works beside both. rupa installs no recorder: the application does.
