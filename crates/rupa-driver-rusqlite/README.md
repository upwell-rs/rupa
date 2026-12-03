# rupa-driver-rusqlite

## Role

Sync SQLite (3.38+) executor and pool on rusqlite and r2d2.

## Usage

`SqlitePool::connect(&DbConfig::new("sqlite://app.db"))?`, then bind a generated repository view to `&pool`. Usually enabled through a feature of the `rupa` facade.

## Streaming

`SqliteExecutor` and its transactions stream query results (`query.execute(&tx)`) through `SqliteCursor`, which holds the connection's lock while it lives; other statements on the executor fail with `TxError::Busy` instead of waiting. SQLite runs in process, so the statement is stepped one row at a time as the caller reads and batches are grouped on the client. A dropped stream resets its statement, which ends its read. Outside a transaction an open stream is a read transaction of its own, so in rollback-journal mode other connections' writers wait for it.

## Internal role

Values are bound without copying text or blobs; dates use `rupa_core::chrono_text`, shared with sqlx-sqlite. The pool is the core's `r2d2_pool!`.

## Feature flags

| feature | adds |
|---|---|
| `bundled` (default) | compiles SQLite from source |
| `chrono`, `uuid` (default) | date/time and UUID columns |
| `decimal` | `Decimal<P, S>` columns, stored as scaled `INTEGER`s (at most 18 digits) |
| `pool` | `SqlitePool` on r2d2 |
| `dynamic` | `SqliteDriver`, the registry entry (implies `pool`) |

`migrations` implements the standalone migration session contract on the native executor, over the SQLite protocol and authorization policy it shares with sqlx (`rupa_migrate::protocol::sqlite`). Use `catalog.apply(connection)`; no additional session/runner handle is required. Connections are dedicated and owned for the invocation. See [the migration guide](../../docs/migrations.md).
