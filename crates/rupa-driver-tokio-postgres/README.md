# rupa-driver-tokio-postgres

## Role

Async Postgres executor and pool on tokio-postgres and deadpool.

## Usage

`PgPool::connect(&DbConfig::new("postgres://..")).await?`, inside a tokio runtime. Usually enabled through a feature of the `rupa` facade.

## Streaming

`PgExecutor` and its transactions stream query results (`query.execute(&tx)`) through `PgCursor`; while one is open, other statements on the executor fail with `TxError::Busy` (statements already sent finish first).

| context | rows arrive |
|---|---|
| a `select` in batches inside a transaction | through a server-side cursor: `DECLARE`, `FETCH n` per batch, `CLOSE` after the last batch; a stream dropped earlier leaves the `CLOSE` owed (`is_dirty`), sent before the next statement or by the pool's clean |
| everything else | read from the wire as they arrive, grouped into batches on the client; a dropped stream's remaining rows are discarded by the connection task |

A stream never opens a transaction or a `WITH HOLD` cursor.

## Internal role

Keeps server-side prepared statements per connection in an LRU (`StatementCache`, on `hashlink`). `shared` and `cursor` (the statements and row lending of streamed results) are reused by the sync driver, as is `protocol`: what both drivers need to implement the shared PostgreSQL migration protocol (`rupa_migrate::protocol::postgres`).

## Feature flags

| feature | adds |
|---|---|
| `async` (default) | `PgExecutor` and `PgTx` on `rupa_core::asynchronous`; without it only the codecs, errors and statement cache the sync driver shares are built |
| `chrono`, `uuid` (default) | date/time and UUID columns |
| `decimal` | `Decimal<P, S>` columns |
| `pool` | `PgPool` on deadpool (tokio) (implies `async`) |
| `dynamic` | `PgDriver` (`postgres`), the registry entry (implies `pool`) |
| `migration-protocol` | `PgError::Migration` and the row decoding both PostgreSQL drivers use for the shared migration protocol (no async migration code) |
| `migrations` | `rupa_migrate::asynchronous::Session` on `PgExecutor`, with `TransactionalRequired` and `NonTransactional` bodies (implies `async` and `migration-protocol`) |
| `tls-rustls` | TLS on rustls (ring, webpki roots), as the URL's `sslmode` asks |
