# Execution walk-through

One runnable program that covers every way rupa runs a statement. It shows
both execution modes, every handle a statement runs on, and the traits that
connect them. Each step prints the handle's real type, with module paths
stripped, so the output also maps the types.

```sh
cargo run -p rupa-example-execution
# plus the PostgreSQL-only features:
RUPA_EXAMPLE_POSTGRES_URL=postgres://user:password@host/db cargo run -p rupa-example-execution
```

The SQLite parts need nothing installed; their database files go in a
temporary directory, which is removed at exit.

| Module | Shows |
|---|---|
| `sync_mode` | `rupa::sync` on rusqlite: a pool, `pool.get()` (`Pooled`), `begin` (`Tx`), savepoints, a dropped `Tx` rolling back, `pool.transaction(..)`, streamed queries and `TxError::Busy`, repositories with `open_tx` and `tx`, and the security and lock features SQLite refuses |
| `async_mode` | `rupa::asynchronous` on sqlx: the same steps with `.await`, streams as `Stream`s, and `Blocking`, which puts a sync driver behind the async traits |
| `erased` | Handles chosen at run time: `sync::BoxExecutor` / `BoxTx`, `asynchronous::BoxExecutor` / `BoxTx`, `Database` (`new`, `single_blocking`, `rupa::connect`), `Arc<dyn AsyncNotes>` |
| `generic` | One function over `C: Connection`, run on a sync pool, a sync `BoxExecutor`, an async pool and a `Database` |
| `repositories` | One `#[repository]` with every kind of method (`insert, returning` for one and many rows, `get`, filters with `==` and `like`, a `bool` existence check, an `update` patch, `delete`, raw `sql`), driven by one generic function on a rusqlite pool, a sqlx pool and a PostgreSQL connection, with transactions committed and rolled back |
| `postgres` | `begin_with_security` (`SecureTx`), transaction and session advisory locks, and batches read through `DECLARE` / `FETCH` |

Every statement runs with `query.execute(&handle)`: buffered results
(`.all()`, `.one()`, `.affected()`) and streamed ones (`.streamed()`,
`.batches(n)`, `.batched::<N>()`) alike. A streamed query returns an
`Iterator` in sync mode and a `Stream` in async mode. In async mode it is
not awaited: the statement is sent on the stream's first poll. Write query
functions as `Query<impl Iterator<Item = T>>` (sync) or
`Query<impl Stream<Item = T>>` (async), or as `Query<Rows<T>>` to use one
function in both modes. Pools stream too: the result checks a connection
out on its first read, and a stream holds its pool connection until it's
dropped.
