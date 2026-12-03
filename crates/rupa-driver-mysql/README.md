# rupa-driver-mysql

## Role

Sync MySQL (8.0.19+) executor and pool on the `mysql` crate and r2d2.

## Usage

`MySqlPool::connect(&DbConfig::new("mysql://user:pw@host/db"))?`. In async code prefer the sqlx driver. Usually enabled through a feature of the `rupa` facade.

## Streaming

`MySqlExecutor` and its transactions stream query results (`query.execute(&tx)`) through `MySqlCursor`, which holds the connection's lock while it lives; other statements on the executor fail with `TxError::Busy` instead of waiting. Rows are read from the wire as the caller iterates and batches are grouped on the client: the server sends the whole result, since its server-side cursors aren't reachable through the `mysql` crate. A stream dropped early reads the rest of the result and discards it before the connection is used again.

## Internal role

Connections set `CLIENT_FOUND_ROWS` so updates report matched rows as Postgres does. The pool is the core's `r2d2_pool!`. `MySqlExecutor::script` (and transaction control) sends one statement at a time, split by `rupa_sql::script` as the `mysql` client does: quotes and comments stay whole, `DELIMITER` lines set the terminator for routine bodies, and a script that cannot be split exactly fails with `MySqlError::Script` before anything is sent. With `migrations`, `MySqlExecutor` is a `rupa_migrate::sync::Session` over the MySQL protocol it shares with sqlx (`rupa_migrate::protocol::mysql`): a named session lock keyed by `rupa_migrate::Target`, InnoDB history tables in the selected database, `NO_BACKSLASH_ESCAPES` without `ANSI_QUOTES` for the run, and `NonTransactional` bodies only (MySQL commits DDL implicitly). Pools discard connections a run left unfinished.

## Feature flags

| feature | adds |
|---|---|
| `chrono`, `uuid` (default) | date/time and UUID columns |
| `decimal` | `Decimal<P, S>` columns |
| `pool` | `MySqlPool` on r2d2 |
| `dynamic` | `MySqlDriver`, the registry entry (implies `pool`) |
| `migrations` | `rupa_migrate::sync::Session` on `MySqlExecutor` |
| `tls-rustls` | TLS on rustls (ring) |
