# rupa-driver-tokio-postgres

## Role

Async Postgres executor and pool on tokio-postgres and deadpool.

## Usage

`PgPool::connect(&DbConfig::new("postgres://..")).await?`, inside a tokio runtime. Usually enabled through a feature of the `rupa` facade.

## Internal role

Keeps server-side prepared statements per connection in an LRU (`StatementCache`, on `hashlink`). `shared` is reused by the sync driver, as is `protocol`: what both drivers need to implement the shared PostgreSQL migration protocol (`rupa_migrate::protocol::postgres`).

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
