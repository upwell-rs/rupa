# rupa-driver-sqlx

## Role

Async executors and pools for Postgres, MySQL and SQLite on sqlx and deadpool.

## Usage

`rupa_driver_sqlx::postgres::PgPool::connect(&config).await?` (or `mysql::`, `sqlite::`). Usually enabled through a feature of the `rupa` facade.

## Internal role

One generic `SqlxExecutor<DB>` and `SqlxPool<DB>`; each database implements `Backend` (binding and decoding) and, with `pool`, `PoolBackend` (config to connect options).

With `migrations`, every enabled database's executor is a `rupa_migrate::asynchronous::Session` over the engine protocol it shares with the native driver (`rupa_migrate::protocol`), through one generic `Io` implementation: PostgreSQL runs `TransactionalRequired` and `NonTransactional` bodies, MySQL `NonTransactional`, SQLite `TransactionalRequired`. sqlx has no SQLite authorizer API, so the SQLite session installs the shared policy through the locked raw handle (`libsqlite3-sys`, the build sqlx links). `SqlxPool` discards connections a run left owned, mid-attempt or poisoned.

## Streaming

`SqlxExecutor` (and its transactions and pooled connections) implements the async `Portal`: a streamed query's `execute` reads a result as it is polled, holding the connection until the stream is dropped; meanwhile other statements on it fail with `TxError::Busy`. On PostgreSQL, a `select` read in batches inside a transaction is fetched through a server-side cursor (`DECLARE`, `FETCH n`, `CLOSE`, shared with the native drivers in `rupa_sql::cursor`); everything else is read as sqlx reads it and grouped on the client. A stream dropped early owes nothing, except a declared cursor's `CLOSE`, which is sent before the next statement (see `SqlxCursor`).

## Feature flags

| feature | adds |
|---|---|
| `chrono`, `uuid` (default) | date/time and UUID columns |
| `decimal` | `Decimal<P, S>` columns |
| `postgres`, `mysql` | those databases |
| `sqlite` / `sqlite-unbundled` | SQLite compiled in / linked from the system |
| `pool` | `SqlxPool` on deadpool (tokio) |
| `dynamic` | `SqlxDriver`, the registry entries (implies `pool`) |
| `tls-rustls` | TLS on rustls (ring, webpki roots), configured in the URL |
| `migrations` | `rupa_migrate::asynchronous::Session` on each enabled database's `SqlxExecutor` |
