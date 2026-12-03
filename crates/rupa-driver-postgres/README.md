# rupa-driver-postgres

## Role

Sync Postgres executor and pool on the `postgres` crate and r2d2. Cannot run inside a tokio runtime.

## Usage

`PgPool::connect(&DbConfig::new("postgres://.."))?`. Usually enabled through a feature of the `rupa` facade.

## Streaming

`PgExecutor` and its transactions stream query results (`query.execute(&tx)`) through `PgCursor`, which holds the client's lock while it lives; other statements on the executor fail with `TxError::Busy` instead of waiting.

| context | rows arrive |
|---|---|
| a `select` in batches inside a transaction | through a server-side cursor: `DECLARE`, `FETCH n` per batch, `CLOSE` after the last batch or when the stream is dropped |
| everything else | read from the wire as they arrive, grouped into batches on the client; a dropped stream's remaining rows are discarded before the next statement |

A stream never opens a transaction or a `WITH HOLD` cursor.

## Internal role

Value conversion, the prepared-statement cache, the error type and the URL/TLS setup are shared with `rupa-driver-tokio-postgres` (`shared`).

## Feature flags

| feature | adds |
|---|---|
| `chrono`, `uuid` (default) | date/time and UUID columns |
| `decimal` | `Decimal<P, S>` columns |
| `pool` | `PgPool` on r2d2 |
| `dynamic` | `PgDriver` (`postgres-sync`), the registry entry (implies `pool`) |
| `migrations` | `rupa_migrate::sync::Session` on `PgExecutor`: advisory-lock exclusion and history tables in the current schema, `TransactionalRequired` and `NonTransactional` bodies, using the PostgreSQL protocol every PostgreSQL driver shares (`rupa_migrate::protocol::postgres`) |
| `tls-rustls` | TLS on rustls (ring, webpki roots), as the URL's `sslmode` asks |
